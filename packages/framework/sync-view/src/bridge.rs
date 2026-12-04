//! Zero-Dioxus [`SyncBridge`], detached [`Trigger`] slot recycling (zero tombstone pool),
//! pre-poll `SurfaceWaker` drain hook wiring, and [`RoomProvider`] / [`ReactiveRoomProvider`].

use core::cell::RefCell;
use core::marker::PhantomData;
use std::rc::Rc;

use nativeview_reactive::{
    batch, create_child_scope, current_scope_id, current_surface_waker, in_scope,
    on_cleanup_in_scope, provide_context_in_scope, register_drain_hook, try_use_context, ScopeId,
    StoredValue, Trigger,
};
use nativeview_sync::{RoomStatus, Shared, SyncSlotId};
use nativeview_view::{ChildTarget, IntoProp, KeyedRemount, MountCx, Prop, View};

use crate::runtime::RoomHandle;

struct SlotTriggerEntry {
    trigger: Trigger,
    last_ver: u32,
    refcount: u32,
}

struct BridgeSlots {
    alive: bool,
    last_status_ver: u32,
    last_presence_meta_ver: u32,
    last_presence_cursor_ver: u32,
    last_presence_local_cursor_ver: u32,
    triggers: Vec<Option<SlotTriggerEntry>>,
    dirty_buf: Vec<(SyncSlotId, u32)>,
    to_notify_buf: Vec<Trigger>,
}

/// Reactive UI-thread bridge connecting a [`RoomHandle`] to detached per-slot [`Trigger`]s and
/// split `status_trigger` / `presence_meta_trigger` / `presence_cursor_trigger` handles owned by
/// [`RoomProvider`]'s scope.
///
/// Unlike Dioxus's `free_signals` tombstone pool workaround, per-slot [`Trigger`]s recycle
/// directly back into `ReactiveRuntime`'s `free_triggers` queue via [`Trigger::dispose`] the
/// moment their UI subscriber refcount reaches zero.
#[derive(Clone)]
pub struct SyncBridge {
    room: RoomHandle,
    provider_scope: ScopeId,
    status_trigger: Trigger,
    presence_meta_trigger: Trigger,
    presence_cursor_trigger: Trigger,
    presence_local_cursor_trigger: Trigger,
    slots: Rc<RefCell<BridgeSlots>>,
}

impl PartialEq for SyncBridge {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.slots, &other.slots)
    }
}

impl SyncBridge {
    /// Creates a new reactive bridge owning its room-level triggers inside `provider_scope`.
    pub fn new_in_scope(room: RoomHandle, provider_scope: ScopeId) -> Self {
        let vers = room.current_ui_versions();
        Self {
            room,
            provider_scope,
            status_trigger: Trigger::new_in_scope(provider_scope),
            presence_meta_trigger: Trigger::new_in_scope(provider_scope),
            presence_cursor_trigger: Trigger::new_in_scope(provider_scope),
            presence_local_cursor_trigger: Trigger::new_in_scope(provider_scope),
            slots: Rc::new(RefCell::new(BridgeSlots {
                alive: true,
                last_status_ver: vers.status_version,
                last_presence_meta_ver: vers.presence_meta_version,
                last_presence_cursor_ver: vers.presence_cursor_version,
                last_presence_local_cursor_ver: vers.presence_local_cursor_version,
                triggers: Vec::with_capacity(32),
                dirty_buf: Vec::with_capacity(32),
                to_notify_buf: Vec::with_capacity(32),
            })),
        }
    }

    #[inline]
    pub fn is_alive(&self) -> bool {
        self.slots.borrow().alive
    }

    #[inline]
    pub fn provider_scope(&self) -> ScopeId {
        self.provider_scope
    }

    pub(crate) fn mark_unmounted(&self) {
        let to_dispose: Vec<Trigger> = {
            let mut slots = self.slots.borrow_mut();
            slots.alive = false;
            slots
                .triggers
                .drain(..)
                .flatten()
                .map(|entry| entry.trigger)
                .collect()
        };
        for trig in to_dispose {
            trig.dispose();
        }
        self.status_trigger.dispose();
    }

