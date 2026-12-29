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

#[derive(Clone)]
pub(crate) struct SlotBinding {
    pub(crate) bridge: SyncBridge,
    state_key: StateKey,
    pub(crate) slot: SyncSlotId,
    slot_trigger: Trigger,
    pub(crate) rebind_trigger: Trigger,
}

impl SlotBinding {
    pub(crate) fn acquire(bridge: &SyncBridge, state_key: StateKey, kind: SyncSlotKind) -> Self {
        let (slot, initial_ver) = bridge
            .room()
            .ensure_slot(state_key, kind)
            .expect("sync slot registration must match slot kind and stay within max_slots");
        bridge.room().retain_slot(slot);
        let slot_trigger = bridge.acquire_slot_trigger(slot, initial_ver);
        Self {
            bridge: bridge.clone(),
            state_key,
            slot,
            slot_trigger,
            rebind_trigger: Trigger::new(),
        }
    }

    pub(crate) fn release_slot(bridge: &SyncBridge, slot: SyncSlotId) {
        bridge.room().release_slot(slot);
        bridge.release_slot_trigger(slot);
    }

    pub(crate) fn release(&self) {
        Self::release_slot(&self.bridge, self.slot);
    }

    pub(crate) fn rebind(&mut self, new_key: StateKey, kind: SyncSlotKind) -> (SyncBridge, SyncSlotId) {
        let (new_slot, initial_ver) = self
            .bridge
            .room()
            .ensure_slot(new_key, kind)
            .expect("sync slot registration must match slot kind and stay within max_slots");
        self.bridge.room().retain_slot(new_slot);
        let new_trig = self.bridge.acquire_slot_trigger(new_slot, initial_ver);
        let old_slot = self.slot;
        self.state_key = new_key;
        self.slot = new_slot;
        self.slot_trigger = new_trig;
        (self.bridge.clone(), old_slot)
    }

    #[inline]
    pub(crate) fn track(&self) {
        self.rebind_trigger.track();
        self.slot_trigger.track();
    }

    #[inline]
    pub(crate) fn is_pending_ack(&self) -> bool {
        self.track();
        self.bridge.room().is_key_pending_ack(self.state_key)
    }

    #[inline]
    pub(crate) fn last_rejected(&self) -> Option<SyncRejectReason> {
        self.track();
        self.bridge.room().last_rejected_for_key(self.state_key)
    }
}

fn rebind_slot_value<S: 'static>(
    state: StoredValue<S>,
    kind: SyncSlotKind,
    new_key: StateKey,
    same_key: impl FnOnce(&S) -> bool,
    binding_mut: impl FnOnce(&mut S) -> &mut SlotBinding,
    commit: impl FnOnce(&mut S),
) {
    if state.with(same_key) {
        return;
    }
    let (bridge, old_slot, rebind_trig) = state.with_mut(|st| {
        let binding = binding_mut(st);
        let (bridge, old_slot) = binding.rebind(new_key, kind);
        let rebind_trig = binding.rebind_trigger;
        commit(st);
        (bridge, old_slot, rebind_trig)
    });
    SlotBinding::release_slot(&bridge, old_slot);
    rebind_trig.notify();
}

// ============================================================================
// use_synced_state / use_synced_value
// ============================================================================

struct SyncedStateInner<T> {
    binding: SlotBinding,
    key: SyncKey<T>,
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
    /// Reads the current value as a cached [`Shared<T>`] (**0 allocs** on warm hit) and tracks
    /// this slot's detached [`Trigger`].
    pub fn get(&self) -> Shared<T> {
        let (binding, default_val) = self
            .state
            .with(|st| (st.binding.clone(), Shared::clone(&st.default_value)));
        binding.track();
        binding
            .bridge
            .room()
            .read_lww_typed_slot::<T>(binding.slot)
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
        let (binding, default_val) = self
            .state
            .with(|st| (st.binding.clone(), *st.default_value));
        binding.track();
        binding
            .bridge
            .room()
            .read_lww_copy_slot::<T>(binding.slot)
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
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().set_lww(key, &value)
    }

