//! Ergonomic `Copy` `nativeview-reactive` hooks for synced CRDT state ([`use_synced_state`] /
//! [`use_synced_value`], [`use_synced_list`], [`use_synced_counter`]) with detached [`Trigger`]
//! recycling and zero-leak key-rebind / unmount cleanup.

use core::marker::PhantomData;

use nativeview_reactive::{on_cleanup, StoredValue, Trigger};
use nativeview_sync::{
    MaybeSend, MaybeSync, OpId, Shared, StateKey, SyncCounterKey, SyncError, SyncKey, SyncListKey,
    SyncRejectReason, SyncSlotId, SyncSlotKind, SyncValue,
};

use crate::bridge::{consume_bridge, SyncBridge};
use crate::runtime::SyncListItem;

fn acquire_and_retain(
    bridge: &SyncBridge,
    key: StateKey,
    kind: SyncSlotKind,
) -> (SyncSlotId, Trigger) {
    let (slot, initial_ver) = bridge
        .room()
        .ensure_slot(key, kind)
        .expect("sync slot registration must match slot kind and stay within max_slots");
    bridge.room().retain_slot(slot);
    let trig = bridge.acquire_slot_trigger(slot, initial_ver);
    (slot, trig)
}

fn release_slot(bridge: &SyncBridge, slot: SyncSlotId) {
    bridge.room().release_slot(slot);
    bridge.release_slot_trigger(slot);
}

// ============================================================================
// use_synced_state / use_synced_value
// ============================================================================

struct SyncedStateInner<T> {
    bridge: SyncBridge,
    key: SyncKey<T>,
    slot: SyncSlotId,
    slot_trigger: Trigger,
    rebind_trigger: Trigger,
    default_value: Shared<T>,
}

/// `Copy` reactive handle returned by [`use_synced_state`] / [`use_synced_value`].
pub struct UseSyncedState<T: 'static> {
    state: StoredValue<SyncedStateInner<T>>,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for UseSyncedState<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for UseSyncedState<T> {}

impl<T> UseSyncedState<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    fn read_unsubscribed(&self) -> Shared<T> {
        let (bridge, slot, default_val) = self
            .state
            .with(|st| (st.bridge.clone(), st.slot, Shared::clone(&st.default_value)));
        bridge
            .room()
            .read_lww_typed_slot::<T>(slot)
            .ok()
            .flatten()
            .unwrap_or(default_val)
    }

    /// Reads the current value as a cached [`Shared<T>`] (**0 allocs** on warm hit) and tracks
    /// this slot's detached [`Trigger`].
    pub fn get(&self) -> Shared<T> {
        let (bridge, slot, trig, rebind_trig, default_val) = self.state.with(|st| {
            (
                st.bridge.clone(),
                st.slot,
                st.slot_trigger,
                st.rebind_trigger,
                Shared::clone(&st.default_value),
            )
        });
        rebind_trig.track();
        trig.track();
        bridge
            .room()
            .read_lww_typed_slot::<T>(slot)
            .ok()
            .flatten()
            .unwrap_or(default_val)
    }

    /// Reads a `Copy` scalar value directly from `SyncDoc`'s slot table with **0 heap allocations**
    /// even on fresh writes, tracking this slot's detached [`Trigger`].
    #[inline]
    pub fn get_copy(&self) -> T
    where
        T: Copy,
    {
        let (bridge, slot, trig, rebind_trig, default_val) = self.state.with(|st| {
            (
                st.bridge.clone(),
                st.slot,
                st.slot_trigger,
                st.rebind_trigger,
                *st.default_value,
            )
        });
        rebind_trig.track();
        trig.track();
        bridge
            .room()
            .read_lww_copy_slot::<T>(slot)
            .unwrap_or(default_val)
    }

    /// Borrows the current value inside `f` without cloning `T`, subscribing the active observer.
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let val = self.get();
        f(&val)
    }

    /// Optimistically writes `value` to the synced LWW register (0 ms local latency).
    #[inline]
    pub fn set(&self, value: T) {
        let _ = self.try_set(value);
    }

    /// Fallible version of [`Self::set`] returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_set(&self, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().set_lww(key, &value)
    }

    /// Clones the current value (without subscribing), mutates it via `f`, and commits optimistically.
    pub fn update(&self, f: impl FnOnce(&mut T))
    where
        T: Clone,
    {
        let mut next = (*self.read_unsubscribed()).clone();
        f(&mut next);
        self.set(next);
    }

    /// Rebinds this handle to a new [`SyncKey<T>`], recycling the previous slot's detached
    /// [`Trigger`] immediately and notifying active observers.
    pub fn rebind(&self, key: SyncKey<T>, default: impl FnOnce() -> T) {
        let (bridge, old_key, old_slot, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot, st.rebind_trigger));
        if old_key == key {
            return;
        }
        // Evaluate `default()` before mutating slots so a panic never leaks `new_trig` or
        // double-releases `old_slot` on scope cleanup.
        let fallback = Shared::new(default());
        let (new_slot, new_trig) = acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::Lww);
        self.state.with_mut(|st| {
            st.key = key;
            st.slot = new_slot;
            st.slot_trigger = new_trig;
            st.default_value = fallback;
        });
        release_slot(&bridge, old_slot);
        rebind_trig.notify();
    }

    /// Returns `true` while an optimistic local write on this key awaits server `SyncAck`.
    pub fn is_pending_ack(&self) -> bool {
        let (bridge, key, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().is_key_pending_ack(key.state_key())
    }

    /// Returns the most recent server [`SyncRejectReason`] for this key, if any.
    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        let (bridge, key, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().last_rejected_for_key(key.state_key())
    }
}

