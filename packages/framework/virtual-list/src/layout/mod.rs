//! Pluggable virtual layout trait and shared geometric types.

pub mod grid;
pub mod grid2d;
pub mod linear;
pub mod masonry;

pub use grid::{GridColumns, GridLayout, GridLayoutConfig, ItemSpanProvider};
pub use grid2d::{
    AxisSlice, CellCoord, CellPin, Grid2DConfig, Grid2DLayout, Grid2DWindow, PlacedCell,
    Viewport2D, VisibleWindow2D,
};
pub use linear::{LinearLayout, LinearLayoutConfig};
pub use masonry::{MasonryItemRect, MasonryLayout, MasonryLayoutConfig, MasonryPlacement};

use crate::estimator::{ItemKey, ItemType};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

/// Primary scroll axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Items progress top-to-bottom.
    #[default]
    Vertical,
    /// Items progress inline (left-to-right in LTR, right-to-left in RTL).
    Horizontal,
}

impl Axis {
    /// Stable integer discriminant for [`crate::LayoutSignature`].
    #[inline(always)]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Vertical => 0,
            Self::Horizontal => 1,
        }
    }
}

/// Inline layout direction (relevant for horizontal lists and multi-column grids).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InlineDirection {
    /// Left-to-right.
    #[default]
    Ltr,
    /// Right-to-left.
    Rtl,
}

/// Host rendering strategy for placing visible items inside the scroll container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PositioningMode {
    /// Leading spacer + in-flow rendered items + trailing spacer (default).
    #[default]
    FlowSpacers,
    /// Single container sized to `total_extent` with each item positioned at `(main, cross)`.
    PositionedCanvas,
}

/// Target alignment when scrolling to a specific item index (unified with [`nativeview_abi::reveal::RevealAlign`]).
pub use nativeview_abi::reveal::RevealAlign as ScrollAlign;

/// Keyboard / focus navigation intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavDirection {
    /// Move focus upward.
    Up,
    /// Move focus downward.
    Down,
    /// Move focus left.
    Left,
    /// Move focus right.
    Right,
    /// Jump backward by one viewport.
    PageUp,
    /// Jump forward by one viewport.
    PageDown,
    /// Jump to the first item.
    Home,
    /// Jump to the last item.
    End,
}

/// Read-only item identity and archetype provider queried during layout without allocations.
pub trait ItemCatalog {
    /// Total number of items.
    fn len(&self) -> usize;

    /// Returns `true` if the catalog has zero items.
    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Stable [`ItemKey`] for `index`.
    fn key(&self, index: usize) -> ItemKey;

    /// [`ItemType`] archetype for `index`.
    #[inline]
    fn item_type(&self, _index: usize) -> ItemType {
        ItemType::DEFAULT
    }
}

/// Lightweight zero-allocation catalog using `ItemKey(index as u64)` and [`ItemType::DEFAULT`].
#[derive(Clone, Copy, Debug, Default)]
pub struct IndexCatalog {
    len: usize,
}

impl IndexCatalog {
    /// Creates an index-keyed catalog of `len` items.
    #[inline(always)]
    pub const fn new(len: usize) -> Self {
        Self { len }
    }
}

impl ItemCatalog for IndexCatalog {
    #[inline(always)]
    fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    fn key(&self, index: usize) -> ItemKey {
        ItemKey(index as u64)
    }
}

/// Slice-backed catalog of `(ItemKey, ItemType)` pairs.
#[derive(Clone, Copy, Debug)]
pub struct SliceCatalog<'a> {
    items: &'a [(ItemKey, ItemType)],
}

impl<'a> SliceCatalog<'a> {
    /// Wraps a slice of `(ItemKey, ItemType)` pairs.
    #[inline(always)]
    pub const fn new(items: &'a [(ItemKey, ItemType)]) -> Self {
        Self { items }
    }
}

impl ItemCatalog for SliceCatalog<'_> {
    #[inline(always)]
    fn len(&self) -> usize {
        self.items.len()
    }

    #[inline(always)]
    fn key(&self, index: usize) -> ItemKey {
        self.items.get(index).map_or(ItemKey(index as u64), |p| p.0)
    }

    #[inline(always)]
    fn item_type(&self, index: usize) -> ItemType {
        self.items.get(index).map_or(ItemType::DEFAULT, |p| p.1)
    }
}

