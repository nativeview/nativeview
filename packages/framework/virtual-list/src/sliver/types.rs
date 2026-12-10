//! Shared geometry, output buffer, catalog, and MVCP anchor types for [`super::SliverCoordinator`].

use crate::estimator::ItemKey;
use crate::layout::{ItemCatalog, PlacedItem, ViewportGeometry};
use crate::px::{Px16, Px16Sum};

/// Per-sliver viewport constraints derived from the global scroll timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliverConstraints {
    /// Scroll offset local to this sliver (`0` when the global viewport begins before this sliver).
    pub local_scroll_offset_px16: Px16Sum,
    /// Visible viewport extent along the main axis overlapping this sliver.
    pub viewport_extent_px16: Px16,
    /// Viewport extent along the cross axis.
    pub cross_extent_px16: Px16,
    /// Leading draw-ahead overscan margin remaining for this sliver.
    pub leading_overscan_px16: Px16,
    /// Trailing draw-ahead overscan margin remaining for this sliver.
    pub trailing_overscan_px16: Px16,
}

impl SliverConstraints {
    /// Converts these constraints into a child [`ViewportGeometry`] for [`crate::VirtualLayout::compute_visible`].
    #[inline(always)]
    pub const fn to_viewport_geometry(&self) -> ViewportGeometry {
        ViewportGeometry {
            scroll_offset_px16: self.local_scroll_offset_px16,
            viewport_main_px16: self.viewport_extent_px16,
            viewport_cross_px16: self.cross_extent_px16,
            overscan_before_px16: self.leading_overscan_px16,
            overscan_after_px16: self.trailing_overscan_px16,
        }
    }
}

/// Active sliver descriptor emitted into [`SliverSliceBuffers::active_slivers`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveSliver {
    /// Zero-based index of this sliver inside [`super::SliverCoordinator`].
    pub sliver_index: usize,
    /// Stable identity key of this sliver.
    pub sliver_key: ItemKey,
    /// Global main-axis start offset from coordinator content start.
    pub global_offset_px16: Px16Sum,
    /// Total main-axis extent of this sliver.
    pub extent_px16: Px16Sum,
    /// Local constraints passed to this sliver.
    pub constraints: SliverConstraints,
    /// Inclusive start index into [`SliverSliceBuffers::items`] for items emitted by this sliver.
    pub item_range_start: usize,
    /// Exclusive end index into [`SliverSliceBuffers::items`] for items emitted by this sliver.
    pub item_range_end: usize,
}

impl ActiveSliver {
    /// Global main-axis end offset (`global_offset_px16 + extent_px16`).
    #[inline(always)]
    pub const fn global_end_px16(&self) -> Px16Sum {
        self.global_offset_px16.saturating_add(self.extent_px16)
    }

    /// Number of placed child items emitted by this sliver (`0` for `Box` / `StickyHeader`).
    #[inline(always)]
    pub const fn item_count(&self) -> usize {
        self.item_range_end.saturating_sub(self.item_range_start)
    }
}

/// Child item placement inside a sliver carrying both sliver-local and global coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliverPlacedItem {
    /// Owning sliver index.
    pub sliver_index: usize,
    /// Owning sliver identity key.
    pub sliver_key: ItemKey,
    /// Placement in sliver-local coordinates.
    pub local: PlacedItem,
    /// Logical main-axis start offset in the global scroll timeline.
    pub global_main_offset_px16: Px16Sum,
}

impl SliverPlacedItem {
    /// Global logical main-axis end offset (`global_main_offset_px16 + local.main_size_px16`).
    #[inline(always)]
    pub const fn global_main_end_px16(&self) -> Px16Sum {
        self.global_main_offset_px16
            .saturating_add_px16(self.local.main_size_px16)
    }
}

/// Active pinned sticky header placement inside the global sliver timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliverStickyPlacement {
    /// Index of the sticky header sliver.
    pub sliver_index: usize,
    /// Stable identity key of the sticky header sliver.
    pub sliver_key: ItemKey,
    /// Unpinned natural global offset of this sticky header.
    pub natural_offset_px16: Px16Sum,
    /// Effective pinned global offset after stacking and push-out collision.
    pub pinned_offset_px16: Px16Sum,
    /// Header extent along the main axis.
    pub extent_px16: Px16,
    /// Push-out displacement (`>= 0`) caused by an approaching section boundary or header.
    pub pushed_by_px16: Px16,
    /// Viewport-relative translate offset (`pinned_offset_px16 - scroll_offset_px16`).
    pub translate_offset_px16: i64,
    /// Whether this header is actively pinned.
    pub is_pinned: bool,
    /// Configured nesting level (`0` = outermost section header).
    pub level: u8,
    /// Zero-based active stack depth (`0` = closest to viewport start edge).
    pub stack_depth: u16,
}

