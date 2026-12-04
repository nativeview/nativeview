//! Ergonomic `Copy` Dioxus 0.7 hooks for synced CRDT state ([`use_synced_state`],
//! [`use_synced_list`], [`use_synced_counter`]) with dense recycled slot signals and zero-leak
//! key-switch / unmount lifecycle management.

use core::marker::PhantomData;

use dioxus_core::{use_drop, use_hook};
use dioxus_signals::{CopyValue, ReadableExt, Signal, WritableExt};
use nativeview_sync::{
    MaybeSend, MaybeSync, OpId, Shared, StateKey, SyncCounterKey, SyncError, SyncKey, SyncListKey,
    SyncRejectReason, SyncSlotId, SyncSlotKind, SyncValue,
};

use crate::bridge::{consume_bridge, DioxusSyncBridge};
use crate::runtime::SyncListItem;

fn acquire_and_retain(
    bridge: &DioxusSyncBridge,
    key: StateKey,
    kind: SyncSlotKind,
) -> (SyncSlotId, Signal<u32>) {
    let (slot, initial_ver) = bridge
        .room()
        .ensure_slot(key, kind)
        .expect("sync slot registration must match slot kind and stay within max_slots");
    bridge.room().retain_slot(slot);
    let sig = bridge.acquire_slot_signal(slot, initial_ver);
    (slot, sig)
}

fn release_slot(bridge: &DioxusSyncBridge, slot: SyncSlotId) {
    bridge.room().release_slot(slot);
    bridge.release_slot_signal(slot);
}

// ============================================================================
// use_synced_state
// ============================================================================

struct SyncedStateInner<T> {
    bridge: DioxusSyncBridge,
    key: SyncKey<T>,
    slot: SyncSlotId,
    slot_signal: Signal<u32>,
    default_value: Shared<T>,
}

/// `Copy` reactive handle returned by [`use_synced_state`].
pub struct UseSyncedState<T> {
    state: CopyValue<SyncedStateInner<T>>,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for UseSyncedState<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for UseSyncedState<T> {}

impl<T> UseSyncedState<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    fn read_unsubscribed(&self) -> Shared<T> {
        let (bridge, slot, default_val) = {
            let st = self.state.read();
            (st.bridge.clone(), st.slot, Shared::clone(&st.default_value))
        };
        bridge
            .room()
            .read_lww_typed_slot::<T>(slot)
            .ok()
            .flatten()
            .unwrap_or(default_val)
    }

    /// Reads the current value as a cached [`Shared<T>`] (**0 allocs** on warm hit) and subscribes
    /// the calling component to this slot's dense `Signal<u32>`.
    pub fn get(&self) -> Shared<T> {
        let (bridge, slot, sig, default_val) = {
            let st = self.state.read();
            (
                st.bridge.clone(),
                st.slot,
                st.slot_signal,
                Shared::clone(&st.default_value),
            )
        };
        let _ = *sig.read();
        bridge
            .room()
            .read_lww_typed_slot::<T>(slot)
            .ok()
            .flatten()
            .unwrap_or(default_val)
    }

    /// Borrows the current value inside `f` without cloning `T`, subscribing the calling component.
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let val = self.get();
        f(&val)
    }

    /// Optimistically writes `value` to the synced LWW register (0 ms local latency).
    pub fn set(&self, value: T) {
        let _ = self.try_set(value);
    }

    /// Fallible version of [`Self::set`] returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_set(&self, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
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

    /// Returns `true` while an optimistic local write on this key awaits server `SyncAck`.
    pub fn is_pending_ack(&self) -> bool {
        let (bridge, key, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().is_key_pending_ack(key.state_key())
    }

    /// Returns the most recent server [`SyncRejectReason`] for this key, if any.
    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        let (bridge, key, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().last_rejected_for_key(key.state_key())
    }
}

