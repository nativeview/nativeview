//! Transport-erased [`ErasedQueryClient`], zero-polling `SurfaceWaker` drain hook, unified
//! query + entity + outbox + realtime [`QueryBridge`], [`QueryClientProvider`], and session-reset
//! helpers.

mod provider;
mod session;

use core::cell::RefCell;
use core::future::Future;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::rc::Rc;

pub use nativeview_query::{DynTransport, ErasedQueryClient, erased_query_client_with_clock};
use nativeview_query::{
    EntityId, EntityStore, OptimisticDropGuard, OptimisticTx, QueryHandle, QuerySlotId,
    RealtimeBridge, Shared, SlotTaskTable, SuspenseIdAllocator,
};
#[cfg(not(target_arch = "wasm32"))]
pub use nativeview_query::{erased_query_client, erased_ssr_query_client};
use nativeview_reactive::{
    ScopeId, SlotTriggerTable, StoredValue, SurfaceWaker, Task, Trigger, notify_triggers,
    spawn_in_scope, try_use_context,
};
use nativeview_rpc::{Action, CborCodec, Procedure, Query, RpcCodec};

use crate::entities::bridge::{EntityBridge, EntityRecordToken, push_unique_trigger};
use crate::sleep::SleepHandle;

pub use self::provider::QueryClientProvider;
use self::session::{PendingUnauthQueue, UiRemoteClearCallback, UiUnauthorizedCallback};

pub(super) struct BridgeSlots {
    pub(super) alive: bool,
    pub(super) last_clear_epoch: u64,
    pub(super) last_handled_remote_clear_epoch: u64,
    pub(super) suspense_ids: SuspenseIdAllocator,
    pub(super) triggers: SlotTriggerTable,
    pub(super) slot_tasks: SlotTaskTable<Task, u64>,
    pub(super) enabled_counts: Vec<u32>,
    pub(super) dirty_buf: Vec<(QuerySlotId, u32)>,
    pub(super) to_notify_buf: Vec<Trigger>,
    pub(super) entities: EntityBridge,
    pub(super) realtime: Option<RealtimeBridge>,
    pub(super) realtime_wake_token: Option<u64>,
    pub(super) coalesce_seq: u64,
    pub(super) coalesce_task: Option<(u64, Task)>,
    pub(super) outbox_flusher_task: Option<Task>,
    pub(super) on_unauthorized: Option<UiUnauthorizedCallback>,
    pub(super) on_remote_clear: Option<UiRemoteClearCallback>,
    pub(super) pending_off_frame_cancels: Vec<Task>,
    pub(super) pending_off_frame_triggers: Vec<Trigger>,
    pub(super) pending_arm_coalesce: bool,
}

/// Sleeps for `rem` milliseconds using `sleep`, chunking values above `u32::MAX` cleanly.
pub(crate) async fn sleep_u64_ms(sleep: &SleepHandle, mut rem: u64) {
    while rem > 0 {
        let step = rem.min(u64::from(u32::MAX)) as u32;
        sleep.sleep_ms(step).await;
        rem -= u64::from(step);
    }
}

struct SlotTaskGuard {
    slots: Rc<RefCell<BridgeSlots>>,
    slot: QuerySlotId,
    seq: u64,
}

impl Drop for SlotTaskGuard {
    fn drop(&mut self) {
        let notify_trigger = if let Ok(mut slots) = self.slots.try_borrow_mut()
            && slots.slot_tasks.take_if_seq(self.slot, self.seq).is_some()
        {
            slots.triggers.trigger_at(self.slot.index())
        } else {
            None
        };
        if let Some(trig) = notify_trigger {
            trig.notify();
        }
    }
}

/// Reactive UI-thread bridge connecting an [`ErasedQueryClient`], [`EntityStore`], outbox flusher,
/// and optional [`RealtimeBridge`] to detached [`Trigger`]s and provider-scoped tasks owned by
/// [`QueryClientProvider`]'s scope.
#[derive(Clone)]
pub struct QueryBridge {
    pub(super) client: ErasedQueryClient,
    pub(super) entity_store: EntityStore,
    pub(super) provider_scope: ScopeId,
    pub(super) surface_waker: SurfaceWaker,
    pub(super) dead_trigger: Trigger,
    pub(super) clear_trigger: Trigger,
    pub(super) outbox_trigger: Trigger,
    pub(super) realtime_trigger: Trigger,
    pub(super) sleep: SleepHandle,
    pub(super) realtime_dirty: Shared<AtomicBool>,
    pub(super) pending_unauth: PendingUnauthQueue,
    pub(super) has_pending_unauth: Shared<AtomicBool>,
    pub(super) pending_remote_clear_epoch: Shared<AtomicU64>,
    pub(super) auto_reset_on_unauthorized: bool,
    pub(super) self_value: StoredValue<Option<QueryBridge>>,
    pub(super) slots: Rc<RefCell<BridgeSlots>>,
}