/// Reusable scratch and output buffers for zero-allocation [`super::SliverCoordinator::compute_slice`].
#[derive(Clone, Debug, Default)]
pub struct SliverSliceBuffers {
    /// Active slivers intersecting the overscanned global viewport.
    pub active_slivers: Vec<ActiveSliver>,
    /// Placed items from all active list/grid/masonry/custom slivers in global order.
    pub items: Vec<SliverPlacedItem>,
    /// Active pinned sticky header slivers with push/stack offsets.
    pub sticky_headers: Vec<SliverStickyPlacement>,
    /// Internal reusable scratch buffer for child `VirtualLayout::compute_visible` calls.
    pub(crate) scratch_placed: Vec<PlacedItem>,
}

impl SliverSliceBuffers {
    /// Pre-allocates all buffers for zero-allocation steady-state frames.
    pub fn with_capacity(
        active_slivers: usize,
        items: usize,
        sticky_headers: usize,
    ) -> Self {
        Self {
            active_slivers: Vec::with_capacity(active_slivers),
            items: Vec::with_capacity(items),
            sticky_headers: Vec::with_capacity(sticky_headers),
            scratch_placed: Vec::with_capacity(items),
        }
    }

    /// Clears all output vectors while preserving heap capacities.
    #[inline]
    pub fn clear(&mut self) {
        self.active_slivers.clear();
        self.items.clear();
        self.sticky_headers.clear();
        self.scratch_placed.clear();
    }
}

/// Conserved summary returned by [`super::SliverCoordinator::compute_slice`].
///
/// Guarantees exact `u64` conservation:
/// `leading_spacer_px16.raw() + rendered_extent_px16.raw() + trailing_spacer_px16.raw() == total_extent_px16.raw()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliverSlice {
    /// Inclusive index of the first active sliver (`0` when none active).
    pub first_sliver: usize,
    /// Exclusive index after the last active sliver (`0` when none active).
    pub end_sliver: usize,
    /// Leading spacer before `first_sliver` (includes `padding_start`).
    pub leading_spacer_px16: Px16Sum,
    /// Exact extent spanned from the start of `first_sliver` through the end of `end_sliver - 1`.
    pub rendered_extent_px16: Px16Sum,
    /// Trailing spacer after `end_sliver - 1` (includes `padding_end`).
    pub trailing_spacer_px16: Px16Sum,
    /// Total scrollable extent across all slivers, gaps, and padding.
    pub total_extent_px16: Px16Sum,
}

impl SliverSlice {
    /// Returns `true` when exact fixed-point conservation holds.
    #[inline(always)]
    pub const fn is_conserved(&self) -> bool {
        self.leading_spacer_px16
            .raw()
            .saturating_add(self.rendered_extent_px16.raw())
            .saturating_add(self.trailing_spacer_px16.raw())
            == self.total_extent_px16.raw()
    }
}

/// Key-based MVCP anchor snapshot across heterogeneous slivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliverAnchorSnapshot {
    /// Stable identity key of the anchored sliver.
    pub sliver_key: ItemKey,
    /// Last known sliver index hint for O(1) resolution when unshifted.
    pub last_sliver_index: usize,
    /// Anchored child item `(item_key, last_item_index)` when anchored inside an item-bearing
    /// sliver, or `None` when anchored to a `Box` / `StickyHeader` sliver directly.
    pub item_anchor: Option<(ItemKey, usize)>,
    /// Signed distance `target_edge - scroll_offset` in `px16`.
    pub edge_offset_px16: i64,
    /// `false` = anchored to start edge; `true` = anchored to end edge.
    pub anchor_end_edge: bool,
}

/// Per-sliver [`ItemCatalog`] provider queried during [`super::SliverCoordinator::compute_slice`].
pub trait SliverCatalogProvider {
    /// Returns the [`ItemCatalog`] for `sliver_index`, or `None` to fall back to [`crate::IndexCatalog`].
    fn catalog_for(&self, sliver_index: usize) -> Option<&dyn ItemCatalog>;
}

/// Zero-allocation default provider falling back to [`crate::IndexCatalog`] for every sliver.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultSliverCatalogs;

impl SliverCatalogProvider for DefaultSliverCatalogs {
    #[inline(always)]
    fn catalog_for(&self, _sliver_index: usize) -> Option<&dyn ItemCatalog> {
        None
    }
}

impl SliverCatalogProvider for [Option<&dyn ItemCatalog>] {
    #[inline]
    fn catalog_for(&self, sliver_index: usize) -> Option<&dyn ItemCatalog> {
        self.get(sliver_index).copied().flatten()
    }
}