/// Binds a component to a typed synced LWW register [`SyncKey<T>`] with a local fallback `default`.
///
/// Mounting NEVER broadcasts `default()` to peers; `default()` is returned locally only while the
/// slot has no committed CRDT value. Switching `key` or unmounting recycles the underlying slot
/// signal immediately with zero leaks.
pub fn use_synced_state<T>(key: SyncKey<T>, default: impl FnOnce() -> T) -> UseSyncedState<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let mut default_opt = Some(default);

    let mut state: CopyValue<SyncedStateInner<T>> = use_hook(|| {
        let (slot, slot_signal) = acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::Lww);
        let fallback = default_opt
            .take()
            .expect("use_hook runs once on mount with default closure present")();
        CopyValue::new(SyncedStateInner {
            bridge: bridge.clone(),
            key,
            slot,
            slot_signal,
            default_value: Shared::new(fallback),
        })
    });

    use_drop(move || {
        let (bridge, slot) = {
            let st = state.read();
            (st.bridge.clone(), st.slot)
        };
        release_slot(&bridge, slot);
    });

    if state.read().key != key {
        let old_slot = state.read().slot;
        let (new_slot, new_sig) = acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::Lww);
        release_slot(&bridge, old_slot);
        let mut st = state.write();
        st.key = key;
        st.slot = new_slot;
        st.slot_signal = new_sig;
        if let Some(f) = default_opt.take() {
            st.default_value = Shared::new(f());
        }
    }

    UseSyncedState {
        state,
        _marker: PhantomData,
    }
}

// ============================================================================
// use_synced_list
// ============================================================================

struct SyncedListInner<T> {
    bridge: DioxusSyncBridge,
    key: SyncListKey<T>,
    slot: SyncSlotId,
    slot_signal: Signal<u32>,
}

/// `Copy` reactive handle returned by [`use_synced_list`].
pub struct UseSyncedList<T> {
    state: CopyValue<SyncedListInner<T>>,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for UseSyncedList<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for UseSyncedList<T> {}

impl<T> UseSyncedList<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    /// Returns all visible list items as a cached `Shared<[SyncListItem<T>]>` and subscribes the
    /// calling component to this list slot's `Signal<u32>`.
    pub fn items(&self) -> Shared<[SyncListItem<T>]> {
        let (bridge, slot, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.slot, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().read_rga_items_slot::<T>(slot)
    }

    /// Returns the number of visible items (zero decode, zero allocs) and subscribes the caller.
    pub fn len(&self) -> usize {
        let (bridge, slot, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.slot, st.slot_signal)
        };
        let _ = *sig.read();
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
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
        bridge.room().rga_push(key, &value)
    }

    /// Inserts `value` at visible position `index` (clamped), returning its stable [`OpId`].
    pub fn insert_at(&self, index: usize, value: T) -> OpId {
        self.try_insert_at(index, value).unwrap_or(OpId::ZERO)
    }

    pub fn try_insert_at(&self, index: usize, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
        bridge.room().rga_insert_at(key, index, &value)
    }

    /// Inserts `value` immediately after `after` (`None` = head), returning its stable [`OpId`].
    pub fn insert_after(&self, after: Option<OpId>, value: T) -> OpId {
        self.try_insert_after(after, value).unwrap_or(OpId::ZERO)
    }

    pub fn try_insert_after(&self, after: Option<OpId>, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
        bridge.room().rga_insert_after(key, after, &value)
    }

    /// Tombstones item `id` in the synced RGA list.
    pub fn remove(&self, id: OpId) {
        let _ = self.try_remove(id);
    }

    pub fn try_remove(&self, id: OpId) -> Result<OpId, SyncError> {
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
        bridge.room().rga_remove(key, id)
    }