/// Viewport and overscan geometry passed to [`VirtualLayout::compute_visible`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewportGeometry {
    /// Logical scroll offset from content start in `px16`.
    pub scroll_offset_px16: Px16Sum,
    /// Viewport length along the scroll axis.
    pub viewport_main_px16: Px16,
    /// Viewport length along the cross axis.
    pub viewport_cross_px16: Px16,
    /// Draw-ahead margin before the viewport start edge.
    pub overscan_before_px16: Px16,
    /// Draw-ahead margin after the viewport end edge.
    pub overscan_after_px16: Px16,
}

impl ViewportGeometry {
    /// Constructs a [`ViewportGeometry`].
    #[inline(always)]
    pub const fn new(
        scroll_offset_px16: Px16Sum,
        viewport_main_px16: Px16,
        viewport_cross_px16: Px16,
        overscan_before_px16: Px16,
        overscan_after_px16: Px16,
    ) -> Self {
        Self {
            scroll_offset_px16,
            viewport_main_px16,
            viewport_cross_px16,
            overscan_before_px16,
            overscan_after_px16,
        }
    }
}

/// Computed geometric placement of a single visible item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlacedItem {
    /// Logical item index in `0..len`.
    pub index: usize,
    /// Stable item identity key.
    pub key: ItemKey,
    /// Item archetype tag.
    pub item_type: ItemType,
    /// Logical main-axis start offset from content start.
    pub main_offset_px16: Px16Sum,
    /// Cross-axis start offset.
    pub cross_offset_px16: Px16,
    /// Main-axis extent of this item.
    pub main_size_px16: Px16,
    /// Cross-axis extent of this item.
    pub cross_size_px16: Px16,
    /// Whether this item's main-axis size comes from a recorded measurement.
    pub measured: bool,
}

impl PlacedItem {
    /// Logical end offset (`main_offset_px16 + main_size_px16`).
    #[inline(always)]
    pub const fn main_end_px16(&self) -> Px16Sum {
        self.main_offset_px16
            .saturating_add_px16(self.main_size_px16)
    }

    /// Physical main-axis coordinate for [`PositioningMode::PositionedCanvas`] hosts.
    ///
    /// For [`Axis::Horizontal`] with [`InlineDirection::Rtl`], mirrors the logical offset inside
    /// `total_extent_px16` so index `0` sits at the right edge.
    #[inline(always)]
    pub const fn visual_main_offset(
        &self,
        total_extent_px16: Px16Sum,
        axis: Axis,
        direction: InlineDirection,
    ) -> Px16Sum {
        match (axis, direction) {
            (Axis::Horizontal, InlineDirection::Rtl) => total_extent_px16
                .saturating_sub(self.main_offset_px16)
                .saturating_sub_px16(self.main_size_px16),
            _ => self.main_offset_px16,
        }
    }
}

/// Summary of the visible slice returned by [`VirtualLayout::compute_visible`].
///
/// Guarantees exact `u64` conservation:
/// `leading_spacer_px16.raw() + rendered_extent_px16.raw() + trailing_spacer_px16.raw() == total_extent_px16.raw()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisibleWindow {
    /// Inclusive start index of placed items (`0` when none placed).
    pub start_index: usize,
    /// Exclusive end index of placed items (`0` when none placed).
    pub end_index: usize,
    /// Space before the first placed item (includes `padding_start`).
    pub leading_spacer_px16: Px16Sum,
    /// Exact extent spanned from the start of `start_index` to the end of `end_index - 1`.
    pub rendered_extent_px16: Px16Sum,
    /// Space after the last placed item (includes `padding_end`).
    pub trailing_spacer_px16: Px16Sum,
    /// Total scrollable content extent along the main axis.
    pub total_extent_px16: Px16Sum,
    /// Positioning mode configured on the layout.
    pub positioning: PositioningMode,
}

impl VisibleWindow {
    /// Returns `true` if exact fixed-point conservation holds.
    #[inline(always)]
    pub const fn is_conserved(&self) -> bool {
        extent_is_conserved(
            self.leading_spacer_px16,
            self.rendered_extent_px16,
            self.trailing_spacer_px16,
            self.total_extent_px16,
        )
    }
}

