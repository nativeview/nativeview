//! Unified size model coordinating [`FenwickSizeTree`], [`MultiTypeAverageWindow`],
//! [`MeasuredSizeCache`], and lazy [`ItemLoadState`] tracking.

use crate::estimator::{
    DEFAULT_AVERAGE_WINDOW, DEFAULT_CACHE_CAPACITY, ItemKey, ItemType, LayoutSignature,
    MeasuredSizeCache, MultiTypeAverageWindow,
};
use crate::fenwick::{
    FenwickSizeTree, bitset_insert_zeros, bitset_remove, bitset_truncate, get_bit, set_bit,
    words_for_bits,
};
use crate::px::{HYSTERESIS_PX16, MIN_ITEM_PX16, Px16, Px16Sum};

/// Data readiness of an item, preventing unloaded skeleton placeholders from poisoning averages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemLoadState {
    /// Item holds real content; measurements update running averages and the LRU size cache.
    #[default]
    Ready,
    /// Item is a lazy/loading placeholder; never poisons running averages or the measured cache.
    Loading,
}

/// Result returned by [`SizeModel::record_measurement`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeasurementOutcome {
    /// `true` when the item's effective extent in the Fenwick tree changed.
    pub changed: bool,
    /// Signed change in `px16` applied to this item (`applied - previous`).
    pub delta_px16: i64,
    /// Effective size before this measurement.
    pub previous_px16: Px16,
    /// Effective size after this measurement.
    pub applied_px16: Px16,
}

/// Configuration for [`SizeModel`].
#[derive(Clone, Copy, Debug)]
pub struct SizeModelConfig {
    /// Initial fallback item size before measurements arrive.
    pub initial_estimate: Px16,
    /// Sliding average window size per [`ItemType`] (`1..=32`).
    pub average_window: usize,
    /// Maximum entries retained in [`MeasuredSizeCache`].
    pub cache_capacity: usize,
    /// Sub-pixel jitter threshold for repeat measurements (default `0.5 px`).
    pub hysteresis: Px16,
    /// Minimum item size clamp (default `1.0 px`).
    pub min_item_size: Px16,
}

impl Default for SizeModelConfig {
    fn default() -> Self {
        Self {
            initial_estimate: Px16::from_px_u32(48),
            average_window: DEFAULT_AVERAGE_WINDOW,
            cache_capacity: DEFAULT_CACHE_CAPACITY,
            hysteresis: HYSTERESIS_PX16,
            min_item_size: MIN_ITEM_PX16,
        }
    }
}

/// Coordinates exact fixed-point Fenwick sums, per-type running averages, signature-validated
/// LRU caching, and lazy-loading state tracking.
#[derive(Clone, Debug)]
pub struct SizeModel {
    tree: FenwickSizeTree,
    averages: MultiTypeAverageWindow,
    cache: MeasuredSizeCache,
    signature: LayoutSignature,
    loading_bits: Vec<u64>,
    hysteresis: Px16,
    min_item_size: Px16,
}

impl SizeModel {
    /// Creates a model for `len` items with `initial_estimate` and default configuration.
    pub fn new(len: usize, initial_estimate: Px16) -> Self {
        Self::with_config(
            len,
            SizeModelConfig {
                initial_estimate,
                ..SizeModelConfig::default()
            },
        )
    }

    /// Creates a model with explicit [`SizeModelConfig`].
    pub fn with_config(len: usize, config: SizeModelConfig) -> Self {
        let min_item = config.min_item_size.max(MIN_ITEM_PX16);
        let init_est = config.initial_estimate.max(min_item);
        Self {
            tree: FenwickSizeTree::new(len),
            averages: MultiTypeAverageWindow::new(init_est, config.average_window),
            cache: MeasuredSizeCache::new(config.cache_capacity),
            signature: LayoutSignature::default(),
            loading_bits: vec![0u64; words_for_bits(len)],
            hysteresis: config.hysteresis,
            min_item_size: min_item,
        }
    }

