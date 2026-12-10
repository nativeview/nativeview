//! Customizable opt-in/out typed slot recycling pool ([`RenderStack`]) with 2-pass stable-key
//! preservation and monotonic per-slot recycle epochs.

use crate::estimator::{ItemKey, ItemType};
use crate::layout::PlacedItem;

/// Stable host slot identifier allocated by [`RenderStack`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId(pub u32);

impl SlotId {
    /// Returns the raw `u32` slot identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Capacity bounds for [`RecycleMode::Recycled`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecyclePoolConfig {
    /// Maximum total retired slots held across all item types (default `64`).
    pub max_pool_size: usize,
    /// Maximum retired slots held for any single [`ItemType`] (default `32`).
    pub max_per_type: usize,
}

impl Default for RecyclePoolConfig {
    fn default() -> Self {
        Self {
            max_pool_size: 64,
            max_per_type: 32,
        }
    }
}

/// Opt-in/out slot recycling strategy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecycleMode {
    /// Keyed mode (opt-out): departing slots are destroyed and entering keys receive fresh slots.
    Keyed,
    /// Recycled mode (opt-in): departing slots enter a typed free pool and are reassigned to
    /// entering items of the same [`ItemType`].
    Recycled(RecyclePoolConfig),
}

impl Default for RecycleMode {
    fn default() -> Self {
        Self::Recycled(RecyclePoolConfig::default())
    }
}

/// Slot assignment produced by [`RenderStack::sync`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssignedSlot {
    /// Physical host view slot identifier.
    pub slot_id: SlotId,
    /// Logical item index currently bound to this slot.
    pub index: usize,
    /// Stable [`ItemKey`] currently bound to this slot.
    pub key: ItemKey,
    /// [`ItemType`] of this slot (invariant across reuses).
    pub item_type: ItemType,
    /// Monotonic reuse counter (`0` on first mount, incremented on every recycle).
    pub recycle_epoch: u32,
    /// `true` if this slot was pulled from the free pool during this sync pass.
    pub reused: bool,
}

#[derive(Clone, Copy, Debug)]
struct FreeSlot {
    slot_id: SlotId,
    recycle_epoch: u32,
}

/// Typed view-slot allocator supporting both [`RecycleMode::Keyed`] and
/// [`RecycleMode::Recycled`] with 2-pass stable-`ItemKey` preservation and zero steady-state
/// heap allocations.
#[derive(Clone, Debug)]
pub struct RenderStack {
    mode: RecycleMode,
    next_slot_id: u32,
    active: Vec<AssignedSlot>,
    next_active: Vec<AssignedSlot>,
    matched_incoming: Vec<bool>,
    free_pools: Vec<(ItemType, Vec<FreeSlot>)>,
    total_pooled: usize,
}

impl RenderStack {
    /// Creates a [`RenderStack`] with `mode` and default working capacity (`64` active slots).
    pub fn new(mode: RecycleMode) -> Self {
        Self::with_capacity(mode, 64)
    }

    /// Creates a [`RenderStack`] pre-allocated for `active_capacity` visible items.
    pub fn with_capacity(mode: RecycleMode, active_capacity: usize) -> Self {
        Self {
            mode,
            next_slot_id: 0,
            active: Vec::with_capacity(active_capacity),
            next_active: Vec::with_capacity(active_capacity),
            matched_incoming: Vec::with_capacity(active_capacity),
            free_pools: Vec::new(),
            total_pooled: 0,
        }
    }

    /// Active [`RecycleMode`].
    #[inline(always)]
    pub const fn mode(&self) -> RecycleMode {
        self.mode
    }

