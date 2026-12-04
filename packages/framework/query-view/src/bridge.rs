//! Transport-erased [`ErasedQueryClient`], zero-polling `SurfaceWaker` drain hook, detached
//! `QuerySlotId -> Trigger` bridge ([`QueryBridge`]), and [`QueryClientProvider`].

use core::cell::RefCell;
use core::future::Future;
use core::marker::PhantomData;
use std::rc::Rc;

use nativeview_query::{
    Clock, OptimisticHandle, OptimisticTx, QueryClient, QueryClientConfig, QueryHandle,
    QuerySlotId, Shared,
};
use nativeview_reactive::{
    batch, create_child_scope, current_scope_id, current_surface_waker, in_scope,
    on_cleanup_in_scope, provide_context_in_scope, register_drain_hook, spawn_in_scope,
    try_use_context, ScopeId, Task, Trigger,
};
use nativeview_rpc::{
    Action, BoxFuture, CborCodec, Procedure, RawCall, RawReply, RpcCodec, Transport, TransportError,
};
use nativeview_view::{ChildTarget, MountCx, View};

use crate::sleep::{default_sleep_callback, SleepHandle};
use crate::suspense::SuspenseIdAllocator;

/// Object-safe type-erased [`Transport`] wrapper so shared cross-platform UI components never
/// thread `<T: Transport>` generics across Web, Native, and SSR.
#[derive(Clone)]
pub struct DynTransport(Shared<dyn Transport>);

impl DynTransport {
    #[inline]
    pub fn new<T: Transport>(transport: T) -> Self {
        Self(Shared::new(transport))
    }
}

impl Transport for DynTransport {
    #[inline]
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        self.0.call_raw(req)
    }
}

/// Concrete transport-erased [`QueryClient`] used inside [`QueryClientProvider`] and UI hooks.
pub type ErasedQueryClient = QueryClient<DynTransport, CborCodec>;

/// Pre-spawn RAII guard rolling back an optimistic layer if its provider-scoped task is dropped
/// before first poll (e.g. provider unmount).
pub(crate) struct OptimisticDropGuard {
    pub(crate) client: ErasedQueryClient,
    pub(crate) handle: Option<OptimisticHandle>,
}

impl Drop for OptimisticDropGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take()
            && handle.touched_count() > 0
        {
            self.client.rollback_optimistic(&handle);
        }
    }
}

/// Creates an interactive [`ErasedQueryClient`] backed by any native [`Transport`] and
/// [`nativeview_query::SystemClock`].
#[cfg(not(target_arch = "wasm32"))]
pub fn erased_query_client<T: Transport>(transport: T) -> ErasedQueryClient {
    QueryClient::new(DynTransport::new(transport))
}

/// Creates a per-request SSR [`ErasedQueryClient`] in [`nativeview_query::QueryMode::Ssr`].
#[cfg(not(target_arch = "wasm32"))]
pub fn erased_ssr_query_client<T: Transport>(transport: T) -> ErasedQueryClient {
    QueryClient::ssr(DynTransport::new(transport))
}

/// Creates an [`ErasedQueryClient`] with an explicit [`Clock`] and [`QueryClientConfig`]
/// (required on `wasm32`, e.g. with `nativeview_http_web::BrowserClock`).
pub fn erased_query_client_with_clock<T: Transport>(
    transport: T,
    clock: Shared<dyn Clock>,
    config: QueryClientConfig,
) -> ErasedQueryClient {
    QueryClient::with_clock(
        DynTransport::new(transport),
        CborCodec::default(),
        clock,
        config,
    )
}

struct SlotTriggerEntry {
    trigger: Trigger,
    last_ver: u32,
    refcount: u32,
}

struct SlotTaskEntry {
    seq: u64,
    slot_gen: u32,
    inv_ver: u64,
    task: Task,
}

struct BridgeSlots {
    alive: bool,
    next_task_seq: u64,
    suspense_ids: SuspenseIdAllocator,
    triggers: Vec<Option<SlotTriggerEntry>>,
    slot_tasks: Vec<Option<SlotTaskEntry>>,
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
            && let Some(entry) = slots.slot_tasks.get_mut(self.slot.index())
            && entry.as_ref().is_some_and(|e| e.seq == self.seq)
        {
            let _ = entry.take();
            slots
                .triggers
                .get(self.slot.index())
                .and_then(Option::as_ref)
                .map(|e| e.trigger)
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
        Self {
            client,
            provider_scope,
            dead_trigger: Trigger::new_in_scope(provider_scope),
            sleep,
            slots: Rc::new(RefCell::new(BridgeSlots {
                alive: true,
                next_task_seq: 1,
                suspense_ids: SuspenseIdAllocator::default(),
                triggers: Vec::with_capacity(16),
                slot_tasks: Vec::with_capacity(16),
                dirty_buf: Vec::with_capacity(16),
                to_notify_buf: Vec::with_capacity(16),
            })),
        }
    }

    fn mark_unmounted(&self) {
        let (to_dispose, tasks_to_cancel): (Vec<Trigger>, Vec<Task>) = {
            let mut slots = self.slots.borrow_mut();
            slots.alive = false;
            let trigs = slots
                .triggers
                .drain(..)
                .flatten()
                .map(|e| e.trigger)
                .collect();
            let tasks = slots
                .slot_tasks
                .drain(..)
                .flatten()
                .map(|e| e.task)
                .collect();
            (trigs, tasks)
        };
        for task in tasks_to_cancel {
            task.cancel();
        }
        for trig in to_dispose {
            trig.dispose();
        }
        self.dead_trigger.dispose();
    }