/// Checks exact `u64` fixed-point conservation:
/// `leading + rendered + trailing == total`.
#[inline(always)]
pub(crate) const fn extent_is_conserved(
    leading: Px16Sum,
    rendered: Px16Sum,
    trailing: Px16Sum,
    total: Px16Sum,
) -> bool {
    leading
        .raw()
        .saturating_add(rendered.raw())
        .saturating_add(trailing.raw())
        == total.raw()
}

/// Pluggable layout strategy for virtualized lists, grids, masonry, and custom containers.
pub trait VirtualLayout {
    /// Primary scroll axis.
    fn axis(&self) -> Axis;

    /// Inline direction (`Ltr` or `Rtl`).
    fn direction(&self) -> InlineDirection;

    /// Host placement mode (`FlowSpacers` or `PositionedCanvas`).
    fn positioning(&self) -> PositioningMode;

    /// Total main-axis content extent including gaps and padding.
    fn total_extent(&self, sizes: &SizeModel) -> Px16Sum;

    /// Computes the exact frame of a single item `index`, or `None` if out of bounds.
    fn item_frame(
        &self,
        index: usize,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport_cross_px16: Px16,
    ) -> Option<PlacedItem>;

    /// Where the item at `index` starts along the main axis, or `None` if it is out of bounds. A search asks for many
    /// items, so this does not work out the rest of [`Self::item_frame`].
    fn item_start(&self, index: usize, sizes: &SizeModel) -> Option<Px16Sum>;

    /// Populates `out` with all items intersecting the overscanned viewport and returns the
    /// conserved [`VisibleWindow`]. Must perform zero heap allocations when `out` has capacity.
    fn compute_visible(
        &self,
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        viewport: &ViewportGeometry,
        out: &mut Vec<PlacedItem>,
    ) -> VisibleWindow;

    /// Computes the target logical scroll offset to align `index` per `align`.
    fn scroll_target_for_index(
        &self,
        index: usize,
        align: ScrollAlign,
        sizes: &SizeModel,
        viewport_main_px16: Px16,
        current_scroll_px16: Px16Sum,
    ) -> Option<Px16Sum>;

    /// Resolves keyboard/focus navigation from `current_index`, returning the next focused index
    /// or `None` when the direction does not apply or the list is empty.
    fn navigate(
        &self,
        current_index: usize,
        direction: NavDirection,
        sizes: &SizeModel,
        viewport_main_px16: Px16,
    ) -> Option<usize>;

    /// Currently active track/column count (`1` for single-axis linear layouts).
    #[inline]
    fn active_columns(&self) -> usize {
        1
    }

    /// Returns `true` when an incremental background recompute still has dirty items pending.
    #[inline]
    fn is_dirty(&self) -> bool {
        false
    }

    /// Synchronizes internal layout indices with `sizes` after count or estimate resets.
    #[inline]
    fn sync_sizes(&mut self, _sizes: &SizeModel) {}

    /// Notifies the layout that item `index`'s measured size changed, executing at most
    /// `max_chunk` items of incremental recomputation. Returns `true` when fully clean.
    #[inline]
    fn on_item_measured(&mut self, _index: usize, _sizes: &SizeModel, _max_chunk: usize) -> bool {
        true
    }

    /// Marks item `index` as having a changed measurement without running chunked recomputation
    /// yet (coalesced until [`Self::recompute_chunk`] runs at batch end).
    ///
    /// Layouts with cheap O(log N) per-item updates may update inline; layouts with chunked dirty
    /// recomputation (e.g. [`MasonryLayout`]) record the earliest dirty index in O(1) so a batch of
    /// N measurements runs one chunk recompute instead of N.
    #[inline]
    fn mark_item_measured(&mut self, index: usize, sizes: &SizeModel) {
        let _ = self.on_item_measured(index, sizes, 0);
    }

    /// Advances any pending incremental dirty recomputation by at most `max_chunk` items.
    /// Returns `true` when fully clean.
    #[inline]
    fn recompute_chunk(&mut self, _sizes: &SizeModel, _max_chunk: usize) -> bool {
        true
    }

    /// Updates internal layout indices after `count` items were prepended into `sizes`.
    #[inline]
    fn on_prepend(&mut self, _count: usize, sizes: &SizeModel) {
        self.sync_sizes(sizes);
    }