    /// Number of items in the list.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.tree.len()
    }

    /// Returns `true` when the list is empty.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    /// Current active [`LayoutSignature`].
    #[inline(always)]
    pub const fn layout_signature(&self) -> LayoutSignature {
        self.signature
    }

    /// Current running estimate for [`ItemType::DEFAULT`].
    #[inline(always)]
    pub const fn default_estimate(&self) -> Px16 {
        self.averages.default_estimate()
    }

    /// Current running estimate for `item_type`.
    #[inline]
    pub fn estimate_for(&self, item_type: ItemType) -> Px16 {
        self.averages.estimate_for(item_type)
    }

    /// Configures an initial per-type fallback estimate before samples of `item_type` arrive.
    pub fn set_type_estimate(&mut self, item_type: ItemType, estimate: Px16) {
        self.averages
            .set_type_fallback(item_type, estimate.max(self.min_item_size));
    }

    /// Returns the number of measured items.
    #[inline(always)]
    pub fn measured_count(&self) -> usize {
        self.tree.measured_count()
    }

    /// Returns `true` if `index` has a recorded measurement.
    #[inline(always)]
    pub fn is_measured(&self, index: usize) -> bool {
        self.tree.is_measured(index)
    }

    /// Returns the load state of `index` (`Ready` if out of bounds).
    #[inline]
    pub fn load_state(&self, index: usize) -> ItemLoadState {
        if index < self.tree.len() && get_bit(&self.loading_bits, index) {
            ItemLoadState::Loading
        } else {
            ItemLoadState::Ready
        }
    }

    /// Marks `index` as [`ItemLoadState::Ready`] or [`ItemLoadState::Loading`].
    #[inline]
    pub fn set_load_state(&mut self, index: usize, state: ItemLoadState) {
        if index < self.tree.len() {
            set_bit(&mut self.loading_bits, index, state == ItemLoadState::Loading);
        }
    }

    /// Effective size of `index` in O(1).
    #[inline(always)]
    pub fn size_of(&self, index: usize) -> Px16 {
        self.tree.size_of(index, self.averages.default_estimate())
    }

    /// Total extent of all items (excluding gaps/padding) in **O(1)**.
    #[inline(always)]
    pub fn total_extent(&self) -> Px16Sum {
        self.tree.total_extent(self.averages.default_estimate())
    }

    /// Cumulative start offset of `index` (excluding gaps/padding) in **O(log N)**.
    #[inline(always)]
    pub fn offset_of(&self, index: usize) -> Px16Sum {
        self.tree.offset_of(index, self.averages.default_estimate())
    }

    /// Binary-lifting lower bound without gaps in **O(log N)**, 0 allocations.
    #[inline(always)]
    pub fn lower_bound_with_offset(&self, offset_px16: Px16Sum) -> (usize, Px16Sum) {
        self.tree
            .lower_bound_with_offset(offset_px16, self.averages.default_estimate())
    }

    /// Binary-lifting lower bound with inter-item `gap_px16` in **O(log N)**, 0 allocations.
    #[inline(always)]
    pub fn lower_bound_with_gap(
        &self,
        offset_px16: Px16Sum,
        gap_px16: Px16,
    ) -> (usize, Px16Sum) {
        self.tree
            .lower_bound_with_gap(offset_px16, self.averages.default_estimate(), gap_px16)
    }

    /// Records a measured size for `index` with `0.5 px` hysteresis on re-measurement and zero
    /// steady-state heap allocations for already-known item types.
    ///
    /// When `load_state == ItemLoadState::Loading`, the measurement never updates running
    /// averages, never enters [`MeasuredSizeCache`], and never marks the item measured; if a
    /// non-zero placeholder size is supplied, it is stored as an unmeasured explicit estimate.
    pub fn record_measurement(
        &mut self,
        index: usize,
        key: ItemKey,
        item_type: ItemType,
        measured_px16: Px16,
        load_state: ItemLoadState,
    ) -> MeasurementOutcome {
        if index >= self.tree.len() {
            return MeasurementOutcome::default();
        }
        set_bit(
            &mut self.loading_bits,
            index,
            load_state == ItemLoadState::Loading,
        );

        let prev = self.size_of(index);
        if load_state == ItemLoadState::Loading {
            if self.tree.is_measured(index) {
                // Keep existing real measurement untouched while refreshing.
                return MeasurementOutcome {
                    changed: false,
                    delta_px16: 0,
                    previous_px16: prev,
                    applied_px16: prev,
                };
            }
            if measured_px16.raw() == 0 {
                // Follow dynamic default estimate.
                self.tree.set_estimated(index, Px16::ZERO);
                let applied = self.size_of(index);
                let delta = i64::from(applied.raw()) - i64::from(prev.raw());
                return MeasurementOutcome {
                    changed: delta != 0,
                    delta_px16: delta,
                    previous_px16: prev,
                    applied_px16: applied,
                };
            }
            let sanitized = measured_px16.max(self.min_item_size);
            if prev.within_hysteresis(sanitized, self.hysteresis) {
                return MeasurementOutcome {
                    changed: false,
                    delta_px16: 0,
                    previous_px16: prev,
                    applied_px16: prev,
                };
            }
            self.tree.set_estimated(index, sanitized);
            let delta = i64::from(sanitized.raw()) - i64::from(prev.raw());
            return MeasurementOutcome {
                changed: delta != 0,
                delta_px16: delta,
                previous_px16: prev,
                applied_px16: sanitized,
            };
        }

        let sanitized = measured_px16.max(self.min_item_size);
        let was_measured = self.tree.is_measured(index);
        if was_measured && prev.within_hysteresis(sanitized, self.hysteresis) {
            return MeasurementOutcome {
                changed: false,
                delta_px16: 0,
                previous_px16: prev,
                applied_px16: prev,
            };
        }

        self.averages.record(item_type, sanitized);
        self.cache.insert(key, sanitized, self.signature);
        self.tree.set_measured(index, sanitized);

        let delta = i64::from(sanitized.raw()) - i64::from(prev.raw());
        MeasurementOutcome {
            changed: delta != 0,
            delta_px16: delta,
            previous_px16: prev,
            applied_px16: sanitized,
        }
    }

    /// Hydrates `index` from [`MeasuredSizeCache`] if a matching-signature size is cached, or
    /// applies a known per-type estimate when `item_type != ItemType::DEFAULT`.
    ///
    /// Returns `true` if a cached measurement was restored.
    pub fn hydrate_item(&mut self, index: usize, key: ItemKey, item_type: ItemType) -> bool {
        if index >= self.tree.len() {
            return false;
        }
        if let Some(cached) = self.cache.get(key, self.signature) {
            self.tree.set_measured(index, cached);
            return true;
        }
        if item_type != ItemType::DEFAULT
            && self.averages.has_type_override(item_type)
            && !self.tree.is_measured(index)
        {
            let est = self.averages.estimate_for(item_type);
            self.tree.set_estimated(index, est);
        }
        false
    }

    /// Updates the active [`LayoutSignature`]. When the signature changes, all in-tree item
    /// measurements are cleared so rows re-measure under the new geometry; stale LRU cache
    /// entries are automatically rejected on lookup.
    ///
    /// Returns `true` if the signature changed.
    pub fn set_layout_signature(&mut self, new_signature: LayoutSignature) -> bool {
        if self.signature == new_signature {
            return false;
        }
        self.signature = new_signature;
        self.tree.clear_all_measurements();
        true
    }

    /// Clears any cached and in-tree measurement for `(index, key)`, reverting `index` to its
    /// dynamic estimate so the next layout pass re-measures cleanly.
    pub fn clear_measurement(&mut self, index: usize, key: ItemKey) -> bool {
        let _ = self.cache.remove(key);
        self.tree.clear_measured(index)
    }

    /// Read-only access to the underlying [`FenwickSizeTree`].
    #[inline(always)]
    pub fn tree(&self) -> &FenwickSizeTree {
        &self.tree
    }

    /// Read-only access to the [`MultiTypeAverageWindow`].
    #[inline(always)]
    pub fn averages(&self) -> &MultiTypeAverageWindow {
        &self.averages
    }

    /// Read-only access to the [`MeasuredSizeCache`].
    #[inline(always)]
    pub fn cache(&self) -> &MeasuredSizeCache {
        &self.cache
    }

    /// Mutable access to the [`MeasuredSizeCache`].
    #[inline(always)]
    pub fn cache_mut(&mut self) -> &mut MeasuredSizeCache {
        &mut self.cache
    }

    /// Resets item count to `len` (unmeasured, all `Ready`), retaining cache and running averages.
    pub fn reset(&mut self, len: usize) {
        self.tree.reset(len);
        self.loading_bits.clear();
        self.loading_bits.resize(words_for_bits(len), 0);
    }

    /// Appends `count` unmeasured `Ready` items.
    pub fn append(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        self.tree.append(count);
        self.loading_bits.resize(words_for_bits(self.tree.len()), 0);
    }

    /// Prepends `count` unmeasured `Ready` items at index `0`.
    pub fn prepend(&mut self, count: usize) {
        self.insert_at(0, count);
    }

    /// Inserts `count` unmeasured `Ready` items at `index`.
    pub fn insert_at(&mut self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        let old_len = self.tree.len();
        let pos = index.min(old_len);
        self.tree.insert_at(pos, count);
        bitset_insert_zeros(&mut self.loading_bits, old_len, pos, count);
    }

    /// Removes `count` items starting at `index`.
    pub fn remove_at(&mut self, index: usize, count: usize) {
        let old_len = self.tree.len();
        if count == 0 || index >= old_len {
            return;
        }
        let actual = count.min(old_len - index);
        self.tree.remove_at(index, actual);
        bitset_remove(&mut self.loading_bits, old_len, index, actual);
    }

    /// Truncates the list to `new_len` items.
    pub fn truncate(&mut self, new_len: usize) {
        if new_len >= self.tree.len() {
            return;
        }
        self.tree.truncate(new_len);
        bitset_truncate(&mut self.loading_bits, new_len);
    }

    /// Clears all items while keeping buffers, cache, and averages warm.
    pub fn clear(&mut self) {
        self.tree.clear();
        self.loading_bits.clear();
    }
}
