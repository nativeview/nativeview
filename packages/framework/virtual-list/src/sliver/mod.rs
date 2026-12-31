//! Composable Flutter-style sans-IO [`SliverCoordinator`] combining heterogeneous sections
//! (`Box`, `StickyHeader`, `Linear`, `Grid`, `Masonry`, and `Custom`) into one unified scroll
//! timeline backed by [`FenwickSizeTree`] for O(log S) zero-allocation slicing.

mod query;
pub mod sticky;
pub mod types;

pub use types::{
    ActiveSliver, DefaultSliverCatalogs, SliverAnchorSnapshot, SliverCatalogProvider,
    SliverConstraints, SliverPlacedItem, SliverSlice, SliverSliceBuffers, SliverStickyPlacement,
};

use core::fmt;

use crate::estimator::{ItemKey, ItemType};
use crate::fenwick::FenwickSizeTree;
use crate::layout::{Axis, InlineDirection, GridLayout, LinearLayout, MasonryLayout, VirtualLayout};
use crate::px::{Px16, Px16Sum};
use crate::size_model::{ItemLoadState, MeasurementOutcome, SizeModel};
use crate::sliver::sticky::StickySliverMeta;
use crate::sticky::StickyMode;

/// Configuration for [`SliverCoordinator`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliverCoordinatorConfig {
    /// Unified scroll axis (`Vertical` or `Horizontal`).
    pub axis: Axis,
    /// Inline layout direction (`Ltr` or `Rtl`).
    pub direction: InlineDirection,
    /// Uniform main-axis spacing inserted between consecutive slivers.
    pub sliver_gap_px16: Px16,
    /// Leading padding before sliver `0`.
    pub padding_start_px16: Px16,
    /// Trailing padding after the final sliver.
    pub padding_end_px16: Px16,
    /// Default sticky collision/stacking mode for sticky header slivers.
    pub sticky_mode: StickyMode,
}

/// Heterogeneous section variant hosted inside a [`SliverCoordinator`].
pub enum SliverKind {
    /// Fixed or dynamically-sized box (hero header, banner, empty state, loading footer).
    Box {
        /// Main-axis extent of the box.
        extent: Px16,
    },
    /// Sticky section header pinned within its section's extent.
    StickyHeader {
        /// Main-axis extent of the sticky header.
        extent: Px16,
        /// Push-out or multi-level stacking mode.
        mode: StickyMode,
        /// Nesting level (`0` = outermost section header, higher = nested sub-header).
        level: u8,
    },
    /// Single-axis virtual list delegating to [`LinearLayout`].
    Linear {
        /// Linear layout engine.
        layout: LinearLayout,
        /// Per-item size model for this sliver.
        sizes: SizeModel,
    },
    /// Multi-column virtual grid delegating to [`GridLayout`].
    Grid {
        /// Grid layout engine.
        layout: GridLayout,
        /// Per-item size model for this sliver.
        sizes: SizeModel,
    },
    /// Waterfall virtual masonry feed delegating to [`MasonryLayout`].
    Masonry {
        /// Masonry layout engine.
        layout: MasonryLayout,
        /// Per-item size model for this sliver.
        sizes: SizeModel,
    },
    /// User-defined [`VirtualLayout`] implementation.
    Custom {
        /// Boxed custom layout.
        layout: Box<dyn VirtualLayout>,
        /// Per-item size model for this sliver.
        sizes: SizeModel,
    },
}

impl fmt::Debug for SliverKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Box { extent } => f.debug_struct("Box").field("extent", extent).finish(),
            Self::StickyHeader {
                extent,
                mode,
                level,
            } => f
                .debug_struct("StickyHeader")
                .field("extent", extent)
                .field("mode", mode)
                .field("level", level)
                .finish(),
            Self::Linear { layout, sizes } => f
                .debug_struct("Linear")
                .field("layout", layout)
                .field("len", &sizes.len())
                .finish(),
            Self::Grid { layout, sizes } => f
                .debug_struct("Grid")
                .field("layout", layout)
                .field("len", &sizes.len())
                .finish(),
            Self::Masonry { layout, sizes } => f
                .debug_struct("Masonry")
                .field("layout", layout)
                .field("len", &sizes.len())
                .finish(),
            Self::Custom { sizes, .. } => f
                .debug_struct("Custom")
                .field("len", &sizes.len())
                .finish(),
        }
    }
}

