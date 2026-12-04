//! Transport-erased [`ErasedQueryClient`], lock-free cross-thread wake notifier, dense recycled
//! `QuerySlotId` -> `Signal<u32>` bridge, and [`QueryClientProvider`].

use core::cell::RefCell;
use core::future::{poll_fn, Future};
use core::task::{Poll, Waker};
use std::rc::Rc;

use dioxus_core::{
    current_scope_id, provide_context, spawn, try_consume_context, use_drop, use_hook, Element,
    Runtime, ScopeId, Task,
};
use dioxus_core_macro::{component, Props};
use nativeview_dioxus::rsx;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_query::{
    OptimisticDropGuard, OptimisticTx, QueryHandle, QuerySlotId, Shared, SlotTaskTable,
    SuspenseIdAllocator,
};
#[cfg(not(target_arch = "wasm32"))]
pub use nativeview_query::{erased_query_client, erased_ssr_query_client};
pub use nativeview_query::{erased_query_client_with_clock, DynTransport, ErasedQueryClient};
use nativeview_rpc::{Action, CborCodec, Procedure, Query, RpcCodec};

use crate::sleep::{default_sleep_callback, SleepHandle};

#[cfg(not(target_arch = "wasm32"))]
mod wake_notifier {
    use core::sync::atomic::{AtomicBool, Ordering};
    use core::task::{Context, Poll, Waker};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    pub(crate) struct WakeNotifier(Arc<Inner>);

    #[derive(Default)]
    struct Inner {
        notified: AtomicBool,
        waker: Mutex<Option<Waker>>,
    }

    impl WakeNotifier {
        pub(crate) fn notify(&self) {
            self.0.notified.store(true, Ordering::Release);
            let waker = self.0.waker.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(w) = waker {
                w.wake();
            }
        }

