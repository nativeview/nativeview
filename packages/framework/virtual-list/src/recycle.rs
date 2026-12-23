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
    /// Maximum unused slots kept across all item types (default `64`; `0` turns reuse off).
    pub max_pool_size: usize,
    /// Maximum unused slots kept for any single [`ItemType`] (default `32`; `0` turns reuse off).
    pub max_per_type: usize,
    /// When a reused slot swaps the old item's content for the new one's.
    pub rebind: ContentRebind,
}

/// When a recycled slot that moved to another item swaps its content. The default is
/// [`Self::Stale`] on the web and [`Self::Immediate`] elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentRebind {
    /// In the frame the slot moves, however long that takes.
    Immediate,
    /// In the frame the slot moves if the frame has time for it; otherwise the slot shows the old
    /// item's content at the new place until a later frame does. Fast scrolling then never waits
    /// for content and never shows an empty slot.
    Stale,
}

impl Default for RecyclePoolConfig {
    fn default() -> Self {
        Self {
            max_pool_size: 64,
            max_per_type: 32,
            rebind: ContentRebind::default(),
        }
    }
}

impl Default for ContentRebind {
    fn default() -> Self {
        #[cfg(feature = "view")]
        if nativeview_style::PlatformKind::runtime().is_web() {
            return Self::Stale;
        }
        Self::Immediate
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
pub struct AssignedSlot<K = ItemKey> {
    /// Physical host view slot identifier.
    pub slot_id: SlotId,
    /// Logical item index currently bound to this slot.
    pub index: usize,
    /// Stable key currently bound to this slot.
    pub key: K,
    /// [`ItemType`] of this slot (invariant across reuses).
    pub item_type: ItemType,
    /// Monotonic reuse counter (`0` on first mount, incremented on every recycle).
    pub recycle_epoch: u32,
    /// `true` if this slot was pulled from the free pool during this sync pass.
    pub reused: bool,
}

/// One item asking [`RenderStack::sync_requests`] for a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotRequest<K = ItemKey> {
    /// Logical item index.
    pub index: usize,
    /// Stable identity.
    pub key: K,
    /// Archetype; a slot is only reused within its type.
    pub item_type: ItemType,
}

#[derive(Clone, Copy, Debug)]
struct FreeSlot<K> {
    slot_id: SlotId,
    recycle_epoch: u32,
    /// The item the slot held when it was retired.
    key: K,
}

/// Position of an unmatched request for `key` (and `item_type`, when given).
fn find_request<K: Copy + Ord>(
    by_key: &[(K, usize)],
    matched: &[bool],
    requests: &[AssignedSlot<K>],
    key: K,
    item_type: Option<ItemType>,
) -> Option<usize> {
    let first = by_key.partition_point(|&(k, _)| k < key);
    by_key[first..]
        .iter()
        .take_while(|&&(k, _)| k == key)
        .map(|&(_, pos)| pos)
        .find(|&pos| !matched[pos] && item_type.is_none_or(|t| requests[pos].item_type == t))
}

/// Typed view-slot allocator supporting both [`RecycleMode::Keyed`] and
/// [`RecycleMode::Recycled`] with 2-pass stable-`ItemKey` preservation and zero steady-state
/// heap allocations.
#[derive(Clone, Debug)]
pub struct RenderStack<K = ItemKey> {
    mode: RecycleMode,
    next_slot_id: u32,
    active: Vec<AssignedSlot<K>>,
    next_active: Vec<AssignedSlot<K>>,
    matched_incoming: Vec<bool>,
    /// `(key, position)` of the incoming requests, sorted.
    by_key: Vec<(K, usize)>,
    free_pools: Vec<(ItemType, Vec<FreeSlot<K>>)>,
    total_pooled: usize,
}

impl RenderStack {
    /// Synchronizes active slots against `visible`; see [`Self::sync_requests`].
    pub fn sync(&mut self, visible: &[PlacedItem]) -> &[AssignedSlot] {
        self.sync_requests(
            visible.iter().map(|it| SlotRequest {
                index: it.index,
                key: it.key,
                item_type: it.item_type,
            }),
            |_| None,
            |_, _| 0,
        )
    }
}

impl<K: Copy + Ord> RenderStack<K> {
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
            by_key: Vec::with_capacity(active_capacity),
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
            RecycleMode::Recycled(_) => self.trim_pools(),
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
    pub fn active_slots(&self) -> &[AssignedSlot<K>] {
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

    /// Synchronizes active slots against `requests` using 2-pass stable-key preservation:
    ///
    /// 1. Pass 1 keeps every still-requested `(ItemKey, ItemType)` bound to its exact [`SlotId`]
    ///    and `recycle_epoch`, and retires departed slots to the typed pool (in `Recycled` mode).
    ///    A slot whose content lags behind its assignment is matched by the item it `shown`s
    ///    first, so a reversed scroll takes back what is on screen and no item is shown twice.
    /// 2. Pass 2 assigns entering items either a recycled slot of matching [`ItemType`] (with
    ///    incremented `recycle_epoch` and `reused = true`) or a freshly allocated [`SlotId`]. Of
    ///    the pooled slots it takes the one that last held the same key, else the one with the
    ///    highest `affinity(last_key, key)`, else the one retired last: it is still displayed, so
    ///    reusing it only moves it.
    ///
    /// Returns `&[AssignedSlot]` in request order with zero steady-state heap allocations once
    /// buffers and type pools are warm.
    pub fn sync_requests(
        &mut self,
        requests: impl Iterator<Item = SlotRequest<K>>,
        shown: impl Fn(SlotId) -> Option<K>,
        affinity: impl Fn(K, K) -> u8,
    ) -> &[AssignedSlot<K>] {
        self.next_active.clear();
        self.next_active.extend(requests.map(|r| AssignedSlot {
            slot_id: SlotId(0),
            index: r.index,
            key: r.key,
            item_type: r.item_type,
            recycle_epoch: 0,
            reused: false,
        }));
        self.matched_incoming.clear();
        self.matched_incoming.resize(self.next_active.len(), false);
        self.by_key.clear();
        self.by_key
            .extend(self.next_active.iter().enumerate().map(|(pos, slot)| (slot.key, pos)));
        self.by_key.sort_unstable();

        if matches!(self.mode, RecycleMode::Recycled(_)) {
            self.active.retain(|slot| {
                let claimed = shown(slot.slot_id)
                    .filter(|&key| key != slot.key)
                    .and_then(|key| find_request(&self.by_key, &self.matched_incoming, &self.next_active, key, Some(slot.item_type)));
                if let Some(pos) = claimed {
                    self.matched_incoming[pos] = true;
                    self.next_active[pos].slot_id = slot.slot_id;
                    self.next_active[pos].recycle_epoch = slot.recycle_epoch;
                }
                claimed.is_none()
            });
            for (item_type, pool) in &mut self.free_pools {
                pool.retain(|free| {
                    let claimed = shown(free.slot_id).and_then(|key| {
                        find_request(&self.by_key, &self.matched_incoming, &self.next_active, key, Some(*item_type))
                    });
                    if let Some(pos) = claimed {
                        self.matched_incoming[pos] = true;
                        self.next_active[pos].slot_id = free.slot_id;
                        self.next_active[pos].recycle_epoch = free.recycle_epoch;
                        self.total_pooled -= 1;
                    }
                    claimed.is_none()
                });
            }
        }

        // A keyed slot belongs to its key alone; a pooled one can only be reused within its type.
        let keyed = matches!(self.mode, RecycleMode::Keyed);
        for i in 0..self.active.len() {
            let slot = self.active[i];
            let item_type = (!keyed).then_some(slot.item_type);
            let matched =
                find_request(&self.by_key, &self.matched_incoming, &self.next_active, slot.key, item_type);
            if let Some(pos) = matched {
                self.matched_incoming[pos] = true;
                self.next_active[pos].slot_id = slot.slot_id;
                self.next_active[pos].recycle_epoch = slot.recycle_epoch;
            } else {
                self.retire_slot(slot);
            }
        }

        for pos in 0..self.next_active.len() {
            if self.matched_incoming[pos] {
                continue;
            }
            let AssignedSlot { key, item_type, .. } = self.next_active[pos];
            if let Some(recycled) = self.take_pooled(item_type, key, &affinity) {
                let slot = &mut self.next_active[pos];
                slot.slot_id = recycled.slot_id;
                slot.recycle_epoch = recycled.recycle_epoch.saturating_add(1);
                slot.reused = true;
            } else {
                self.next_active[pos].slot_id = SlotId(self.next_slot_id);
                self.next_slot_id = self.next_slot_id.wrapping_add(1);
            }
        }
        self.trim_pools();

        core::mem::swap(&mut self.active, &mut self.next_active);
        &self.active
    }

    fn retire_slot(&mut self, slot: AssignedSlot<K>) {
        let RecycleMode::Recycled(cfg) = self.mode else {
            return;
        };
        if cfg.max_pool_size == 0 || cfg.max_per_type == 0 {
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
        self.free_pools[pos].1.push(FreeSlot {
            slot_id: slot.slot_id,
            recycle_epoch: slot.recycle_epoch,
            key: slot.key,
        });
        self.total_pooled += 1;
    }

    fn take_pooled(
        &mut self,
        item_type: ItemType,
        key: K,
        affinity: &impl Fn(K, K) -> u8,
    ) -> Option<FreeSlot<K>> {
        if self.total_pooled == 0 {
            return None;
        }
        let pos = self
            .free_pools
            .binary_search_by_key(&item_type, |&(t, _)| t)
            .ok()?;
        let pool = &mut self.free_pools[pos].1;
        let mut best: Option<(usize, u8)> = None;
        for (i, free) in pool.iter().enumerate() {
            if free.key == key {
                best = Some((i, u8::MAX));
                break;
            }
            let score = affinity(free.key, key);
            if best.is_none_or(|(_, top)| score >= top) {
                best = Some((i, score));
            }
        }
        let taken = pool.remove(best?.0);
        self.total_pooled -= 1;
        Some(taken)
    }

    /// Drops the slots beyond the pool bounds, longest retired first. Runs after assignment: the
    /// bounds limit the slots kept unused, not how many a jump can reuse.
    fn trim_pools(&mut self) {
        let RecycleMode::Recycled(cfg) = self.mode else {
            return;
        };
        for (_, pool) in &mut self.free_pools {
            let excess = pool.len().saturating_sub(cfg.max_per_type);
            pool.drain(..excess);
            self.total_pooled -= excess;
        }
        while self.total_pooled > cfg.max_pool_size && self.evict_one_pooled() {}
    }

    fn evict_one_pooled(&mut self) -> bool {
        for (_, pool) in &mut self.free_pools {
            if !pool.is_empty() {
                pool.remove(0);
                self.total_pooled = self.total_pooled.saturating_sub(1);
                return true;
            }
        }
        false
    }
}