/// Binds the current scope to a typed synced LWW register [`SyncKey<T>`] with a local fallback
/// `default`.
///
/// Mounting NEVER broadcasts `default()` to peers; `default()` is returned locally only while the
/// slot has no committed CRDT value. Scope disposal or [`UseSyncedState::rebind`] disposes the
/// detached [`Trigger`] immediately with zero leaks.
pub fn use_synced_state<T>(key: SyncKey<T>, default: impl FnOnce() -> T) -> UseSyncedState<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    // Evaluate `default()` before retaining a slot or allocating a detached trigger so a panic
    // inside `default()` never leaks resources.
    let fallback = Shared::new(default());
    let (slot, slot_trigger) = acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::Lww);
    let rebind_trigger = Trigger::new();
    let state = StoredValue::new(SyncedStateInner {
        bridge,
        key,
        slot,
        slot_trigger,
        rebind_trigger,
        default_value: fallback,
    });

    on_cleanup(move || {
        if let Ok((bridge, slot)) = state.try_with(|st| (st.bridge.clone(), st.slot)) {
            release_slot(&bridge, slot);
        }
    });

    UseSyncedState {
        state,
        _marker: PhantomData,
    }
}

/// Ergonomic alias for [`use_synced_state`].
#[inline]
pub fn use_synced_value<T>(key: SyncKey<T>, default: impl FnOnce() -> T) -> UseSyncedState<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    use_synced_state(key, default)
}

// ============================================================================
// use_synced_list
// ============================================================================

struct SyncedListInner<T> {
    bridge: SyncBridge,
    key: SyncListKey<T>,
    slot: SyncSlotId,
    slot_trigger: Trigger,
    rebind_trigger: Trigger,
}

/// `Copy` reactive handle returned by [`use_synced_list`].
pub struct UseSyncedList<T: 'static> {
    state: StoredValue<SyncedListInner<T>>,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for UseSyncedList<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for UseSyncedList<T> {}

impl<T> UseSyncedList<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    /// Returns all visible list items as a cached `Shared<[SyncListItem<T>]>` and tracks this
    /// list slot's detached [`Trigger`].
    pub fn items(&self) -> Shared<[SyncListItem<T>]> {
        let (bridge, slot, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.slot, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().read_rga_items_slot::<T>(slot)
    }

    /// Returns the number of visible items (zero decode, zero allocs) and tracks this slot's trigger.
    pub fn len(&self) -> usize {
        let (bridge, slot, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.slot, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().read_rga_len_slot(slot)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Appends `value` to the end of the synced RGA list, returning its stable [`OpId`].
    pub fn push(&self, value: T) -> OpId {
        self.try_push(value).unwrap_or(OpId::ZERO)
    }

    pub fn try_push(&self, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().rga_push(key, &value)
    }

    /// Inserts `value` at visible position `index` (clamped), returning its stable [`OpId`].
    pub fn insert_at(&self, index: usize, value: T) -> OpId {
        self.try_insert_at(index, value).unwrap_or(OpId::ZERO)
    }

    pub fn try_insert_at(&self, index: usize, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().rga_insert_at(key, index, &value)
    }

    /// Inserts `value` immediately after `after` (`None` = head), returning its stable [`OpId`].
    pub fn insert_after(&self, after: Option<OpId>, value: T) -> OpId {
        self.try_insert_after(after, value).unwrap_or(OpId::ZERO)
    }

    pub fn try_insert_after(&self, after: Option<OpId>, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().rga_insert_after(key, after, &value)
    }

    /// Tombstones item `id` in the synced RGA list.
    pub fn remove(&self, id: OpId) {
        let _ = self.try_remove(id);
    }

    pub fn try_remove(&self, id: OpId) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().rga_remove(key, id)
    }

    /// Rebinds this handle to a new [`SyncListKey<T>`], recycling the previous slot trigger.
    pub fn rebind(&self, key: SyncListKey<T>) {
        let (bridge, old_key, old_slot, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot, st.rebind_trigger));
        if old_key == key {
            return;
        }
        let (new_slot, new_trig) =
            acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::RgaList);
        self.state.with_mut(|st| {
            st.key = key;
            st.slot = new_slot;
            st.slot_trigger = new_trig;
        });
        release_slot(&bridge, old_slot);
        rebind_trig.notify();
    }

    pub fn is_pending_ack(&self) -> bool {
        let (bridge, key, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().is_key_pending_ack(key.state_key())
    }

    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        let (bridge, key, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().last_rejected_for_key(key.state_key())
    }
}