    /// Switches [`RecycleMode`], clearing any retired slots that no longer fit the new mode.
    pub fn set_mode(&mut self, mode: RecycleMode) {
        self.mode = mode;
        match mode {
            RecycleMode::Keyed => self.clear_pool(),
            RecycleMode::Recycled(cfg) => {
                for (_, pool) in &mut self.free_pools {
                    if pool.len() > cfg.max_per_type {
                        let excess = pool.len() - cfg.max_per_type;
                        pool.truncate(cfg.max_per_type);
                        self.total_pooled = self.total_pooled.saturating_sub(excess);
                    }
                }
                while self.total_pooled > cfg.max_pool_size {
                    if !self.evict_one_pooled() {
                        break;
                    }
                }
            }
        }
    }

    /// Pre-registers an [`ItemType`] free-pool bucket so steady-state recycling never allocates.
    pub fn register_item_type(&mut self, item_type: ItemType) {
        let cap = match self.mode {
            RecycleMode::Keyed => 0,
            RecycleMode::Recycled(cfg) => cfg.max_per_type,
        };
        if let Err(pos) = self.free_pools.binary_search_by_key(&item_type, |&(t, _)| t) {
            self.free_pools
                .insert(pos, (item_type, Vec::with_capacity(cap)));
        }
    }

    /// Currently active slot assignments from the last [`Self::sync`].
    #[inline(always)]
    pub fn active_slots(&self) -> &[AssignedSlot] {
        &self.active
    }

    /// Total retired slots currently cached in the free pool.
    #[inline(always)]
    pub const fn pooled_count(&self) -> usize {
        self.total_pooled
    }

    /// Retired slots cached for a specific `item_type`.
    pub fn pooled_count_for(&self, item_type: ItemType) -> usize {
        match self.free_pools.binary_search_by_key(&item_type, |&(t, _)| t) {
            Ok(pos) => self.free_pools[pos].1.len(),
            Err(_) => 0,
        }
    }

    /// Appends every currently retired pooled [`SlotId`] into `out` without allocating when `out`
    /// already has sufficient capacity.
    pub fn collect_pooled_ids(&self, out: &mut Vec<SlotId>) {
        for (_, pool) in &self.free_pools {
            for entry in pool {
                out.push(entry.slot_id);
            }
        }
    }

    /// Returns `(item_type, recycle_epoch)` if `slot_id` currently resides in the retired free pool.
    pub fn pooled_slot_meta(&self, slot_id: SlotId) -> Option<(ItemType, u32)> {
        for &(item_type, ref pool) in &self.free_pools {
            if let Some(entry) = pool.iter().find(|e| e.slot_id == slot_id) {
                return Some((item_type, entry.recycle_epoch));
            }
        }
        None
    }

    /// Empties all free pools while keeping active slots intact.
    pub fn clear_pool(&mut self) {
        for (_, pool) in &mut self.free_pools {
            pool.clear();
        }
        self.total_pooled = 0;
    }

    /// Clears active slots and free pools while retaining internal buffer capacities.
    pub fn reset(&mut self) {
        self.active.clear();
        self.next_active.clear();
        self.matched_incoming.clear();
        self.clear_pool();
    }