    /// Updates internal layout indices after `count` items were inserted at `index` in `sizes`.
    #[inline]
    fn on_insert_at(&mut self, _index: usize, _count: usize, sizes: &SizeModel) {
        self.sync_sizes(sizes);
    }

    /// Updates internal layout indices after `count` items were removed at `index` in `sizes`.
    #[inline]
    fn on_remove_at(&mut self, _index: usize, _count: usize, sizes: &SizeModel) {
        self.sync_sizes(sizes);
    }

    /// Handles a cross-axis viewport resize (e.g. responsive `AutoFit` columns).
    ///
    /// Returns `(columns_changed, optional_preserved_scroll_px16)`.
    #[inline]
    fn on_cross_axis_resize(
        &mut self,
        _new_cross_px16: Px16,
        _sizes: &SizeModel,
        _anchor_index: Option<usize>,
        _anchor_edge_offset_px16: i64,
        _viewport_main_px16: Px16,
    ) -> (bool, Option<Px16Sum>) {
        (false, None)
    }

    /// Sets a per-item column span when supported by multi-column layouts.
    #[inline]
    fn set_item_span(&mut self, _index: usize, _span: usize, _sizes: &SizeModel) {}

    /// Populates per-item column spans from `provider` when supported by multi-column layouts.
    #[inline]
    fn set_spans_from_provider(&mut self, _provider: &dyn ItemSpanProvider, _sizes: &SizeModel) {}

    /// Clears custom per-item column spans when supported by multi-column layouts.
    #[inline]
    fn clear_spans(&mut self, _sizes: &SizeModel) {}
}

/// Computes a clamped target scroll offset aligning `[range_start, range_start + range_size)`
/// within `viewport_main_px16` and `[0, total_extent - viewport_main]`.
///
/// `room` is the padding before the first and after the last item. Whoever scrolls to one of these sees it as well, as far
/// as the item leaves space for it. Without that, a list would stop just before its end.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn align_range_target(
    range_start: Px16Sum,
    range_size: Px16,
    align: ScrollAlign,
    viewport_main_px16: Px16,
    current_scroll_px16: Px16Sum,
    total_extent_px16: Px16Sum,
    room: (Px16, Px16),
) -> Px16Sum {
    let max_scroll = total_extent_px16.saturating_sub_px16(viewport_main_px16);
    let range_end = range_start.saturating_add_px16(range_size);
    let vp_end = current_scroll_px16.saturating_add_px16(viewport_main_px16);
    let spare = Px16Sum::from_px16(viewport_main_px16).saturating_sub_px16(range_size);
    let is_first = range_start <= Px16Sum::from_px16(room.0);
    let before = if is_first { range_start.min(spare) } else { Px16Sum::ZERO };
    let is_last = range_end.saturating_add_px16(room.1) >= total_extent_px16;
    let after = if is_last { spare.saturating_sub(before).min(Px16Sum::from_px16(room.1)) } else { Px16Sum::ZERO };
    let (start, end) = (range_start.saturating_sub(before), range_end.saturating_add(after));

    let raw_target = match align {
        ScrollAlign::Start => start,
        ScrollAlign::End => end.saturating_sub_px16(viewport_main_px16),
        ScrollAlign::Center => {
            let half_item = Px16Sum(u64::from(range_size.raw()) / 2);
            let half_vp = Px16Sum(u64::from(viewport_main_px16.raw()) / 2);
            range_start
                .saturating_add(half_item)
                .saturating_sub(half_vp)
        }
        ScrollAlign::Nearest => {
            if start >= current_scroll_px16 && end <= vp_end {
                current_scroll_px16
            } else if start < current_scroll_px16 || range_size >= viewport_main_px16 {
                start
            } else {
                end.saturating_sub_px16(viewport_main_px16)
            }
        }
    };

    raw_target.min(max_scroll)
}