    #[inline]
    pub fn room(&self) -> &RoomHandle {
        &self.room
    }

    #[inline]
    pub fn status_trigger(&self) -> Trigger {
        self.status_trigger
    }

    #[inline]
    pub fn presence_meta_trigger(&self) -> Trigger {
        self.presence_meta_trigger
    }

    #[inline]
    pub fn presence_cursor_trigger(&self) -> Trigger {
        self.presence_cursor_trigger
    }

    #[inline]
    pub fn presence_local_cursor_trigger(&self) -> Trigger {
        self.presence_local_cursor_trigger
    }

    /// Acquires (or increments refcount on) the detached [`Trigger`] for `slot`.
    ///
    /// Returns an already-disposed sentinel [`Trigger`] without allocating if the owning
    /// [`RoomProvider`] has already unmounted.
    pub fn acquire_slot_trigger(&self, slot: SyncSlotId, initial_ver: u32) -> Trigger {
        let mut slots = self.slots.borrow_mut();
        if !slots.alive {
            return self.status_trigger;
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

    /// Decrements the UI subscriber refcount for `slot` and disposes the detached [`Trigger`]
    /// immediately on `0` so `ReactiveRuntime` recycles the slot with zero leaks.
    pub fn release_slot_trigger(&self, slot: SyncSlotId) {
        let dropped = {
            let mut slots = self.slots.borrow_mut();
            let idx = slot.index();
            if let Some(entry) = slots.triggers.get_mut(idx).and_then(Option::as_mut) {
                entry.refcount = entry.refcount.saturating_sub(1);
                if entry.refcount == 0 {
                    slots.triggers[idx].take().map(|e| e.trigger)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(trigger) = dropped {
            trigger.dispose();
        }
    }

    /// Drains dirty `(SyncSlotId, data_version)` pairs and split status/presence versions from
    /// [`RoomHandle`], notifying ONLY affected [`Trigger`]s with **0 heap allocations** in steady
    /// state.
    pub fn flush_dirty_slots(&self) -> usize {
        let mut to_notify = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return 0;
            }
            let BridgeSlots {
                last_status_ver,
                last_presence_meta_ver,
                last_presence_cursor_ver,
                last_presence_local_cursor_ver,
                triggers,
                dirty_buf,
                to_notify_buf,
                ..
            } = &mut *slots;
            to_notify_buf.clear();
            let snap = self.room.drain_dirty_ui(dirty_buf);

            if *last_status_ver != snap.status_version {
                *last_status_ver = snap.status_version;
                to_notify_buf.push(self.status_trigger);
            }
            if *last_presence_meta_ver != snap.presence_meta_version {
                *last_presence_meta_ver = snap.presence_meta_version;
                to_notify_buf.push(self.presence_meta_trigger);
            }
            if *last_presence_cursor_ver != snap.presence_cursor_version {
                *last_presence_cursor_ver = snap.presence_cursor_version;
                to_notify_buf.push(self.presence_cursor_trigger);
            }
            if *last_presence_local_cursor_ver != snap.presence_local_cursor_version {
                *last_presence_local_cursor_ver = snap.presence_local_cursor_version;
                to_notify_buf.push(self.presence_local_cursor_trigger);
            }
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

    /// Returns the number of live per-slot triggers currently held by mounted UI hooks.
    pub fn live_trigger_count(&self) -> usize {
        self.slots
            .borrow()
            .triggers
            .iter()
            .filter(|entry| entry.is_some())
            .count()
    }
}

pub(crate) fn consume_bridge() -> SyncBridge {
    try_use_context::<SyncBridge>()
        .expect("nativeview-sync-view hooks must be called inside a RoomProvider")
}

/// Returns the ambient [`RoomHandle`] from the nearest [`RoomProvider`].
#[inline]
pub fn use_room() -> RoomHandle {
    consume_bridge().room().clone()
}

/// Ergonomic alias for [`use_room`].
#[inline]
pub fn use_sync_room() -> RoomHandle {
    use_room()
}

/// `Copy` reactive handle returned by [`use_room_status`].
#[derive(Clone, Copy)]
pub struct UseRoomStatus {
    bridge: StoredValue<SyncBridge>,
}

impl UseRoomStatus {
    /// Returns the room's current [`RoomStatus`] and tracks `status_trigger` (never re-runs on
    /// document or presence updates).
    #[inline]
    pub fn get(&self) -> RoomStatus {
        let (room, trig) = self
            .bridge
            .with(|b| (b.room().clone(), b.status_trigger()));
        trig.track();
        room.status()
    }

    /// Returns the room's current [`RoomStatus`] without subscribing.
    #[inline]
    pub fn peek(&self) -> RoomStatus {
        self.bridge.with(|b| b.room().status())
    }

    /// Convenience helper checking `self.get() == RoomStatus::Connected`.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.get() == RoomStatus::Connected
    }
}

/// Returns a `Copy` reactive [`UseRoomStatus`] handle bound to the nearest [`RoomProvider`].
///
/// Calling `use_room_status()` during component mount does **not** track any trigger; subscriptions
/// happen lazily where `.get()` or `.is_connected()` is read inside reactive effects or props.
#[inline]
pub fn use_room_status() -> UseRoomStatus {
    let bridge = StoredValue::new(consume_bridge());
    UseRoomStatus { bridge }
}

/// Provides a [`RoomHandle`] and its zero-alloc pre-poll [`SyncBridge`] to descendant views.
///
/// `children` is a lazy `FnOnce() -> V` closure invoked inside the provider's child scope after
/// [`SyncBridge`] context is installed, so hooks called inside `children` always see the room.
pub struct RoomProvider<F, V> {
    room: RoomHandle,
    children: F,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> RoomProvider<F, V> {
    /// Creates a [`RoomProvider`] wrapping lazy `children` with `room`.
    #[inline]
    pub fn new(room: RoomHandle, children: F) -> Self {
        Self {
            room,
            children,
            _marker: PhantomData,
        }
    }
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> View for RoomProvider<F, V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = current_scope_id();
        let Some(provider_scope) = create_child_scope(parent_scope) else {
            return;
        };
        let room = self.room;
        let children = self.children;

        in_scope(provider_scope, || {
            let bridge = SyncBridge::new_in_scope(room.clone(), provider_scope);
            let surface_waker = current_surface_waker();
            let wake_token = room.set_ui_wake_callback(Shared::new(move || {
                surface_waker.wake();
            }));

            let bridge_for_hook = bridge.clone();
            let _ = register_drain_hook(provider_scope, move || {
                let _ = bridge_for_hook.flush_dirty_slots();
            });

            let bridge_for_drop = bridge.clone();
            let room_for_drop = room.clone();
            on_cleanup_in_scope(provider_scope, move || {
                bridge_for_drop.mark_unmounted();
                room_for_drop.clear_ui_wake_callback(wake_token);
            });

            provide_context_in_scope(provider_scope, bridge);
            (children)().mount(cx, target);
        });
    }
}

/// Reactive room provider that cleanly tears down the previous [`RoomProvider`] scope (detaching
/// its wake callback and disposing its triggers) and mounts a fresh subtree whenever `room` changes.
pub struct ReactiveRoomProvider<V, F> {
    room: Prop<RoomHandle>,
    render: F,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: Fn() -> V + 'static> ReactiveRoomProvider<V, F> {
    #[inline]
    pub fn new<M>(room: impl IntoProp<RoomHandle, M>, render: F) -> Self {
        Self {
            room: room.into_prop(),
            render,
            _marker: PhantomData,
        }
    }
}

impl<V: View + 'static, F: Fn() -> V + 'static> View for ReactiveRoomProvider<V, F> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let render = Rc::new(self.render);
        KeyedRemount::new(self.room, move |room: &RoomHandle| {
            let r = Rc::clone(&render);
            RoomProvider::new(room.clone(), move || (r)())
        })
        .mount(cx, target);
    }
}
