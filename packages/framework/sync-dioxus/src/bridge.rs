//! Dense recycled `SyncSlotId -> Signal<u32>` UI bridge, split `presence_meta_signal` /
//! `presence_cursor_signal` / `status_signal` isolation, zero-polling wake notifier, and
//! [`RoomProvider`].

use core::cell::RefCell;
use core::future::poll_fn;
use std::rc::Rc;

use dioxus_core::{
    current_scope_id, provide_context, spawn, try_consume_context, use_drop, use_hook, Element,
    ScopeId,
};
use dioxus_core_macro::{component, Props};
use dioxus_signals::{CopyValue, ReadableExt, Signal, WritableExt};
use nativeview_dioxus::rsx;
use nativeview_sync::{RoomStatus, Shared, SyncSlotId};

use crate::runtime::RoomHandle;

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

const MAX_POOLED_SIGNALS: usize = 256;

struct BridgeSlots {
    alive: bool,
    signals: Vec<Option<(Signal<u32>, u32)>>,
    free_signals: Vec<Signal<u32>>,
    dirty_buf: Vec<(SyncSlotId, u32)>,
    to_update_buf: Vec<(Signal<u32>, u32)>,
}

/// Reactive UI-thread bridge connecting a [`RoomHandle`] to dense recycled per-slot `Signal<u32>`s
/// and split `status_signal` / `presence_meta_signal` / `presence_cursor_signal` signals owned by
/// [`RoomProvider`]'s scope.
#[derive(Clone)]
pub struct DioxusSyncBridge {
    room: RoomHandle,
    provider_scope: ScopeId,
    status_signal: Signal<u32>,
    presence_meta_signal: Signal<u32>,
    presence_cursor_signal: Signal<u32>,
    presence_local_cursor_signal: Signal<u32>,
    slots: Rc<RefCell<BridgeSlots>>,
}

impl PartialEq for DioxusSyncBridge {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.slots, &other.slots)
    }
}

impl DioxusSyncBridge {
    /// Creates a new reactive bridge owning all its signals inside `provider_scope`.
    pub fn new_in_scope(room: RoomHandle, provider_scope: ScopeId) -> Self {
        let vers = room.current_ui_versions();
        Self {
            room,
            provider_scope,
            status_signal: Signal::new_in_scope(vers.status_version, provider_scope),
            presence_meta_signal: Signal::new_in_scope(vers.presence_meta_version, provider_scope),
            presence_cursor_signal: Signal::new_in_scope(
                vers.presence_cursor_version,
                provider_scope,
            ),
            presence_local_cursor_signal: Signal::new_in_scope(
                vers.presence_local_cursor_version,
                provider_scope,
            ),
            slots: Rc::new(RefCell::new(BridgeSlots {
                alive: true,
                signals: Vec::with_capacity(32),
                free_signals: Vec::new(),
                dirty_buf: Vec::with_capacity(32),
                to_update_buf: Vec::with_capacity(32),
            })),
        }
    }

    #[inline]
    pub(crate) fn is_alive(&self) -> bool {
        self.slots.borrow().alive
    }

    #[inline]
    pub(crate) fn mark_unmounted(&self) {
        let mut slots = self.slots.borrow_mut();
        slots.alive = false;
        slots.free_signals.clear();
    }

    #[inline]
    pub fn room(&self) -> &RoomHandle {
        &self.room
    }

    #[inline]
    pub fn status_signal(&self) -> Signal<u32> {
        self.status_signal
    }

    #[inline]
    pub fn presence_meta_signal(&self) -> Signal<u32> {
        self.presence_meta_signal
    }

    #[inline]
    pub fn presence_cursor_signal(&self) -> Signal<u32> {
        self.presence_cursor_signal
    }

    #[inline]
    pub fn presence_local_cursor_signal(&self) -> Signal<u32> {
        self.presence_local_cursor_signal
    }

    /// Acquires (or increments refcount on) the dense `Signal<u32>` for `slot` inside
    /// `RoomProvider`'s scope, recycling pooled signals to prevent unbounded `OwnerInner.owned`
    /// tombstone growth across repeated key switches.
    pub fn acquire_slot_signal(&self, slot: SyncSlotId, initial_ver: u32) -> Signal<u32> {
        enum SlotAcquire {
            Existing(Signal<u32>),
            Recycled(Signal<u32>),
            Created(Signal<u32>),
        }
        let outcome = {
            let mut slots = self.slots.borrow_mut();
            let idx = slot.index();
            if idx >= slots.signals.len() {
                slots.signals.resize(idx + 1, None);
            }
            if let Some((sig, count)) = slots.signals[idx].as_mut() {
                *count = count.saturating_add(1);
                SlotAcquire::Existing(*sig)
            } else if let Some(sig) = slots.free_signals.pop() {
                slots.signals[idx] = Some((sig, 1));
                SlotAcquire::Recycled(sig)
            } else {
                let sig = Signal::new_in_scope(initial_ver, self.provider_scope);
                slots.signals[idx] = Some((sig, 1));
                SlotAcquire::Created(sig)
            }
        };
        match outcome {
            SlotAcquire::Existing(sig) | SlotAcquire::Created(sig) => sig,
            SlotAcquire::Recycled(mut sig) => {
                if let Ok(mut w) = sig.try_write() {
                    *w = initial_ver;
                }
                sig
            }
        }
    }