    /// Synchronizes active slots against `visible` using 2-pass stable-key preservation:
    ///
    /// 1. Pass 1 keeps every still-visible `(ItemKey, ItemType)` bound to its exact [`SlotId`]
    ///    and `recycle_epoch`, and retires departed slots to the typed pool (in `Recycled` mode).
    /// 2. Pass 2 assigns entering items either a recycled slot of matching [`ItemType`] (with
    ///    incremented `recycle_epoch` and `reused = true`) or a freshly allocated [`SlotId`].
    ///
    /// Returns `&[AssignedSlot]` ordered identically to `visible` with zero steady-state heap
    /// allocations once buffers and type pools are warm.
    pub fn sync(&mut self, visible: &[PlacedItem]) -> &[AssignedSlot] {
        let count = visible.len();
        self.matched_incoming.clear();
        self.matched_incoming.resize(count, false);

        self.next_active.clear();
        self.next_active.resize(
            count,
            AssignedSlot {
                slot_id: SlotId(0),
                index: 0,
                key: ItemKey(0),
                item_type: ItemType::DEFAULT,
                recycle_epoch: 0,
                reused: false,
            },
        );

        // Pass 1: Preserve exact SlotIds for items still present with matching (key, item_type),
        // and retire departing slots into the free pool.
        let mut active_len = self.active.len();
        let mut i = 0;
        while i < active_len {
            let slot = self.active[i];
            let mut matched_pos = None;
            for (pos, item) in visible.iter().enumerate() {
                if !self.matched_incoming[pos]
                    && item.key == slot.key
                    && item.item_type == slot.item_type
                {
                    matched_pos = Some(pos);
                    break;
                }
            }
            if let Some(pos) = matched_pos {
                self.matched_incoming[pos] = true;
                self.next_active[pos] = AssignedSlot {
                    slot_id: slot.slot_id,
                    index: visible[pos].index,
                    key: visible[pos].key,
                    item_type: slot.item_type,
                    recycle_epoch: slot.recycle_epoch,
                    reused: false,
                };
            } else {
                self.retire_slot(slot);
            }
            i += 1;
            active_len = self.active.len();
        }

        // Pass 2: Assign newly entering items from matching typed pool or allocate fresh SlotIds.
        for (pos, item) in visible.iter().enumerate() {
            if self.matched_incoming[pos] {
                continue;
            }
            if let Some(recycled) = self.pop_pooled(item.item_type) {
                self.next_active[pos] = AssignedSlot {
                    slot_id: recycled.slot_id,
                    index: item.index,
                    key: item.key,
                    item_type: item.item_type,
                    recycle_epoch: recycled.recycle_epoch.saturating_add(1),
                    reused: true,
                };
            } else {
                let slot_id = SlotId(self.next_slot_id);
                self.next_slot_id = self.next_slot_id.wrapping_add(1);
                self.next_active[pos] = AssignedSlot {
                    slot_id,
                    index: item.index,
                    key: item.key,
                    item_type: item.item_type,
                    recycle_epoch: 0,
                    reused: false,
                };
            }
        }

        core::mem::swap(&mut self.active, &mut self.next_active);
        &self.active
    }

    fn retire_slot(&mut self, slot: AssignedSlot) {
        let RecycleMode::Recycled(cfg) = self.mode else {
            return;
        };
        if cfg.max_pool_size == 0 || cfg.max_per_type == 0 {
            return;
        }
        if self.total_pooled >= cfg.max_pool_size {
            return;
        }
        let pos = match self
            .free_pools
            .binary_search_by_key(&slot.item_type, |&(t, _)| t)
        {
            Ok(p) => p,
            Err(p) => {
                self.free_pools
                    .insert(p, (slot.item_type, Vec::with_capacity(cfg.max_per_type)));
                p
            }
        };
        let pool = &mut self.free_pools[pos].1;
        if pool.len() < cfg.max_per_type {
            pool.push(FreeSlot {
                slot_id: slot.slot_id,
                recycle_epoch: slot.recycle_epoch,
            });
            self.total_pooled += 1;
        }
    }

    fn pop_pooled(&mut self, item_type: ItemType) -> Option<FreeSlot> {
        if !matches!(self.mode, RecycleMode::Recycled(_)) || self.total_pooled == 0 {
            return None;
        }
        let pos = self
            .free_pools
            .binary_search_by_key(&item_type, |&(t, _)| t)
            .ok()?;
        let popped = self.free_pools[pos].1.pop()?;
        self.total_pooled = self.total_pooled.saturating_sub(1);
        Some(popped)
    }

    fn evict_one_pooled(&mut self) -> bool {
        for (_, pool) in &mut self.free_pools {
            if pool.pop().is_some() {
                self.total_pooled = self.total_pooled.saturating_sub(1);
                return true;
            }
        }
        false
    }
}