    pub fn is_pending_ack(&self) -> bool {
        let (bridge, key, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().is_key_pending_ack(key.state_key())
    }

    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        let (bridge, key, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().last_rejected_for_key(key.state_key())
    }
}

/// Binds a component to a typed synced RGA ordered list [`SyncListKey<T>`].
pub fn use_synced_list<T>(key: SyncListKey<T>) -> UseSyncedList<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let mut state: CopyValue<SyncedListInner<T>> = use_hook(|| {
        let (slot, slot_signal) =
            acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::RgaList);
        CopyValue::new(SyncedListInner {
            bridge: bridge.clone(),
            key,
            slot,
            slot_signal,
        })
    });

    use_drop(move || {
        let (bridge, slot) = {
            let st = state.read();
            (st.bridge.clone(), st.slot)
        };
        release_slot(&bridge, slot);
    });

    if state.read().key != key {
        let old_slot = state.read().slot;
        let (new_slot, new_sig) =
            acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::RgaList);
        release_slot(&bridge, old_slot);
        let mut st = state.write();
        st.key = key;
        st.slot = new_slot;
        st.slot_signal = new_sig;
    }

    UseSyncedList {
        state,
        _marker: PhantomData,
    }
}

// ============================================================================
// use_synced_counter
// ============================================================================

struct SyncedCounterInner {
    bridge: DioxusSyncBridge,
    key: SyncCounterKey,
    slot: SyncSlotId,
    slot_signal: Signal<u32>,
}

/// `Copy` reactive handle returned by [`use_synced_counter`].
#[derive(Clone, Copy)]
pub struct UseSyncedCounter {
    state: CopyValue<SyncedCounterInner>,
}

impl UseSyncedCounter {
    /// Reads the current signed `PnCounter` value (0 allocs) and subscribes the caller.
    pub fn value(&self) -> i64 {
        let (bridge, slot, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.slot, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().read_pn_counter_slot(slot)
    }

    /// Increments the synced `PnCounter` by `delta`.
    pub fn increment(&self, delta: u64) {
        let _ = self.try_increment(delta);
    }

    pub fn try_increment(&self, delta: u64) -> Result<OpId, SyncError> {
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
        bridge.room().pn_increment(key.state_key(), delta)
    }

    /// Decrements the synced `PnCounter` by `delta`.
    pub fn decrement(&self, delta: u64) {
        let _ = self.try_decrement(delta);
    }

    pub fn try_decrement(&self, delta: u64) -> Result<OpId, SyncError> {
        let (bridge, key) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key)
        };
        bridge.room().pn_decrement(key.state_key(), delta)
    }

    pub fn is_pending_ack(&self) -> bool {
        let (bridge, key, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().is_key_pending_ack(key.state_key())
    }

    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        let (bridge, key, sig) = {
            let st = self.state.read();
            (st.bridge.clone(), st.key, st.slot_signal)
        };
        let _ = *sig.read();
        bridge.room().last_rejected_for_key(key.state_key())
    }
}

/// Binds a component to a synced `PnCounter` [`SyncCounterKey`].
pub fn use_synced_counter(key: SyncCounterKey) -> UseSyncedCounter {
    let bridge = consume_bridge();
    let mut state: CopyValue<SyncedCounterInner> = use_hook(|| {
        let (slot, slot_signal) =
            acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::PnCounter);
        CopyValue::new(SyncedCounterInner {
            bridge: bridge.clone(),
            key,
            slot,
            slot_signal,
        })
    });

    use_drop(move || {
        let (bridge, slot) = {
            let st = state.read();
            (st.bridge.clone(), st.slot)
        };
        release_slot(&bridge, slot);
    });

    if state.read().key != key {
        let old_slot = state.read().slot;
        let (new_slot, new_sig) =
            acquire_and_retain(&bridge, key.state_key(), SyncSlotKind::PnCounter);
        release_slot(&bridge, old_slot);
        let mut st = state.write();
        st.key = key;
        st.slot = new_slot;
        st.slot_signal = new_sig;
    }

    UseSyncedCounter { state }
}
