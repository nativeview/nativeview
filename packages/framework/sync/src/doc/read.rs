//! Zero-allocation scalar, list, counter, and OR-Set read accessors on [`SyncDoc`].

use nativeview_codec::{canonical_f32_bits, canonical_f64_bits};
use nativeview_crdt::{CrdtValue, OpId, OrSet, RgaList};

use super::{SLOT_FLAG_HAS_VALUE, SyncDoc, SyncSlotData};
use crate::error::SyncError;
use crate::handles::{MaybeSend, MaybeSync, Shared, StateKey, SyncSlotId};
use crate::value::SyncValue;

impl SyncDoc {
    /// Monotonic local data version of `key`'s slot (`0` when the slot does not exist).
    #[inline]
    pub fn slot_data_version(&self, key: StateKey) -> u32 {
        self.slot_for_key(key)
            .map_or(0, |slot| self.meta[slot.index()].data_version)
    }

    /// Increments `subscriber_count` for `slot` (used by reactive bridges).
    #[inline]
    pub fn retain_slot(&mut self, slot: SyncSlotId) -> bool {
        if let Some(m) = self.meta.get_mut(slot.index()) {
            m.subscriber_count = m.subscriber_count.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Decrements `subscriber_count` for `slot`.
    #[inline]
    pub fn release_slot(&mut self, slot: SyncSlotId) -> bool {
        if let Some(m) = self.meta.get_mut(slot.index()) {
            m.subscriber_count = m.subscriber_count.saturating_sub(1);
            true
        } else {
            false
        }
    }

    /// Zero-allocation read of an LWW slot's raw [`CrdtValue`] by [`StateKey`].
    #[inline]
    pub fn read_lww_scalar(&self, key: StateKey) -> Option<&CrdtValue> {
        let slot = self.slot_for_key(key)?;
        self.read_lww_scalar_slot(slot)
    }

    /// Zero-allocation read of an LWW slot's raw [`CrdtValue`] by dense [`SyncSlotId`].
    #[inline]
    pub fn read_lww_scalar_slot(&self, slot: SyncSlotId) -> Option<&CrdtValue> {
        let meta = self.meta.get(slot.index())?;
        if (meta.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::Lww { register, .. } => Some(register.value()),
            _ => None,
        }
    }

    /// Reads a `bool` LWW register value without allocating.
    #[inline]
    pub fn read_lww_bool(&self, key: StateKey) -> Option<bool> {
        match self.read_lww_scalar(key)? {
            CrdtValue::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads a `u32` LWW register value without allocating.
    #[inline]
    pub fn read_lww_u32(&self, key: StateKey) -> Option<u32> {
        match self.read_lww_scalar(key)? {
            CrdtValue::U32(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads a `u64` LWW register value without allocating.
    #[inline]
    pub fn read_lww_u64(&self, key: StateKey) -> Option<u64> {
        match self.read_lww_scalar(key)? {
            CrdtValue::U64(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads an `i64` LWW register value without allocating.
    #[inline]
    pub fn read_lww_i64(&self, key: StateKey) -> Option<i64> {
        match self.read_lww_scalar(key)? {
            CrdtValue::I64(v) => Some(*v),
            _ => None,
        }
    }

    /// Reads a canonical `f32` LWW register value without allocating.
    #[inline]
    pub fn read_lww_f32(&self, key: StateKey) -> Option<f32> {
        self.read_lww_u32(key)
            .map(|bits| f32::from_bits(canonical_f32_bits(f32::from_bits(bits))))
    }

    /// Reads a canonical `f64` LWW register value without allocating.
    #[inline]
    pub fn read_lww_f64(&self, key: StateKey) -> Option<f64> {
        self.read_lww_u64(key)
            .map(|bits| f64::from_bits(canonical_f64_bits(f64::from_bits(bits))))
    }

    /// Reads a UTF-8 string slice from an LWW register without allocating.
    #[inline]
    pub fn read_lww_str(&self, key: StateKey) -> Option<&str> {
        match self.read_lww_scalar(key)? {
            CrdtValue::Utf8(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Reads and caches a typed `Shared<T>` value for an LWW slot (zero decode / zero clone on
    /// repeated reads until the next mutation invalidates `cached`).
    pub fn read_lww_typed<T>(&mut self, key: StateKey) -> Result<Option<Shared<T>>, SyncError>
    where
        T: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        let Some(slot) = self.slot_for_key(key) else {
            return Ok(None);
        };
        self.read_lww_typed_slot(slot)
    }

    /// Zero-allocation read of an RGA list's eagerly linearized visible [`OpId`] slice.
    #[inline]
    pub fn read_rga_visible_ids(&self, key: StateKey) -> Option<&[OpId]> {
        self.read_rga(key).map(RgaList::visible_ids)
    }

    /// Returns a shared reference to the underlying [`RgaList`] for `key`, if present.
    #[inline]
    pub fn read_rga(&self, key: StateKey) -> Option<&RgaList<CrdtValue>> {
        self.read_rga_slot(self.slot_for_key(key)?)
    }

    /// Reads the signed value of a [`PnCounter`](nativeview_crdt::PnCounter) slot by [`StateKey`].
    #[inline]
    pub fn read_pn_counter(&self, key: StateKey) -> Option<i64> {
        self.read_pn_counter_slot(self.slot_for_key(key)?)
    }

    /// Reads the unsigned value of a [`GCounter`](nativeview_crdt::GCounter) slot by [`StateKey`].
    #[inline]
    pub fn read_g_counter(&self, key: StateKey) -> Option<u64> {
        let slot = self.slot_for_key(key)?;
        if (self.meta.get(slot.index())?.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::GCounter { counter, .. } => Some(counter.value()),
            _ => None,
        }
    }

    /// Returns a shared reference to the `OrSet<u64>` stored under `namespace`.
    #[inline]
    pub fn read_orset_u64(&self, namespace: u16) -> Option<&OrSet<u64>> {
        let slot = self.slot_for_key(StateKey::orset(namespace))?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::OrSet { u64_set, .. } => Some(u64_set),
            _ => None,
        }
    }

    /// Returns a shared reference to the `OrSet<String>` stored under `namespace`.
    #[inline]
    pub fn read_orset_string(&self, namespace: u16) -> Option<&OrSet<String>> {
        let slot = self.slot_for_key(StateKey::orset(namespace))?;
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::OrSet { str_set, .. } => Some(str_set),
            _ => None,
        }
    }
}