    /// Clones the current value (without subscribing), mutates it via `f`, and commits optimistically.
    pub fn update(&self, f: impl FnOnce(&mut T))
    where
        T: Clone,
    {
        let (binding, key, fallback) = self
            .state
            .with(|st| (st.binding.clone(), st.key, Shared::clone(&st.default_value)));
        let _ = binding
            .bridge
            .room()
            .update_lww_with_fallback(binding.slot, key, &fallback, f);
    }

    /// Rebinds this handle to a new [`SyncKey<T>`], recycling the previous slot's detached
    /// [`Trigger`] immediately and notifying active observers.
    pub fn rebind(&self, key: SyncKey<T>, default: impl FnOnce() -> T) {
        if self.state.with(|st| st.key == key) {
            return;
        }
        // Evaluate `default()` before mutating slots so a panic never leaks `new_trig` or
        // double-releases `old_slot` on scope cleanup.
        let fallback = Shared::new(default());
        rebind_slot_value(
            self.state,
            SyncSlotKind::Lww,
            key.state_key(),
            |_| false,
            |st| &mut st.binding,
            |st| {
                st.key = key;
                st.default_value = fallback;
            },
        );
    }

    /// Returns `true` while an optimistic local write on this key awaits server `SyncAck`.
    pub fn is_pending_ack(&self) -> bool {
        self.state.with(|st| st.binding.clone()).is_pending_ack()
    }

    /// Returns the most recent server [`SyncRejectReason`] for this key, if any.
    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        self.state.with(|st| st.binding.clone()).last_rejected()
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
    let binding = SlotBinding::acquire(&bridge, key.state_key(), SyncSlotKind::Lww);
    let state = StoredValue::new(SyncedStateInner {
        binding,
        key,
        default_value: fallback,
    });

    on_cleanup(move || {
        if let Ok(binding) = state.try_with(|st| st.binding.clone()) {
            binding.release();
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
    binding: SlotBinding,
    key: SyncListKey<T>,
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
        let binding = self.state.with(|st| st.binding.clone());
        binding.track();
        binding.bridge.room().read_rga_items_slot::<T>(binding.slot)
    }

    /// Returns the number of visible items (zero decode, zero allocs) and tracks this slot's trigger.
    pub fn len(&self) -> usize {
        let binding = self.state.with(|st| st.binding.clone());
        binding.track();
        binding.bridge.room().read_rga_len_slot(binding.slot)
    }

    /// Returns `true` when the synced list has zero visible items (tracks this slot's trigger).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Appends `value` to the end of the synced RGA list, returning its stable [`OpId`].
    pub fn push(&self, value: T) -> OpId {
        self.try_push(value).unwrap_or(OpId::ZERO)
    }

    /// Fallible version of [`Self::push`], returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_push(&self, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().rga_push(key, &value)
    }

    /// Inserts `value` at visible position `index` (clamped), returning its stable [`OpId`].
    pub fn insert_at(&self, index: usize, value: T) -> OpId {
        self.try_insert_at(index, value).unwrap_or(OpId::ZERO)
    }

    /// Fallible version of [`Self::insert_at`], returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_insert_at(&self, index: usize, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().rga_insert_at(key, index, &value)
    }

    /// Inserts `value` immediately after `after` (`None` = head), returning its stable [`OpId`].
    pub fn insert_after(&self, after: Option<OpId>, value: T) -> OpId {
        self.try_insert_after(after, value).unwrap_or(OpId::ZERO)
    }