        pub(crate) fn poll_wait(&self, cx: &mut Context<'_>) -> Poll<()> {
            if self.0.notified.swap(false, Ordering::AcqRel) {
                return Poll::Ready(());
            }
            let mut slot = self.0.waker.lock().unwrap_or_else(|e| e.into_inner());
            if self.0.notified.swap(false, Ordering::AcqRel) {
                return Poll::Ready(());
            }
            *slot = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wake_notifier {
    use core::cell::{Cell, RefCell};
    use core::task::{Context, Poll, Waker};
    use std::rc::Rc;

    #[derive(Clone, Default)]
    pub(crate) struct WakeNotifier(Rc<Inner>);

    #[derive(Default)]
    struct Inner {
        notified: Cell<bool>,
        waker: RefCell<Option<Waker>>,
    }

    impl WakeNotifier {
        pub(crate) fn notify(&self) {
            self.0.notified.set(true);
            if let Some(w) = self.0.waker.borrow_mut().take() {
                w.wake();
            }
        }

        pub(crate) fn poll_wait(&self, cx: &mut Context<'_>) -> Poll<()> {
            if self.0.notified.replace(false) {
                return Poll::Ready(());
            }
            *self.0.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

use wake_notifier::WakeNotifier;

struct BridgeSlots {
    alive: bool,
    suspense_ids: SuspenseIdAllocator,
    signals: Vec<Option<(Signal<u32>, u32)>>,
    slot_tasks: SlotTaskTable<Task, Vec<Waker>>,
    dirty_buf: Vec<(QuerySlotId, u32)>,
    to_update_buf: Vec<(Signal<u32>, u32)>,
}

struct SlotTaskGuard {
    slots: Rc<RefCell<BridgeSlots>>,
    slot: QuerySlotId,
    seq: u64,
}

impl Drop for SlotTaskGuard {
    fn drop(&mut self) {
        let waiters = if let Ok(mut slots) = self.slots.try_borrow_mut() {
            slots
                .slot_tasks
                .take_if_seq(self.slot, self.seq)
                .map(|e| e.extra)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        for w in waiters {
            w.wake();
        }
    }
}

/// Reactive UI-thread bridge connecting an [`ErasedQueryClient`] to dense recycled per-slot
/// `Signal<u32>`s and provider-scoped tasks owned by [`QueryClientProvider`]'s scope.
#[derive(Clone)]
pub struct DioxusQueryBridge {
    client: ErasedQueryClient,
    provider_scope: ScopeId,
    sleep: SleepHandle,
    slots: Rc<RefCell<BridgeSlots>>,
}

impl PartialEq for DioxusQueryBridge {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.slots, &other.slots)
    }
}

impl DioxusQueryBridge {
    fn new(client: ErasedQueryClient, provider_scope: ScopeId, sleep: SleepHandle) -> Self {
        Self {
            client,
            provider_scope,
            sleep,
            slots: Rc::new(RefCell::new(BridgeSlots {
                alive: true,
                suspense_ids: SuspenseIdAllocator::default(),
                signals: Vec::new(),
                slot_tasks: SlotTaskTable::new(),
                dirty_buf: Vec::with_capacity(16),
                to_update_buf: Vec::with_capacity(16),
            })),
        }
    }

    pub(crate) fn current() -> Self {
        consume_bridge()
    }

    fn mark_unmounted(&self) {
        self.slots.borrow_mut().alive = false;
    }

    #[inline]
    pub fn client(&self) -> &ErasedQueryClient {
        &self.client
    }

    /// Allocates a `<QuerySuspense>` slot ID with the allocator `SsrBoundaryRegistry` uses, so
    /// client and server assign identical IDs in render order.
    pub(crate) fn allocate_suspense_id(&self, explicit_id: Option<&str>) -> String {
        self.slots.borrow_mut().suspense_ids.allocate(explicit_id)
    }

    #[inline]
    pub(crate) fn spawn_query_fetch<P>(&self, handle: QueryHandle, inv_ver: u64)
    where
        P: Procedure<Effect = Query>,
        CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        self.spawn_slot_fetch(
            handle,
            inv_ver,
            self.client.retry_fetch::<P>(handle, &self.sleep),
        )
    }

    /// Applies `optimistic` synchronously on the caller's click frame, arms a pre-spawn rollback
    /// guard, and spawns `execute_action_with_handle::<P>` inside [`QueryClientProvider`]'s scope
    /// so unmounting the triggering leaf control never cancels the in-flight RPC.
    ///
    /// Returns `false` (without applying optimistic state) if the provider is already unmounted.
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
            self.flush_dirty_slots();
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

    /// Spawns a future inside [`QueryClientProvider`]'s scope (registered in `spawned_tasks`) so
    /// leaf component unmounts never cancel shared fetches or mutations while provider unmount
    /// drops every pending task cleanly before its first poll.
    #[inline]
    pub(crate) fn spawn_in_provider(&self, fut: impl Future<Output = ()> + 'static) -> Option<Task> {
        if !self.slots.borrow().alive {
            return None;
        }
        Some(Runtime::current().in_scope(self.provider_scope, || spawn(fut)))
    }

    /// Returns `true` when an active provider-owned fetch or retry-backoff task is currently
    /// running for `(handle.slot, handle.generation, inv_ver)`.
    pub(crate) fn has_active_slot_task_for(&self, handle: QueryHandle, inv_ver: u64) -> bool {
        self.slots
            .borrow()
            .slot_tasks
            .has_active_for(handle, inv_ver)
    }

    /// Suspends until the provider-owned fetch task for `(handle, inv_ver)` completes, is
    /// superseded, or is cancelled (zero polling, safe for multiple sibling `<QuerySuspense>`
    /// waiters sharing one slot task).
    pub(crate) async fn wait_for_slot_task(&self, handle: QueryHandle, inv_ver: u64) {
        poll_fn(|cx| {
            let mut slots = self.slots.borrow_mut();
            let Some(entry) = slots.slot_tasks.get_mut(handle.slot) else {
                return Poll::Ready(());
            };
            if entry.slot_gen != handle.generation || entry.inv_ver != inv_ver {
                return Poll::Ready(());
            }
            if !entry.extra.iter().any(|w| w.will_wake(cx.waker())) {
                entry.extra.push(cx.waker().clone());
            }
            Poll::Pending
        })
        .await;
    }

    /// Spawns (or replaces) the provider-owned fetch task for `(handle, inv_ver)`, cancelling any
    /// superseded prior task outside the `RefCell` borrow and clearing the entry automatically via
    /// RAII when the task completes or drops so finished failures never block later mounts.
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
            .replace(handle, inv_ver, seq, task, Vec::new());
        if let Some(prev) = prev {
            prev.task.cancel();
            for w in prev.extra {
                w.wake();
            }
        }
    }

    /// Acquires (or refcount-increments) the dense `Signal<u32>` for `slot`, allocating it inside
    /// `QueryClientProvider`'s scope so child unmounts never invalidate sibling subscribers.
    pub(crate) fn acquire_slot_signal(&self, slot: QuerySlotId, initial_ver: u32) -> Signal<u32> {
        let mut slots = self.slots.borrow_mut();
        let idx = slot.index();
        if idx >= slots.signals.len() {
            slots.signals.resize(idx + 1, None);
        }
        if let Some((sig, count)) = slots.signals[idx].as_mut() {
            *count = count.saturating_add(1);
            return *sig;
        }
        let sig = Signal::new_in_scope(initial_ver, self.provider_scope);
        slots.signals[idx] = Some((sig, 1));
        sig
    }

    /// Decrements the UI subscriber refcount for `slot`, cancelling any slot-owned fetch task and
    /// calling `manually_drop()` when it reaches zero so recycled slots never leak Dioxus signals.
    pub(crate) fn release_slot_signal(&self, slot: QuerySlotId) {
        let mut slots = self.slots.borrow_mut();
        let idx = slot.index();
        if let Some((sig, count)) = slots.signals.get_mut(idx).and_then(Option::as_mut) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                let sig = *sig;
                slots.signals[idx] = None;
                let entry = slots.slot_tasks.take(slot);
                drop(slots);
                if let Some(entry) = entry {
                    entry.task.cancel();
                    for w in entry.extra {
                        w.wake();
                    }
                }
                sig.manually_drop();
            }
        }
    }