impl SliverKind {
    /// Current main-axis extent of this sliver.
    #[inline]
    pub fn extent_px16(&self) -> Px16Sum {
        match self {
            Self::Box { extent } | Self::StickyHeader { extent, .. } => Px16Sum::from_px16(*extent),
            Self::Linear { layout, sizes } => layout.total_extent(sizes),
            Self::Grid { layout, sizes } => layout.total_extent(sizes),
            Self::Masonry { layout, sizes } => layout.total_extent(sizes),
            Self::Custom { layout, sizes } => layout.total_extent(sizes),
        }
    }

    /// Item count for item-bearing slivers (`0` for `Box` and `StickyHeader`).
    #[inline]
    pub fn item_len(&self) -> usize {
        match self {
            Self::Box { .. } | Self::StickyHeader { .. } => 0,
            Self::Linear { sizes, .. }
            | Self::Grid { sizes, .. }
            | Self::Masonry { sizes, .. }
            | Self::Custom { sizes, .. } => sizes.len(),
        }
    }
}

pub(super) struct SliverEntry {
    pub key: ItemKey,
    pub kind: SliverKind,
    pub section_sliver_count: Option<usize>,
}

/// Composable sans-IO Sliver layout engine coordinating heterogeneous sections in one scroll
/// timeline with O(log S) Fenwick-indexed slicing and zero steady-state heap allocations.
pub struct SliverCoordinator {
    pub(super) config: SliverCoordinatorConfig,
    pub(super) slivers: Vec<SliverEntry>,
    pub(super) extent_tree: FenwickSizeTree,
    pub(super) sticky_metas: Vec<StickySliverMeta>,
    pub(super) has_nested_sticky: bool,
    pub(super) has_dirty_slivers: bool,
}

impl fmt::Debug for SliverCoordinator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SliverCoordinator")
            .field("config", &self.config)
            .field("sliver_count", &self.slivers.len())
            .field("total_extent_px16", &self.total_extent())
            .finish()
    }
}

impl Default for SliverCoordinator {
    fn default() -> Self {
        Self::new(SliverCoordinatorConfig::default())
    }
}

impl SliverCoordinator {
    /// Creates an empty [`SliverCoordinator`] with `config`.
    pub fn new(config: SliverCoordinatorConfig) -> Self {
        Self {
            config,
            slivers: Vec::new(),
            extent_tree: FenwickSizeTree::new(0),
            sticky_metas: Vec::new(),
            has_nested_sticky: false,
            has_dirty_slivers: false,
        }
    }

    /// Active coordinator configuration.
    #[inline(always)]
    pub const fn config(&self) -> SliverCoordinatorConfig {
        self.config
    }

    /// Updates coordinator configuration.
    #[inline(always)]
    pub fn set_config(&mut self, config: SliverCoordinatorConfig) {
        self.config = config;
    }

    /// Number of registered slivers.
    #[inline(always)]
    pub fn sliver_count(&self) -> usize {
        self.slivers.len()
    }