    /// Fallible version of [`Self::insert_after`], returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_insert_after(&self, after: Option<OpId>, value: T) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().rga_insert_after(key, after, &value)
    }

    /// Tombstones item `id` in the synced RGA list.
    pub fn remove(&self, id: OpId) {
        let _ = self.try_remove(id);
    }

    /// Fallible version of [`Self::remove`], returning the tombstone [`OpId`] or [`SyncError`].
    pub fn try_remove(&self, id: OpId) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().rga_remove(key, id)
    }

    /// Rebinds this handle to a new [`SyncListKey<T>`], recycling the previous slot trigger.
    pub fn rebind(&self, key: SyncListKey<T>) {
        rebind_slot_value(
            self.state,
            SyncSlotKind::RgaList,
            key.state_key(),
            |st| st.key == key,
            |st| &mut st.binding,
            |st| st.key = key,
        );
    }

    /// Returns `true` while an optimistic local mutation on this list awaits server `SyncAck`.
    pub fn is_pending_ack(&self) -> bool {
        self.state.with(|st| st.binding.clone()).is_pending_ack()
    }

    /// Returns the most recent server [`SyncRejectReason`] for this list key, if any.
    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        self.state.with(|st| st.binding.clone()).last_rejected()
    }
}

/// Binds the current scope to a typed synced RGA ordered list [`SyncListKey<T>`].
pub fn use_synced_list<T>(key: SyncListKey<T>) -> UseSyncedList<T>
where
    T: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let binding = SlotBinding::acquire(&bridge, key.state_key(), SyncSlotKind::RgaList);
    let state = StoredValue::new(SyncedListInner { binding, key });

    on_cleanup(move || {
        if let Ok(binding) = state.try_with(|st| st.binding.clone()) {
            binding.release();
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
    binding: SlotBinding,
    key: SyncCounterKey,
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
        let binding = self.state.with(|st| st.binding.clone());
        binding.track();
        binding.bridge.room().read_pn_counter_slot(binding.slot)
    }

    /// Increments the synced `PnCounter` by `delta`.
    #[inline]
    pub fn increment(&self, delta: u64) {
        let _ = self.try_increment(delta);
    }

    /// Fallible version of [`Self::increment`], returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_increment(&self, delta: u64) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().pn_increment(key.state_key(), delta)
    }

    /// Decrements the synced `PnCounter` by `delta`.
    #[inline]
    pub fn decrement(&self, delta: u64) {
        let _ = self.try_decrement(delta);
    }

    /// Fallible version of [`Self::decrement`], returning the allocated [`OpId`] or [`SyncError`].
    pub fn try_decrement(&self, delta: u64) -> Result<OpId, SyncError> {
        let (bridge, key) = self.state.with(|st| (st.binding.bridge.clone(), st.key));
        bridge.room().pn_decrement(key.state_key(), delta)
    }

    /// Rebinds this handle to a new [`SyncCounterKey`], recycling the previous slot trigger.
    pub fn rebind(&self, key: SyncCounterKey) {
        rebind_slot_value(
            self.state,
            SyncSlotKind::PnCounter,
            key.state_key(),
            |st| st.key == key,
            |st| &mut st.binding,
            |st| st.key = key,
        );
    }

    /// Returns `true` while an optimistic counter update awaits server `SyncAck`.
    pub fn is_pending_ack(&self) -> bool {
        self.state.with(|st| st.binding.clone()).is_pending_ack()
    }

    /// Returns the most recent server [`SyncRejectReason`] for this counter key, if any.
    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        self.state.with(|st| st.binding.clone()).last_rejected()
    }
}

/// Binds the current scope to a synced `PnCounter` [`SyncCounterKey`].
pub fn use_synced_counter(key: SyncCounterKey) -> UseSyncedCounter {
    let bridge = consume_bridge();
    let binding = SlotBinding::acquire(&bridge, key.state_key(), SyncSlotKind::PnCounter);
    let state = StoredValue::new(SyncedCounterInner { binding, key });

    on_cleanup(move || {
        if let Ok(binding) = state.try_with(|st| st.binding.clone()) {
            binding.release();
        }
    });

    UseSyncedCounter { state }
}
