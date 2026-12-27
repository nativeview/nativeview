//! Transport-erased [`ErasedQueryClient`], zero-polling `SurfaceWaker` drain hook, detached
//! `QuerySlotId -> Trigger` bridge ([`QueryBridge`]), and [`QueryClientProvider`].

use core::cell::RefCell;
use core::future::Future;
use core::marker::PhantomData;
use std::rc::Rc;

use nativeview_query::{
    OptimisticDropGuard, OptimisticTx, QueryHandle, QuerySlotId, Shared, SlotTaskTable,
    SuspenseIdAllocator,
};
#[cfg(not(target_arch = "wasm32"))]
pub use nativeview_query::{erased_query_client, erased_ssr_query_client};
pub use nativeview_query::{erased_query_client_with_clock, DynTransport, ErasedQueryClient};
use nativeview_reactive::{
    create_child_scope, current_scope_id, current_surface_waker, in_scope, notify_triggers,
    on_cleanup_in_scope, provide_context_in_scope, register_drain_hook, spawn_in_scope,
    try_use_context, ScopeId, SlotTriggerTable, Task, Trigger,
};
use nativeview_rpc::{Action, CborCodec, Procedure, Query, RpcCodec};
use nativeview_view::{ChildTarget, MountCx, View};

use crate::sleep::{default_sleep_callback, SleepHandle};

struct BridgeSlots {
    alive: bool,
    last_clear_epoch: u64,
    suspense_ids: SuspenseIdAllocator,
    triggers: SlotTriggerTable,
    slot_tasks: SlotTaskTable<Task, u64>,
    enabled_counts: Vec<u32>,
    dirty_buf: Vec<(QuerySlotId, u32)>,
    to_notify_buf: Vec<Trigger>,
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

/// Reactive UI-thread bridge connecting an [`ErasedQueryClient`] to detached per-slot
/// [`Trigger`]s and provider-scoped tasks owned by [`QueryClientProvider`]'s scope.
#[derive(Clone)]
pub struct QueryBridge {
    client: ErasedQueryClient,
    provider_scope: ScopeId,
    dead_trigger: Trigger,
    clear_trigger: Trigger,
    sleep: SleepHandle,
    slots: Rc<RefCell<BridgeSlots>>,
}

impl PartialEq for QueryBridge {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.slots, &other.slots)
    }
}

impl QueryBridge {
    pub(crate) fn new(
        client: ErasedQueryClient,
        provider_scope: ScopeId,
        sleep: SleepHandle,
    ) -> Self {
        let initial_clear_epoch = client.clear_epoch();
        Self {
            client,
            provider_scope,
            dead_trigger: Trigger::new_in_scope(provider_scope),
            clear_trigger: Trigger::new_in_scope(provider_scope),
            sleep,
            slots: Rc::new(RefCell::new(BridgeSlots {
                alive: true,
                last_clear_epoch: initial_clear_epoch,
                suspense_ids: SuspenseIdAllocator::default(),
                triggers: SlotTriggerTable::with_capacity(16),
                slot_tasks: SlotTaskTable::with_capacity(16),
                enabled_counts: Vec::with_capacity(16),
                dirty_buf: Vec::with_capacity(16),
                to_notify_buf: Vec::with_capacity(16),
            })),
        }
    }

    pub(crate) fn current() -> Self {
        consume_bridge()
    }

    fn mark_unmounted(&self) {
        let (to_dispose, tasks_to_cancel) = {
            let mut slots = self.slots.borrow_mut();
            slots.alive = false;
            slots.enabled_counts.clear();
            (slots.triggers.drain_all(), slots.slot_tasks.drain_all())
        };
        for entry in tasks_to_cancel {
            entry.task.cancel();
        }
        for trig in to_dispose {
            trig.dispose();
        }
        self.clear_trigger.dispose();
        self.dead_trigger.dispose();
    }