impl PartialEq for QueryBridge {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.slots, &other.slots)
    }
}

impl QueryBridge {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new_full(
        client: ErasedQueryClient,
        entity_store: EntityStore,
        provider_scope: ScopeId,
        surface_waker: SurfaceWaker,
        sleep: SleepHandle,
        pending_unauth: PendingUnauthQueue,
        has_pending_unauth: Shared<AtomicBool>,
        pending_remote_clear_epoch: Shared<AtomicU64>,
        on_unauthorized: Option<UiUnauthorizedCallback>,
        on_remote_clear: Option<UiRemoteClearCallback>,
        auto_reset_on_unauthorized: bool,
    ) -> Self {
        let (initial_clear_epoch, initial_remote_clear_epoch) = client.clear_epochs();
        let initial_entity_clear = entity_store.clear_epoch();
        Self {
            client,
            entity_store,
            provider_scope,
            surface_waker,
            dead_trigger: Trigger::new_in_scope(provider_scope),
            clear_trigger: Trigger::new_in_scope(provider_scope),
            outbox_trigger: Trigger::new_detached(),
            realtime_trigger: Trigger::new_detached(),
            sleep,
            realtime_dirty: Shared::new(AtomicBool::new(false)),
            pending_unauth,
            has_pending_unauth,
            pending_remote_clear_epoch,
            auto_reset_on_unauthorized,
            self_value: StoredValue::new_in_scope(provider_scope, None),
            slots: Rc::new(RefCell::new(BridgeSlots {
                alive: true,
                last_clear_epoch: initial_clear_epoch,
                last_handled_remote_clear_epoch: initial_remote_clear_epoch,
                suspense_ids: SuspenseIdAllocator::default(),
                triggers: SlotTriggerTable::with_capacity(16),
                slot_tasks: SlotTaskTable::with_capacity(16),
                enabled_counts: Vec::with_capacity(16),
                dirty_buf: Vec::with_capacity(16),
                to_notify_buf: Vec::with_capacity(16),
                entities: EntityBridge::new(initial_entity_clear),
                realtime: None,
                realtime_wake_token: None,
                coalesce_seq: 0,
                coalesce_task: None,
                outbox_flusher_task: None,
                on_unauthorized,
                on_remote_clear,
                pending_off_frame_cancels: Vec::new(),
                pending_off_frame_triggers: Vec::new(),
                pending_arm_coalesce: false,
            })),
        }
    }

    pub(crate) fn current() -> Self {
        consume_bridge()
    }

    /// Returns the provider-wide trigger notified whenever [`nativeview_query::QueryClient::clear`]
    /// advances `clear_epoch`.
    #[inline]
    pub(crate) fn clear_trigger(&self) -> Trigger {
        self.clear_trigger
    }

    /// Returns the provider-wide detached trigger notified when outbox state changes.
    #[inline]
    pub(crate) fn outbox_trigger(&self) -> Trigger {
        self.outbox_trigger
    }

    /// Returns the provider-wide detached trigger notified when realtime connection state changes.
    #[inline]
    pub(crate) fn realtime_trigger(&self) -> Trigger {
        self.realtime_trigger
    }

    /// Returns the disposed sentinel trigger used after provider unmount.
    #[inline]
    pub(crate) fn dead_trigger(&self) -> Trigger {
        self.dead_trigger
    }

    /// Returns a reference to the wrapped transport-erased [`ErasedQueryClient`].
    #[inline]
    pub fn client(&self) -> &ErasedQueryClient {
        &self.client
    }

    /// Returns a reference to the provider-scoped [`EntityStore`].
    #[inline]
    pub fn entity_store(&self) -> &EntityStore {
        &self.entity_store
    }

    /// Returns the reactive [`ScopeId`] owned by [`QueryClientProvider`].
    #[inline]
    pub fn provider_scope(&self) -> ScopeId {
        self.provider_scope
    }