    /// Decrements the UI subscriber refcount for `slot`, returning the signal to the bounded pool
    /// (or calling `manually_drop()` when the pool is full or unmounted) so key switches and
    /// unmounts never leak Dioxus signals or grow `OwnerInner.owned` unboundedly.
    pub fn release_slot_signal(&self, slot: SyncSlotId) {
        let dropped = {
            let mut slots = self.slots.borrow_mut();
            let idx = slot.index();
            if let Some((sig, count)) = slots.signals.get_mut(idx).and_then(Option::as_mut) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    let sig = *sig;
                    slots.signals[idx] = None;
                    if slots.alive && slots.free_signals.len() < MAX_POOLED_SIGNALS {
                        slots.free_signals.push(sig);
                        None
                    } else {
                        Some(sig)
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(sig) = dropped {
            sig.manually_drop();
        }
    }

    /// Drains dirty `(SyncSlotId, data_version)` pairs and split status/presence versions from
    /// [`RoomHandle`], updating ONLY the affected `Signal<u32>`s on the Dioxus UI thread with
    /// **0 bridge heap allocations** in steady state.
    pub fn flush_dirty_slots(&self) -> usize {
        let mut to_update = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return 0;
            }
            let BridgeSlots {
                signals,
                dirty_buf,
                to_update_buf,
                ..
            } = &mut *slots;
            to_update_buf.clear();
            let snap = self.room.drain_dirty_ui(dirty_buf);

            if *self.status_signal.peek() != snap.status_version {
                to_update_buf.push((self.status_signal, snap.status_version));
            }
            if *self.presence_meta_signal.peek() != snap.presence_meta_version {
                to_update_buf.push((self.presence_meta_signal, snap.presence_meta_version));
            }
            if *self.presence_cursor_signal.peek() != snap.presence_cursor_version {
                to_update_buf.push((self.presence_cursor_signal, snap.presence_cursor_version));
            }
            if *self.presence_local_cursor_signal.peek() != snap.presence_local_cursor_version {
                to_update_buf.push((
                    self.presence_local_cursor_signal,
                    snap.presence_local_cursor_version,
                ));
            }
            for &(slot, ver) in dirty_buf.iter() {
                if let Some((sig, _)) = signals.get(slot.index()).and_then(Option::as_ref)
                    && *sig.peek() != ver
                {
                    to_update_buf.push((*sig, ver));
                }
            }
            core::mem::take(to_update_buf)
        };

        let updated = to_update.len();
        for &(mut sig, ver) in &to_update {
            if let Ok(mut w) = sig.try_write() {
                *w = ver;
            }
        }
        to_update.clear();
        let mut slots = self.slots.borrow_mut();
        if slots.to_update_buf.capacity() < to_update.capacity() {
            slots.to_update_buf = to_update;
        }
        updated
    }

    /// Returns the number of live per-slot signals currently held by mounted UI hooks.
    pub fn live_signal_count(&self) -> usize {
        self.slots
            .borrow()
            .signals
            .iter()
            .filter(|entry| entry.is_some())
            .count()
    }

    /// Returns the number of idle recycled signals waiting in the bounded pool.
    pub fn pooled_signal_count(&self) -> usize {
        self.slots.borrow().free_signals.len()
    }
}

pub(crate) fn consume_bridge() -> DioxusSyncBridge {
    try_consume_context::<DioxusSyncBridge>()
        .expect("nativeview-sync-dioxus hooks must be called inside a <RoomProvider>")
}

/// Returns the ambient [`RoomHandle`] from the nearest [`RoomProvider`].
pub fn use_room() -> RoomHandle {
    try_consume_context::<DioxusSyncBridge>()
        .expect("nativeview-sync-dioxus hooks must be called inside a <RoomProvider>")
        .room()
        .clone()
}

/// Subscribes the calling component to the ambient room's [`RoomStatus`] via a dedicated
/// `status_signal: Signal<u32>` (never re-renders on document or presence updates).
pub fn use_room_status() -> RoomStatus {
    let bridge = consume_bridge();
    let _ = *bridge.status_signal().read();
    bridge.room().status()
}

#[component]
fn RoomSubtree(room: RoomHandle, children: Element) -> Element {
    let room_for_drop = room.clone();
    let (wake_token, bridge_for_drop, notifier_for_drop) = use_hook(move || {
        let scope = current_scope_id();
        let bridge = DioxusSyncBridge::new_in_scope(room.clone(), scope);
        let notifier = WakeNotifier::default();
        let wake_notifier = notifier.clone();
        let drop_notifier = notifier.clone();
        let token = room.set_ui_wake_callback(Shared::new(move || {
            wake_notifier.notify();
        }));
        notifier.notify();
        let bridge_for_task = bridge.clone();
        spawn(async move {
            while bridge_for_task.is_alive() {
                poll_fn(|cx| notifier.poll_wait(cx)).await;
                if !bridge_for_task.is_alive() {
                    break;
                }
                let _ = bridge_for_task.flush_dirty_slots();
            }
        });
        provide_context(bridge.clone());
        (token, bridge, drop_notifier)
    });

    use_drop(move || {
        bridge_for_drop.mark_unmounted();
        notifier_for_drop.notify();
        room_for_drop.clear_ui_wake_callback(wake_token);
    });

    rsx! { {children} }
}

/// Provides a [`RoomHandle`] and its zero-polling dense slot-signal bridge to descendant
/// components. Swapping `room` cleanly remounts the subtree with a fresh bridge and detaches the
/// previous room's wake callback.
#[component]
pub fn RoomProvider(room: RoomHandle, children: Element) -> Element {
    let mut active = use_hook(|| CopyValue::new((room.clone(), 0u64)));
    let room_gen = {
        let cur = active.read();
        if cur.0 == room {
            cur.1
        } else {
            let next_gen = cur.1.wrapping_add(1);
            drop(cur);
            *active.write() = (room.clone(), next_gen);
            next_gen
        }
    };

    rsx! {
        for g in [room_gen] {
            RoomSubtree {
                key: "{g}",
                room: room.clone(),
                {children.clone()}
            }
        }
    }
}