/// Binds the current scope to a typed synced RGA ordered list [`SyncListKey<T>`].
pub fn use_synced_list<T>(key: SyncListKey<T>) -> UseSyncedList<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let (slot, slot_trigger) = acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::RgaList);
    let rebind_trigger = Trigger::new();
    let state = StoredValue::new(SyncedListInner {
        bridge,
        key,
        slot,
        slot_trigger,
        rebind_trigger,
    });

    on_cleanup(move || {
        if let Ok((bridge, slot)) = state.try_with(|st| (st.bridge.clone(), st.slot)) {
            release_slot(&bridge, slot);
        }
    });

    UseSyncedList {
        state,
        _marker: PhantomData,
    }
}

// ============================================================================
// use_synced_counter
// ============================================================================

struct SyncedCounterInner {
    bridge: SyncBridge,
    key: SyncCounterKey,
    slot: SyncSlotId,
    slot_trigger: Trigger,
    rebind_trigger: Trigger,
}

/// `Copy` reactive handle returned by [`use_synced_counter`].
#[derive(Clone, Copy)]
pub struct UseSyncedCounter {
    state: StoredValue<SyncedCounterInner>,
}

impl UseSyncedCounter {
    /// Reads the current signed `PnCounter` value (**0 allocs**) and tracks this slot's trigger.
    #[inline]
    pub fn value(&self) -> i64 {
        let (bridge, slot, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.slot, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().read_pn_counter_slot(slot)
    }

    /// Increments the synced `PnCounter` by `delta`.
    #[inline]
    pub fn increment(&self, delta: u64) {
        let _ = self.try_increment(delta);
    }

    pub fn try_increment(&self, delta: u64) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().pn_increment(key.state_key(), delta)
    }

    /// Decrements the synced `PnCounter` by `delta`.
    #[inline]
    pub fn decrement(&self, delta: u64) {
        let _ = self.try_decrement(delta);
    }

    pub fn try_decrement(&self, delta: u64) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.bridge.clone(), st.key));
        bridge.room().pn_decrement(key.state_key(), delta)
    }

    /// Rebinds this handle to a new [`SyncCounterKey`], recycling the previous slot trigger.
    pub fn rebind(&self, key: SyncCounterKey) {
        let (bridge, old_key, old_slot, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot, st.rebind_trigger));
        if old_key == key {
            return;
        }
        let (new_slot, new_trig) =
            acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::PnCounter);
        self.state.with_mut(|st| {
            st.key = key;
            st.slot = new_slot;
            st.slot_trigger = new_trig;
        });
        release_slot(&bridge, old_slot);
        rebind_trig.notify();
    }

    pub fn is_pending_ack(&self) -> bool {
        let (bridge, key, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().is_key_pending_ack(key.state_key())
    }

    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        let (bridge, key, trig, rebind_trig) = self
            .state
            .with(|st| (st.bridge.clone(), st.key, st.slot_trigger, st.rebind_trigger));
        rebind_trig.track();
        trig.track();
        bridge.room().last_rejected_for_key(key.state_key())
    }
}

/// Binds the current scope to a synced `PnCounter` [`SyncCounterKey`].
pub fn use_synced_counter(key: SyncCounterKey) -> UseSyncedCounter {
    let bridge = consume_bridge();
    let (slot, slot_trigger) =
        acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::PnCounter);
    let rebind_trigger = Trigger::new();
    let state = StoredValue::new(SyncedCounterInner {
        bridge,
        key,
        slot,
        slot_trigger,
        rebind_trigger,
    });

    on_cleanup(move || {
        if let Ok((bridge, slot)) = state.try_with(|st| (st.bridge.clone(), st.slot)) {
            release_slot(&bridge, slot);
        }
    });

    UseSyncedCounter { state }
}