    #[inline]
    pub fn client(&self) -> &ErasedQueryClient {
        &self.client
    }

    #[inline]
    pub fn provider_scope(&self) -> ScopeId {
        self.provider_scope
    }

    /// Allocates a `<QuerySuspense>` slot ID with the allocator `SsrBoundaryRegistry` uses, so
    /// client and server assign identical IDs in render order.
    pub(crate) fn allocate_suspense_id(&self, explicit_id: Option<&str>) -> String {
        self.slots.borrow_mut().suspense_ids.allocate(explicit_id)
    }

    #[inline]
    pub(crate) fn sleep_ms(&self, ms: u32) -> BoxFuture<'static, ()> {
        self.sleep.sleep_ms(ms)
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
    /// running for `(handle.slot, handle.generation, inv_ver)`.
    pub(crate) fn has_active_slot_task_for(&self, handle: QueryHandle, inv_ver: u64) -> bool {
        self.slots
            .borrow()
            .slot_tasks
            .get(handle.slot.index())
            .and_then(Option::as_ref)
            .is_some_and(|entry| entry.slot_gen == handle.generation && entry.inv_ver == inv_ver)
    }

    /// Spawns (or replaces) the provider-owned fetch task for `(handle, inv_ver)`, cancelling any
    /// superseded prior task outside the `RefCell` borrow and clearing the entry via RAII drop.
    pub(crate) fn spawn_slot_fetch(
        &self,
        handle: QueryHandle,
        inv_ver: u64,
        fut: impl Future<Output = ()> + 'static,
    ) {
        let seq = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return;
            }
            let seq = slots.next_task_seq;
            slots.next_task_seq = slots.next_task_seq.wrapping_add(1).max(1);
            seq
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
        let prev = {
            let mut slots = self.slots.borrow_mut();
            let idx = handle.slot.index();
            if idx >= slots.slot_tasks.len() {
                slots.slot_tasks.resize_with(idx + 1, || None);
            }
            slots.slot_tasks[idx].replace(SlotTaskEntry {
                seq,
                slot_gen: handle.generation,
                inv_ver,
                task,
            })
        };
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
        let idx = slot.index();
        if idx >= slots.triggers.len() {
            slots.triggers.resize_with(idx + 1, || None);
        }
        if let Some(entry) = slots.triggers[idx].as_mut() {
            entry.refcount = entry.refcount.saturating_add(1);
            return entry.trigger;
        }
        let trigger = Trigger::new_detached();
        slots.triggers[idx] = Some(SlotTriggerEntry {
            trigger,
            last_ver: initial_ver,
            refcount: 1,
        });
        trigger
    }

    /// Decrements the UI subscriber refcount for `slot`, cancelling any slot-owned fetch task and
    /// disposing the detached [`Trigger`] when it reaches zero.
    pub fn release_slot_trigger(&self, slot: QuerySlotId) {
        let (dropped_trig, dropped_task) = {
            let mut slots = self.slots.borrow_mut();
            let idx = slot.index();
            if let Some(entry) = slots.triggers.get_mut(idx).and_then(Option::as_mut) {
                entry.refcount = entry.refcount.saturating_sub(1);
                if entry.refcount == 0 {
                    let trig = slots.triggers[idx].take().map(|e| e.trigger);
                    let task = slots
                        .slot_tasks
                        .get_mut(idx)
                        .and_then(Option::take)
                        .map(|e| e.task);
                    (trig, task)
                } else {
                    (None, None)
                }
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

    /// Drains dirty `(QuerySlotId, data_version)` pairs from [`QueryClient`] and notifies ONLY
    /// affected detached [`Trigger`]s (**0 heap allocations** in steady state).
    pub fn flush_dirty_slots(&self) -> usize {
        let mut to_notify = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return 0;
            }
            let BridgeSlots {
                triggers,
                dirty_buf,
                to_notify_buf,
                ..
            } = &mut *slots;
            to_notify_buf.clear();
            self.client.drain_dirty_slots(dirty_buf);
            for &(slot, ver) in dirty_buf.iter() {
                if let Some(entry) = triggers.get_mut(slot.index()).and_then(Option::as_mut)
                    && entry.last_ver != ver
                {
                    entry.last_ver = ver;
                    to_notify_buf.push(entry.trigger);
                }
            }
            core::mem::take(to_notify_buf)
        };
        let updated = to_notify.len();
        if updated == 1 {
            to_notify[0].notify();
        } else if updated > 1 {
            batch(|| {
                for &trig in &to_notify {
                    trig.notify();
                }
            });
        }
        to_notify.clear();
        let mut slots = self.slots.borrow_mut();
        if slots.to_notify_buf.capacity() < to_notify.capacity() {
            slots.to_notify_buf = to_notify;
        }
        updated
    }

    /// Returns the number of live slot triggers currently held by mounted UI hooks.
    pub fn live_trigger_count(&self) -> usize {
        self.slots
            .borrow()
            .triggers
            .iter()
            .filter(|entry| entry.is_some())
            .count()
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
    children: F,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> QueryClientProvider<F, V> {
    /// Creates a [`QueryClientProvider`] wrapping lazy `children` with `client`.
    #[inline]
    pub fn new(client: ErasedQueryClient, children: F) -> Self {
        Self {
            client,
            sleep: None,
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

            let bridge_for_drop = bridge.clone();
            let client_for_drop = client.clone();
            on_cleanup_in_scope(provider_scope, move || {
                bridge_for_drop.mark_unmounted();
                client_for_drop.clear_wake_callback(wake_token);
            });

            provide_context_in_scope(provider_scope, bridge);
            (children)().mount(cx, target);
        });
    }
}