/// Computes `(cross_offset_px16, cross_size_px16)` for an item spanning
/// `[col_start .. col_start + col_span)` inside `columns` equal-width tracks.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn track_cross_rect(
    col_start: usize,
    col_span: usize,
    columns: usize,
    viewport_cross_px16: Px16,
    cross_gap_px16: Px16,
    pad_start_px16: Px16,
    pad_end_px16: Px16,
    axis: Axis,
    direction: InlineDirection,
) -> (Px16, Px16) {
    let cols = columns.max(1);
    let span = col_span.clamp(1, cols);
    let start = col_start.min(cols - span);

    let avail = viewport_cross_px16
        .saturating_sub(pad_start_px16)
        .saturating_sub(pad_end_px16);
    let total_gaps = ((cols - 1) as u64).saturating_mul(u64::from(cross_gap_px16.raw()));
    let tracks_raw = u64::from(avail.raw()).saturating_sub(total_gaps);
    let col_w_raw = tracks_raw / (cols as u64);
    let gap_raw = u64::from(cross_gap_px16.raw());
    let stride_raw = col_w_raw.saturating_add(gap_raw);

    let size_raw = (span as u64)
        .saturating_mul(col_w_raw)
        .saturating_add(((span - 1) as u64).saturating_mul(gap_raw));

    let (visual_col, leading_pad) = match (axis, direction) {
        (Axis::Vertical, InlineDirection::Rtl) => (cols - (start + span), pad_end_px16),
        _ => (start, pad_start_px16),
    };

    let offset_raw = u64::from(leading_pad.raw())
        .saturating_add((visual_col as u64).saturating_mul(stride_raw));

    (
        Px16Sum(offset_raw).saturating_to_px16(),
        Px16Sum(size_raw).saturating_to_px16(),
    )
}

/// Resolves the active column count for `viewport_cross_px16` after subtracting cross-axis
/// padding and accounting for `cross_gap_px16`.
#[inline]
pub(crate) fn resolve_column_count(
    columns: GridColumns,
    viewport_cross_px16: Px16,
    cross_padding_start_px16: Px16,
    cross_padding_end_px16: Px16,
    cross_gap_px16: Px16,
) -> usize {
    let avail = viewport_cross_px16
        .saturating_sub(cross_padding_start_px16)
        .saturating_sub(cross_padding_end_px16);
    columns.columns_for_width(avail, cross_gap_px16)
}

/// Internal contract shared by multi-column virtual layouts (`GridLayout`, `MasonryLayout`) for
/// initial column synchronization and anchor-preserving cross-axis resizes.
pub(crate) trait MultiColumnSync {
    fn active_columns_val(&self) -> usize;
    fn set_active_columns_val(&mut self, cols: usize);
    fn resolve_columns_for(&self, viewport_cross_px16: Px16) -> usize;
    fn sync_to_sizes(&mut self, sizes: &SizeModel);
    fn set_columns_for_viewport(&mut self, viewport_cross_px16: Px16, sizes: &SizeModel) -> bool;
    fn resize_cross_axis_anchored(
        &mut self,
        new_cross_px16: Px16,
        sizes: &SizeModel,
        anchor_index: usize,
        anchor_edge_offset_px16: i64,
        viewport_main_px16: Px16,
    ) -> Option<Px16Sum>;
}

/// Synchronizes a freshly constructed multi-column layout with `sizes` and `viewport_cross_px16`.
#[inline]
pub(crate) fn init_synced_multi_column<L: MultiColumnSync>(
    mut layout: L,
    sizes: &SizeModel,
    viewport_cross_px16: Px16,
) -> L {
    let cols = layout.resolve_columns_for(viewport_cross_px16);
    layout.set_active_columns_val(cols);
    layout.sync_to_sizes(sizes);
    layout
}

/// Shared [`VirtualLayout::on_cross_axis_resize`] dispatch for multi-column layouts.
#[inline]
pub(crate) fn handle_multi_column_cross_resize<L: MultiColumnSync>(
    layout: &mut L,
    new_cross_px16: Px16,
    sizes: &SizeModel,
    anchor_index: Option<usize>,
    anchor_edge_offset_px16: i64,
    viewport_main_px16: Px16,
) -> (bool, Option<Px16Sum>) {
    let prev_cols = layout.active_columns_val();
    match anchor_index {
        Some(idx) => {
            let preserved = layout.resize_cross_axis_anchored(
                new_cross_px16,
                sizes,
                idx,
                anchor_edge_offset_px16,
                viewport_main_px16,
            );
            (
                layout.active_columns_val() != prev_cols || preserved.is_some(),
                preserved,
            )
        }
        None => {
            let changed = layout.set_columns_for_viewport(new_cross_px16, sizes);
            (changed, None)
        }
    }
}