    /// Returns `true` when zero slivers are registered.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.slivers.is_empty()
    }

    /// Whether one of its lists has no item, for example because its items still load.
    pub fn has_empty_list(&self) -> bool {
        let is_list = |kind: &SliverKind| !matches!(kind, SliverKind::Box { .. } | SliverKind::StickyHeader { .. });
        self.slivers.iter().any(|sliver| is_list(&sliver.kind) && sliver.kind.item_len() == 0)
    }

    /// Appends a sliver with identity `key` and returns its index.
    pub fn push_sliver(&mut self, key: ItemKey, kind: SliverKind) -> usize {
        let idx = self.slivers.len();
        let extent = kind.extent_px16().saturating_to_px16();
        self.slivers.push(SliverEntry {
            key,
            kind,
            section_sliver_count: None,
        });
        self.extent_tree.append(1);
        self.extent_tree.set_measured(idx, extent);
        self.rebuild_sticky_index();
        idx
    }

    /// Inserts a sliver at `index` (clamped to `sliver_count`).
    pub fn insert_sliver(&mut self, index: usize, key: ItemKey, kind: SliverKind) -> usize {
        let pos = index.min(self.slivers.len());
        let extent = kind.extent_px16().saturating_to_px16();
        self.slivers.insert(
            pos,
            SliverEntry {
                key,
                kind,
                section_sliver_count: None,
            },
        );
        self.extent_tree.insert_at(pos, 1);
        self.extent_tree.set_measured(pos, extent);
        self.rebuild_sticky_index();
        pos
    }

    /// Removes the sliver at `index`, returning its [`SliverKind`] if valid.
    pub fn remove_sliver(&mut self, index: usize) -> Option<SliverKind> {
        if index >= self.slivers.len() {
            return None;
        }
        let removed = self.slivers.remove(index);
        self.extent_tree.remove_at(index, 1);
        self.rebuild_sticky_index();
        Some(removed.kind)
    }

    /// Restricts a [`SliverKind::StickyHeader`] at `sliver_index` to stay pinned only through the
    /// next `following_slivers` slivers (`None` = pin until next same-or-shallower sticky header).
    pub fn set_sticky_section_span(
        &mut self,
        sliver_index: usize,
        following_slivers: Option<usize>,
    ) {
        if let Some(entry) = self.slivers.get_mut(sliver_index) {
            entry.section_sliver_count = following_slivers;
            self.rebuild_sticky_index();
        }
    }

    /// Read-only access to the [`SliverKind`] at `sliver_index`.
    #[inline]
    pub fn sliver(&self, sliver_index: usize) -> Option<&SliverKind> {
        self.slivers.get(sliver_index).map(|e| &e.kind)
    }

    /// Mutable access to the [`SliverKind`] at `sliver_index`. Call [`Self::sync_sliver_extent`]
    /// afterwards if the sliver's extent changed.
    #[inline]
    pub fn sliver_mut(&mut self, sliver_index: usize) -> Option<&mut SliverKind> {
        self.slivers.get_mut(sliver_index).map(|e| &mut e.kind)
    }

    /// Identity key of `sliver_index`.
    #[inline]
    pub fn sliver_key(&self, sliver_index: usize) -> Option<ItemKey> {
        self.slivers.get(sliver_index).map(|e| e.key)
    }

    /// Updates a `Box` sliver's extent in O(log S) with zero allocations.
    pub fn set_box_extent(&mut self, sliver_index: usize, extent: Px16) -> bool {
        let Some(entry) = self.slivers.get_mut(sliver_index) else {
            return false;
        };
        if let SliverKind::Box { extent: cur } = &mut entry.kind {
            *cur = extent;
            self.extent_tree.set_measured(sliver_index, extent);
            return true;
        }
        false
    }

    /// Updates a `StickyHeader` sliver's extent in O(log S) with zero allocations.
    pub fn set_sticky_extent(&mut self, sliver_index: usize, extent: Px16) -> bool {
        let Some(entry) = self.slivers.get_mut(sliver_index) else {
            return false;
        };
        if let SliverKind::StickyHeader { extent: cur, .. } = &mut entry.kind {
            *cur = extent;
            self.extent_tree.set_measured(sliver_index, extent);
            for meta in &mut self.sticky_metas {
                if meta.sliver_index == sliver_index {
                    meta.extent_px16 = extent;
                    break;
                }
            }
            return true;
        }
        false
    }

    /// Recomputes and records the cached Fenwick extent for `sliver_index` in O(log S), 0 allocs.
    pub fn sync_sliver_extent(&mut self, sliver_index: usize) -> Option<Px16Sum> {
        let entry = self.slivers.get(sliver_index)?;
        let ext = entry.kind.extent_px16();
        self.extent_tree
            .set_measured(sliver_index, ext.saturating_to_px16());
        Some(ext)
    }

    /// Records a measured item size inside an item-bearing sliver and updates both the child
    /// layout (`GridLayout` / `MasonryLayout`) and the coordinator's Fenwick extent tree in
    /// **O(log S + log N)** with **zero steady-state heap allocations**.
    #[allow(clippy::too_many_arguments)]
    pub fn record_item_measurement(
        &mut self,
        sliver_index: usize,
        item_index: usize,
        key: ItemKey,
        item_type: ItemType,
        measured_px16: Px16,
        load_state: ItemLoadState,
    ) -> MeasurementOutcome {
        let Some(entry) = self.slivers.get_mut(sliver_index) else {
            return MeasurementOutcome::default();
        };
        let outcome = match &mut entry.kind {
            SliverKind::Box { .. } | SliverKind::StickyHeader { .. } => {
                return MeasurementOutcome::default();
            }
            SliverKind::Linear { sizes, .. } => {
                sizes.record_measurement(item_index, key, item_type, measured_px16, load_state)
            }
            SliverKind::Custom { layout, sizes } => {
                let out = sizes.record_measurement(
                    item_index,
                    key,
                    item_type,
                    measured_px16,
                    load_state,
                );
                if out.changed {
                    let _ = layout.on_item_measured(item_index, sizes, 0);
                }
                out
            }
            SliverKind::Grid { layout, sizes } => {
                let out = sizes.record_measurement(
                    item_index,
                    key,
                    item_type,
                    measured_px16,
                    load_state,
                );
                if out.changed {
                    layout.on_item_measured(item_index, sizes);
                }
                out
            }
            SliverKind::Masonry { layout, sizes } => {
                let out = sizes.record_measurement(
                    item_index,
                    key,
                    item_type,
                    measured_px16,
                    load_state,
                );
                if out.changed {
                    layout.on_item_measured(item_index, sizes);
                }
                out
            }
        };
        let new_ext = entry.kind.extent_px16();
        self.extent_tree
            .set_measured(sliver_index, new_ext.saturating_to_px16());
        outcome
    }

    /// Records an item measurement inside `sliver_index` without flushing chunked/waterfall
    /// layouts (`Masonry` / `Custom`) yet. Call [`Self::flush_dirty_slivers`] once at batch end
    /// so N item resizes coalesce into 1 layout recompute instead of N.
    #[allow(clippy::too_many_arguments)]
    pub fn record_item_measurement_deferred(
        &mut self,
        sliver_index: usize,
        item_index: usize,
        key: ItemKey,
        item_type: ItemType,
        measured_px16: Px16,
        load_state: ItemLoadState,
    ) -> MeasurementOutcome {
        let Some(entry) = self.slivers.get_mut(sliver_index) else {
            return MeasurementOutcome::default();
        };
        let mut deferred_dirty = false;
        let outcome = match &mut entry.kind {
            SliverKind::Box { .. } | SliverKind::StickyHeader { .. } => {
                return MeasurementOutcome::default();
            }
            SliverKind::Linear { sizes, .. } => {
                sizes.record_measurement(item_index, key, item_type, measured_px16, load_state)
            }
            SliverKind::Custom { layout, sizes } => {
                let out = sizes.record_measurement(
                    item_index,
                    key,
                    item_type,
                    measured_px16,
                    load_state,
                );
                if out.changed {
                    layout.mark_item_measured(item_index, sizes);
                    deferred_dirty = layout.is_dirty();
                }
                out
            }
            SliverKind::Grid { layout, sizes } => {
                let out = sizes.record_measurement(
                    item_index,
                    key,
                    item_type,
                    measured_px16,
                    load_state,
                );
                if out.changed {
                    layout.on_item_measured(item_index, sizes);
                }
                out
            }
            SliverKind::Masonry { layout, sizes } => {
                let out = sizes.record_measurement(
                    item_index,
                    key,
                    item_type,
                    measured_px16,
                    load_state,
                );
                if out.changed {
                    layout.mark_item_measured(item_index, sizes);
                    deferred_dirty = layout.is_dirty();
                }
                out
            }
        };
        if deferred_dirty {
            self.has_dirty_slivers = true;
        } else if outcome.changed {
            let new_ext = entry.kind.extent_px16();
            self.extent_tree
                .set_measured(sliver_index, new_ext.saturating_to_px16());
        }
        outcome
    }

    /// Flushes any slivers marked dirty by [`Self::record_item_measurement_deferred`] and
    /// synchronizes their Fenwick extents (O(1) no-op when clean).
    #[inline]
    pub fn flush_dirty_slivers(&mut self) {
        if !self.has_dirty_slivers {
            return;
        }
        self.has_dirty_slivers = false;
        for idx in 0..self.slivers.len() {
            let dirty = match &mut self.slivers[idx].kind {
                SliverKind::Masonry { layout, sizes } if layout.is_dirty() => {
                    layout.flush_dirty(sizes);
                    true
                }
                SliverKind::Custom { layout, sizes } if layout.is_dirty() => {
                    let _ = layout.recompute_chunk(sizes, 0);
                    true
                }
                _ => false,
            };
            if dirty {
                let new_ext = self.slivers[idx].kind.extent_px16();
                self.extent_tree
                    .set_measured(idx, new_ext.saturating_to_px16());
            }
        }
    }

    /// Total global scroll extent across all slivers, gaps, and padding in **O(1)**.
    #[inline]
    pub fn total_extent(&self) -> Px16Sum {
        let count = self.slivers.len();
        let pad = u64::from(self.config.padding_start_px16.raw())
            .saturating_add(u64::from(self.config.padding_end_px16.raw()));
        if count == 0 {
            return Px16Sum(pad);
        }
        let gaps = (count.saturating_sub(1) as u64)
            .saturating_mul(u64::from(self.config.sliver_gap_px16.raw()));
        self.extent_tree
            .total_extent(Px16::ZERO)
            .saturating_add(Px16Sum(gaps))
            .saturating_add(Px16Sum(pad))
    }

    /// Global main-axis start offset of `sliver_index` in **O(log S)**.
    #[inline]
    pub fn sliver_offset(&self, sliver_index: usize) -> Px16Sum {
        let clamped = sliver_index.min(self.slivers.len());
        let gaps =
            (clamped as u64).saturating_mul(u64::from(self.config.sliver_gap_px16.raw()));
        Px16Sum::from_px16(self.config.padding_start_px16)
            .saturating_add(self.extent_tree.offset_of(clamped, Px16::ZERO))
            .saturating_add(Px16Sum(gaps))
    }

    /// Cached extent of `sliver_index` in **O(1)**.
    #[inline]
    pub fn sliver_extent(&self, sliver_index: usize) -> Px16Sum {
        Px16Sum::from_px16(self.extent_tree.size_of(sliver_index, Px16::ZERO))
    }

    /// Global main-axis end offset of `sliver_index` in **O(log S)**.
    #[inline]
    pub fn sliver_end_offset(&self, sliver_index: usize) -> Px16Sum {
        self.sliver_offset(sliver_index)
            .saturating_add(self.sliver_extent(sliver_index))
    }

    fn rebuild_sticky_index(&mut self) {
        self.sticky_metas.clear();
        let mut nested = false;
        for (idx, entry) in self.slivers.iter().enumerate() {
            if let SliverKind::StickyHeader {
                extent,
                mode,
                level,
            } = entry.kind
            {
                if level > 0 {
                    nested = true;
                }
                self.sticky_metas.push(StickySliverMeta {
                    sliver_index: idx,
                    sliver_key: entry.key,
                    extent_px16: extent,
                    mode,
                    level,
                    section_sliver_count: entry.section_sliver_count,
                });
            }
        }
        self.has_nested_sticky = nested;
    }
}