    /// Returns the single provider-scoped [`StoredValue`] caching this bridge (allocated once
    /// per [`QueryClientProvider`], zero per-hook allocations in `provider_scope`).
    #[inline]
    pub(crate) fn stored_value(&self) -> StoredValue<Option<QueryBridge>> {
        self.self_value
    }

    /// Returns `true` while the owning [`QueryClientProvider`] is still mounted.
    #[inline]
    pub(crate) fn is_alive(&self) -> bool {
        self.slots.borrow().alive
    }

    /// Increments the active enabled-subscriber count for `slot`.
    pub(crate) fn inc_slot_enabled(&self, slot: QuerySlotId) {
        let mut slots = self.slots.borrow_mut();
        if !slots.alive {
            return;
        }
        let idx = slot.index();
        if idx >= slots.enabled_counts.len() {
            slots.enabled_counts.resize(idx + 1, 0);
        }
        slots.enabled_counts[idx] = slots.enabled_counts[idx].saturating_add(1);
    }

    /// Decrements the active enabled-subscriber count for `slot`, cancelling any in-flight slot
    /// task when no enabled UI subscribers remain for that slot.
    pub(crate) fn dec_slot_enabled(&self, slot: QuerySlotId) {
        let dropped_task = {
            let mut slots = self.slots.borrow_mut();
            let idx = slot.index();
            if let Some(cnt) = slots.enabled_counts.get_mut(idx) {
                *cnt = cnt.saturating_sub(1);
                if *cnt == 0 {
                    slots.slot_tasks.take(slot).map(|e| e.task)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(task) = dropped_task {
            task.cancel();
        }
    }

    /// Returns the platform sleep handle used for retry backoff and periodic query polling.
    #[inline]
    pub(crate) fn sleep_handle(&self) -> SleepHandle {
        self.sleep.clone()
    }

    /// Allocates a `<QuerySuspense>` slot ID with the allocator `SsrBoundaryRegistry` uses, so
    /// client and server assign identical IDs in render order.
    pub(crate) fn allocate_suspense_id(&self, explicit_id: Option<&str>) -> String {
        self.slots.borrow_mut().suspense_ids.allocate(explicit_id)
    }

    #[inline]
    pub(crate) fn spawn_query_fetch<P>(&self, handle: QueryHandle, inv_ver: u64)
    where
        P: Procedure<Effect = Query> + 'static,
        CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        self.spawn_slot_fetch(
            handle,
            inv_ver,
            self.client.retry_fetch::<P>(handle, &self.sleep),
        )
    }

    /// Applies `optimistic` synchronously, arms a pre-spawn rollback guard, and spawns
    /// `execute_action_with_handle::<P>` inside [`QueryClientProvider`]'s scope so unmounting the
    /// triggering leaf control never cancels the in-flight RPC.
    pub fn run_optimistic_action<P, Opt>(&self, args: P::Args, optimistic: Opt) -> bool
    where
        P: Procedure<Effect = Action>,
        CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        if !self.slots.borrow().alive {
            return false;
        }
        let client = self.client.clone();
        let opt_handle = client.apply_optimistic(optimistic);
        if opt_handle.touched_count() > 0 {
            let _ = self.flush_dirty_slots();
        }
        let mut opt_guard = OptimisticDropGuard {
            client: client.clone(),
            handle: Some(opt_handle),
        };
        self.spawn_in_provider(async move {
            let Some(handle) = opt_guard.handle.take() else {
                return;
            };
            let _ = client.execute_action_with_handle::<P>(&args, handle).await;
        })
        .is_some()
    }

    /// Spawns a future inside [`QueryClientProvider`]'s scope so leaf unmounts never cancel
    /// shared fetches or mutations while provider unmount cancels them cleanly.
    #[inline]
    pub(crate) fn spawn_in_provider(
        &self,
        fut: impl Future<Output = ()> + 'static,
    ) -> Option<Task> {
        if !self.slots.borrow().alive {
            return None;
        }
        spawn_in_scope(self.provider_scope, fut)
    }

    /// Returns `true` when an active provider-owned fetch or retry-backoff task is currently
    /// running for `(handle.slot, handle.generation, inv_ver)` in the current `clear_epoch`.
    pub(crate) fn has_active_slot_task_for(&self, handle: QueryHandle, inv_ver: u64) -> bool {
        let cur_clear = self.client.clear_epoch();
        self.slots
            .borrow()
            .slot_tasks
            .has_active_matching(handle, inv_ver, |&epoch| epoch == cur_clear)
    }

    /// Spawns (or replaces) the provider-owned fetch task for `(handle, inv_ver)`, cancelling any
    /// superseded prior task outside the `RefCell` borrow and clearing the entry via RAII drop.
    pub(crate) fn spawn_slot_fetch(
        &self,
        handle: QueryHandle,
        inv_ver: u64,
        fut: impl Future<Output = ()> + 'static,
    ) {
        let clear_epoch = self.client.clear_epoch();
        let seq = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return;
            }
            slots.slot_tasks.next_seq()
        };
        let guard = SlotTaskGuard {
            slots: Rc::clone(&self.slots),
            slot: handle.slot,
            seq,
        };
        let Some(task) = self.spawn_in_provider(async move {
            let _guard = guard;
            fut.await;
        }) else {
            return;
        };
        let prev =
            self.slots
                .borrow_mut()
                .slot_tasks
                .replace(handle, inv_ver, seq, task, clear_epoch);
        if let Some(prev) = prev {
            prev.task.cancel();
        }
    }

    /// Acquires (or refcount-increments) the detached [`Trigger`] for `slot`.
    ///
    /// Returns an already-disposed sentinel [`Trigger`] without allocating if the owning
    /// [`QueryClientProvider`] has already unmounted.
    pub fn acquire_slot_trigger(&self, slot: QuerySlotId, initial_ver: u32) -> Trigger {
        let mut slots = self.slots.borrow_mut();
        if !slots.alive {
            return self.dead_trigger;
        }
        slots.triggers.acquire(slot.index(), initial_ver)
    }

    /// Decrements the UI subscriber refcount for `slot`, cancelling any slot-owned fetch task and
    /// disposing the detached [`Trigger`] when it reaches zero.
    pub fn release_slot_trigger(&self, slot: QuerySlotId) {
        let (dropped_trig, dropped_task) = {
            let mut slots = self.slots.borrow_mut();
            if let Some(trig) = slots.triggers.release(slot.index()) {
                let task = slots.slot_tasks.take(slot).map(|e| e.task);
                (Some(trig), task)
            } else {
                (None, None)
            }
        };
        if let Some(task) = dropped_task {
            task.cancel();
        }
        if let Some(trig) = dropped_trig {
            trig.dispose();
        }
    }

    pub(crate) fn acquire_entity_record_trigger(
        &self,
        table: &str,
        id: &EntityId,
    ) -> Option<(EntityRecordToken, Trigger)> {
        let mut slots = self.slots.borrow_mut();
        if !slots.alive {
            return None;
        }
        Some(slots.entities.acquire_record(&self.entity_store, table, id))
    }

    pub(crate) fn release_entity_record_trigger(&self, token: EntityRecordToken) {
        let mut to_dispose = Vec::new();
        {
            let mut slots = self.slots.borrow_mut();
            slots.entities.release_record(token, &mut to_dispose);
        }
        for trig in to_dispose {
            trig.dispose();
        }
    }

    pub(crate) fn acquire_entity_table_trigger(&self, table: &str) -> Trigger {
        let mut slots = self.slots.borrow_mut();
        if !slots.alive {
            return self.dead_trigger;
        }
        slots.entities.acquire_table(&self.entity_store, table)
    }

    pub(crate) fn release_entity_table_trigger(&self, table: &str) {
        let dropped = self.slots.borrow_mut().entities.release_table(table);
        if let Some(trig) = dropped {
            trig.dispose();
        }
    }

    /// Drains dirty query slots, entity records/tables/promotions, outbox status, and realtime
    /// state transitions and notifies ONLY affected detached [`Trigger`]s (**0 heap allocations**
    /// in steady state).
    pub fn flush_dirty_slots(&self) -> usize {
        let mut did_remote_clear = false;
        let mut min_known_remote = 0u64;
        let (mut to_notify, cleared_tasks, off_frame_cancels, did_clear, arm_coalesce_rt) = loop {
            while self.drain_pending_remote_clear(min_known_remote) {
                did_remote_clear = true;
                min_known_remote = 0;
            }
            min_known_remote = 0;
            self.drain_pending_unauthorized();
            if self.has_pending_remote_clear() {
                continue;
            }

            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return 0;
            }
            let handled_remote = slots.last_handled_remote_clear_epoch;
            let (cur_clear, remote_clear) = self
                .client
                .drain_dirty_slots_unless_remote_clear(handled_remote, &mut slots.dirty_buf);
            if remote_clear > handled_remote {
                // A remote `ClearAll` landed after `drain_pending_remote_clear` returned (or a
                // second remote `ClearAll` arrived mid-drain): leave `last_clear_epoch` untouched
                // and run remote-clear teardown (`EntityStore::clear`, `RealtimeBridge::close`,
                // `on_remote_clear`) strictly before notifying `clear_trigger` or dirty slots.
                min_known_remote = remote_clear;
                drop(slots);
                continue;
            }

            let (cleared_tasks, did_clear) = if cur_clear != slots.last_clear_epoch {
                slots.last_clear_epoch = cur_clear;
                (
                    slots.slot_tasks.drain_matching(|e| e.extra < cur_clear),
                    true,
                )
            } else {
                (Vec::new(), false)
            };
            let off_frame_cancels = if slots.pending_off_frame_cancels.is_empty() {
                Vec::new()
            } else {
                core::mem::take(&mut slots.pending_off_frame_cancels)
            };
            let rt_dirty = self.realtime_dirty.load(Ordering::Acquire)
                && self.realtime_dirty.swap(false, Ordering::AcqRel);
            let want_arm_coalesce = core::mem::replace(&mut slots.pending_arm_coalesce, false);
            let arm_coalesce_rt = if (rt_dirty || want_arm_coalesce)
                && slots.coalesce_task.is_none()
                && let Some(ref rt) = slots.realtime
                && rt.coalesce_ms() > 0
                && rt.has_pending_coalesced()
            {
                Some(rt.clone())
            } else {
                None
            };
            let BridgeSlots {
                triggers,
                dirty_buf,
                to_notify_buf,
                entities,
                pending_off_frame_triggers,
                ..
            } = &mut *slots;
            to_notify_buf.clear();
            for trig in pending_off_frame_triggers.drain(..) {
                if !did_clear || trig != self.clear_trigger {
                    push_unique_trigger(to_notify_buf, trig);
                }
            }
            for &(slot, ver) in dirty_buf.iter() {
                triggers.push_if_changed(slot.index(), ver, to_notify_buf);
            }
            entities.flush_into(&self.entity_store, self.outbox_trigger, to_notify_buf);
            if rt_dirty || did_remote_clear {
                push_unique_trigger(to_notify_buf, self.realtime_trigger);
            }
            if did_remote_clear {
                push_unique_trigger(to_notify_buf, self.outbox_trigger);
            }
            break (
                core::mem::take(to_notify_buf),
                cleared_tasks,
                off_frame_cancels,
                did_clear,
                arm_coalesce_rt,
            );
        };

        for task in off_frame_cancels {
            task.cancel();
        }
        for entry in cleared_tasks {
            entry.task.cancel();
        }
        if let Some(rt) = arm_coalesce_rt {
            self.arm_coalesce_timer(&rt);
        }
        if did_clear {
            self.clear_trigger.notify();
        }
        let updated = to_notify.len();
        notify_triggers(&to_notify);
        to_notify.clear();
        let mut slots = self.slots.borrow_mut();
        if slots.to_notify_buf.capacity() < to_notify.capacity() {
            slots.to_notify_buf = to_notify;
        }
        updated + usize::from(did_clear)
    }

    /// Returns the number of live hook-acquired query/entity/table triggers currently mounted.
    pub fn live_trigger_count(&self) -> usize {
        let slots = self.slots.borrow();
        slots.triggers.live_count() + slots.entities.live_trigger_count()
    }
}

pub(crate) fn consume_bridge() -> QueryBridge {
    try_use_context::<QueryBridge>().unwrap_or_else(provider::missing_provider)
}

/// Returns the ambient [`QueryBridge`] from the nearest [`QueryClientProvider`].
#[inline]
pub fn use_query_bridge() -> QueryBridge {
    consume_bridge()
}

/// Returns a `Copy` session-reset callback invoking [`QueryBridge::reset_session`] on the nearest
/// [`QueryClientProvider`] (safe no-op if called after provider unmount).
pub fn use_session_reset() -> impl Fn() + Copy + 'static {
    let bridge = StoredValue::new(consume_bridge());
    move || {
        let _ = bridge.try_with(QueryBridge::reset_session);
    }
}