    /// Drains dirty `(QuerySlotId, data_version)` pairs from [`QueryClient`] and updates ONLY the
    /// affected slot `Signal<u32>`s on the Dioxus UI thread (zero bridge heap allocations in
    /// steady state).
    pub fn flush_dirty_slots(&self) {
        let mut to_update = {
            let mut slots = self.slots.borrow_mut();
            let BridgeSlots {
                signals,
                dirty_buf,
                to_update_buf,
                ..
            } = &mut *slots;
            to_update_buf.clear();
            self.client.drain_dirty_slots(dirty_buf);
            for &(slot, ver) in dirty_buf.iter() {
                if let Some((sig, _)) = signals.get(slot.index()).and_then(Option::as_ref)
                    && *sig.peek() != ver
                {
                    to_update_buf.push((*sig, ver));
                }
            }
            core::mem::take(to_update_buf)
        };
        for &(mut sig, ver) in &to_update {
            sig.set(ver);
        }
        to_update.clear();
        let mut slots = self.slots.borrow_mut();
        if slots.to_update_buf.capacity() < to_update.capacity() {
            slots.to_update_buf = to_update;
        }
    }

    /// Returns the number of live slot signals currently held by mounted UI hooks.
    pub fn live_signal_count(&self) -> usize {
        self.slots
            .borrow()
            .signals
            .iter()
            .filter(|entry| entry.is_some())
            .count()
    }
}

pub(crate) fn consume_bridge() -> DioxusQueryBridge {
    try_consume_context::<DioxusQueryBridge>().expect(
        "nativeview-query-dioxus hooks must be called inside a <QueryClientProvider>",
    )
}

/// Provides an [`ErasedQueryClient`] and its zero-polling wake bridge to descendant components.
///
/// Pass an optional `sleep` handle to override the exponential retry-backoff timer (defaults to
/// [`nativeview_timer::sleep_ms`]; tests inject a deterministic mock).
#[component]
pub fn QueryClientProvider(
    client: ErasedQueryClient,
    #[props(default)] sleep: Option<SleepHandle>,
    children: Element,
) -> Element {
    let client_for_drop = client.clone();
    let (wake_token, bridge_for_drop) = use_hook(move || {
        let scope = current_scope_id();
        let sleep_handle = sleep.unwrap_or_else(|| SleepHandle(default_sleep_callback()));
        let bridge = DioxusQueryBridge::new(client.clone(), scope, sleep_handle);
        let notifier = WakeNotifier::default();
        let wake_notifier = notifier.clone();
        let token = client.set_wake_callback(Shared::new(move || {
            wake_notifier.notify();
        }));
        // Trigger one initial async drain after mount so pre-existing dirty slots flush without
        // mutating signals inside `QueryClientProvider`'s own render body.
        notifier.notify();
        let bridge_for_task = bridge.clone();
        spawn(async move {
            loop {
                poll_fn(|cx| notifier.poll_wait(cx)).await;
                bridge_for_task.flush_dirty_slots();
            }
        });
        provide_context(bridge.clone());
        (token, bridge)
    });

    use_drop(move || {
        bridge_for_drop.mark_unmounted();
        client_for_drop.clear_wake_callback(wake_token);
    });

    rsx! { {children} }
}