    /// Returns the provider-wide trigger notified whenever [`nativeview_query::QueryClient::clear`]
    /// advances `clear_epoch`.
    #[inline]
    pub(crate) fn clear_trigger(&self) -> Trigger {
        self.clear_trigger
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

    /// Returns a reference to the wrapped transport-erased [`ErasedQueryClient`].
    #[inline]
    pub fn client(&self) -> &ErasedQueryClient {
        &self.client
    }

    /// Returns the reactive [`ScopeId`] owned by [`QueryClientProvider`].
    #[inline]
    pub fn provider_scope(&self) -> ScopeId {
        self.provider_scope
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
    pub(crate) fn spawn_in_provider(&self, fut: impl Future<Output = ()> + 'static) -> Option<Task> {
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
        let prev = self
            .slots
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

    /// Drains dirty `(QuerySlotId, data_version)` pairs from [`nativeview_query::QueryClient`] and notifies ONLY
    /// affected detached [`Trigger`]s (**0 heap allocations** in steady state).
    pub fn flush_dirty_slots(&self) -> usize {
        let (mut to_notify, cleared_tasks, did_clear) = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return 0;
            }
            let cur_clear = self.client.clear_epoch();
            let (cleared_tasks, did_clear) = if cur_clear != slots.last_clear_epoch {
                slots.last_clear_epoch = cur_clear;
                (
                    slots.slot_tasks.drain_matching(|e| e.extra < cur_clear),
                    true,
                )
            } else {
                (Vec::new(), false)
            };
            let BridgeSlots {
                triggers,
                dirty_buf,
                to_notify_buf,
                ..
            } = &mut *slots;
            to_notify_buf.clear();
            self.client.drain_dirty_slots(dirty_buf);
            for &(slot, ver) in dirty_buf.iter() {
                triggers.push_if_changed(slot.index(), ver, to_notify_buf);
            }
            (core::mem::take(to_notify_buf), cleared_tasks, did_clear)
        };
        for entry in cleared_tasks {
            entry.task.cancel();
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

    /// Returns the number of live slot triggers currently held by mounted UI hooks.
    pub fn live_trigger_count(&self) -> usize {
        self.slots.borrow().triggers.live_count()
    }
}

pub(crate) fn consume_bridge() -> QueryBridge {
    try_use_context::<QueryBridge>()
        .expect("nativeview-query-view hooks must be called inside a QueryClientProvider")
}

/// Provides an [`ErasedQueryClient`] and its zero-polling [`QueryBridge`] to descendant views.
///
/// `children` is a lazy `FnOnce() -> V` closure invoked inside the provider's child scope after
/// [`QueryBridge`] context is installed, so hooks called inside `children` always see the client.
pub struct QueryClientProvider<F, V> {
    client: ErasedQueryClient,
    sleep: Option<SleepHandle>,
    ssr_hydration: bool,
    children: F,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> QueryClientProvider<F, V> {
    /// Creates a [`QueryClientProvider`] wrapping lazy `children` with `client`.
    ///
    /// On browser `wasm32` (`feature = "web-dom"`), automatic `NV0Q` SSR query hydration is
    /// enabled by default; call [`Self::ssr_hydration`] with `false` to opt out.
    #[inline]
    pub fn new(client: ErasedQueryClient, children: F) -> Self {
        Self {
            client,
            sleep: None,
            ssr_hydration: true,
            children,
            _marker: PhantomData,
        }
    }

    /// Overrides the exponential retry-backoff timer (defaults to [`nativeview_timer::sleep_ms`]).
    #[inline]
    pub fn sleep(mut self, sleep: SleepHandle) -> Self {
        self.sleep = Some(sleep);
        self
    }

    /// Enables or disables automatic browser `NV0Q` SSR query hydration (enabled by default).
    #[inline]
    pub fn ssr_hydration(mut self, enabled: bool) -> Self {
        self.ssr_hydration = enabled;
        self
    }
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> View for QueryClientProvider<F, V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = current_scope_id();
        let Some(provider_scope) = create_child_scope(parent_scope) else {
            return;
        };
        let client = self.client;
        let sleep_handle = self
            .sleep
            .unwrap_or_else(|| SleepHandle(default_sleep_callback()));
        let ssr_hydration = self.ssr_hydration;
        let children = self.children;

        in_scope(provider_scope, || {
            let bridge = QueryBridge::new(client.clone(), provider_scope, sleep_handle);
            let surface_waker = current_surface_waker();
            let wake_token = client.set_wake_callback(Shared::new(move || {
                surface_waker.wake();
            }));

            let bridge_for_hook = bridge.clone();
            let _ = register_drain_hook(provider_scope, move || {
                let _ = bridge_for_hook.flush_dirty_slots();
            });

            let ssr_guard =
                ssr_hydration.then(|| crate::ssr_hydrate::attach_ssr_query_hydration(&client));

            let bridge_for_drop = bridge.clone();
            let client_for_drop = client.clone();
            on_cleanup_in_scope(provider_scope, move || {
                // Detaches SSR hydration (a no-op guard off the web DOM) when the provider unmounts.
                let _detach_ssr_hydration = ssr_guard;
                bridge_for_drop.mark_unmounted();
                client_for_drop.clear_wake_callback(wake_token);
            });

            provide_context_in_scope(provider_scope, bridge);
            (children)().mount(cx, target);
        });
    }
}
