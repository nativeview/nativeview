//! Compact `Copy + Send + Sync` scratch structures and reusable arena (`SubgridScratch`) for
//! CSS Grid Level 2 subgrid layout with zero heap allocations on warm steady-state relayout.

use core::ops::Range;

use taffy::geometry::{AbstractAxis, Line, Point, Rect, Size};
use taffy::style::{
    AlignItemsKeyword, AlignSelf, BoxSizing, LengthPercentage, MaxTrackSizingFunction,
    MinTrackSizingFunction, Overflow,
};
use taffy::tree::NodeId;

pub(super) use super::compact::{
    AxisExt, BothAxes, MAX_GRID_TRACKS, MAX_OZ_LINE, MIN_OZ_LINE, OzPlacement, SendCompact,
    placement_indefinite_span, placement_is_definite, placement_resolve_definite,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum TrackKind {
    Track,
    Gutter,
}

/// Internal sizing record for a single grid track or gutter inside [`SubgridScratch`].
#[derive(Copy, Clone, Debug)]
pub(super) struct SubTrack {
    pub(super) kind: TrackKind,
    pub(super) is_collapsed: bool,
    pub(super) min_raw: SendCompact,
    pub(super) max_raw: SendCompact,
    pub(super) offset: f32,
    pub(super) base_size: f32,
    pub(super) growth_limit: f32,
    pub(super) content_alignment_adjustment: f32,
    pub(super) item_incurred_increase: f32,
    pub(super) base_size_planned_increase: f32,
    pub(super) growth_limit_planned_increase: f32,
    pub(super) infinitely_growable: bool,
    pub(super) fit_content_limit: f32,
}

impl SubTrack {
    #[inline]
    pub(super) fn track(min_fn: MinTrackSizingFunction, max_fn: MaxTrackSizingFunction) -> Self {
        Self {
            kind: TrackKind::Track,
            is_collapsed: false,
            min_raw: SendCompact::from_min_track(min_fn),
            max_raw: SendCompact::from_max_track(max_fn),
            offset: 0.0,
            base_size: 0.0,
            growth_limit: 0.0,
            content_alignment_adjustment: 0.0,
            item_incurred_increase: 0.0,
            base_size_planned_increase: 0.0,
            growth_limit_planned_increase: 0.0,
            infinitely_growable: false,
            fit_content_limit: f32::INFINITY,
        }
    }

    #[inline]
    pub(super) fn gutter(size: LengthPercentage) -> Self {
        let raw = SendCompact::from_lp(size);
        Self {
            kind: TrackKind::Gutter,
            is_collapsed: false,
            min_raw: raw,
            max_raw: raw,
            offset: 0.0,
            base_size: 0.0,
            growth_limit: 0.0,
            content_alignment_adjustment: 0.0,
            item_incurred_increase: 0.0,
            base_size_planned_increase: 0.0,
            growth_limit_planned_increase: 0.0,
            infinitely_growable: false,
            fit_content_limit: f32::INFINITY,
        }
    }

    #[inline(always)]
    pub(super) fn min_fn(&self) -> MinTrackSizingFunction {
        self.min_raw.to_min_track()
    }

    #[inline(always)]
    pub(super) fn max_fn(&self) -> MaxTrackSizingFunction {
        self.max_raw.to_max_track()
    }

    #[inline]
    pub(super) fn collapse(&mut self) {
        self.is_collapsed = true;
        self.min_raw = SendCompact::ZERO;
        self.max_raw = SendCompact::ZERO;
        self.fit_content_limit = f32::INFINITY;
    }

    #[inline(always)]
    pub(super) fn is_flexible(&self) -> bool {
        self.max_fn().is_fr()
    }

    #[inline(always)]
    pub(super) fn uses_percentage(&self) -> bool {
        self.min_fn().uses_percentage() || self.max_fn().uses_percentage()
    }

    #[inline(always)]
    pub(super) fn has_intrinsic_sizing_function(&self) -> bool {
        self.min_fn().is_intrinsic() || self.max_fn().is_intrinsic()
    }

    #[inline(always)]
    pub(super) fn fit_content_limited_growth_limit(&self) -> f32 {
        self.growth_limit.min(self.fit_content_limit)
    }

    #[inline(always)]
    pub(super) fn flex_factor(&self) -> f32 {
        match self.max_raw {
            SendCompact::Fr(v) => v,
            _ => 0.0,
        }
    }
}

/// Explicit and implicit track counts along one axis.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TrackCounts {
    pub(super) negative_implicit: u16,
    pub(super) explicit: u16,
    pub(super) positive_implicit: u16,
}

impl TrackCounts {
    #[inline(always)]
    pub(super) const fn len(self) -> usize {
        (self.negative_implicit as usize)
            + (self.explicit as usize)
            + (self.positive_implicit as usize)
    }

    #[inline(always)]
    pub(super) const fn implicit_start_line(self) -> i16 {
        -(self.negative_implicit as i16)
    }

    #[inline(always)]
    pub(super) const fn implicit_end_line(self) -> i16 {
        (self.explicit + self.positive_implicit) as i16
    }

    #[inline(always)]
    pub(super) const fn oz_to_track_vec_index(self, oz: i16) -> usize {
        let shifted = oz + (self.negative_implicit as i16);
        let clamped = if shifted < 0 { 0 } else { shifted as usize };
        let max_idx = self.len() * 2;
        let idx = clamped * 2;
        if idx > max_idx { max_idx } else { idx }
    }
}

/// Unresolved OriginZero placement pair for one item before auto-placement runs.
#[derive(Copy, Clone, Debug)]
pub(super) struct SubPlacement {
    pub(super) col: Line<OzPlacement>,
    pub(super) row: Line<OzPlacement>,
}

/// Cached known_dimensions entry on a [`SubGridItem`].
#[derive(Copy, Clone, Debug)]
pub(super) struct KnownDimsCache {
    pub(super) grid_area_size: Size<Option<f32>>,
    pub(super) known_dimensions: Size<Option<f32>>,
}

/// A direct grid item, hoisted subgrid descendant, or synthetic subgrid MBP floor item.
#[derive(Copy, Clone, Debug)]
pub(super) struct SubGridItem {
    pub(super) node: Option<NodeId>,
    pub(super) subgrid_idx: Option<u32>,
    pub(super) col_oz: Line<i16>,
    pub(super) row_oz: Line<i16>,
    pub(super) col_idx: Line<u16>,
    pub(super) row_idx: Line<u16>,
    pub(super) extra_margin: Rect<f32>,
    pub(super) known_other_axis_size: Option<f32>,
    pub(super) min_floor: f32,
    pub(super) is_replaced: bool,
    pub(super) overflow: Point<Overflow>,
    pub(super) box_sizing: BoxSizing,
    pub(super) size: Size<SendCompact>,
    pub(super) min_size: Size<SendCompact>,
    pub(super) max_size: Size<SendCompact>,
    pub(super) aspect_ratio: Option<f32>,
    pub(super) padding: Rect<SendCompact>,
    pub(super) border: Rect<SendCompact>,
    pub(super) margin: Rect<SendCompact>,
    pub(super) align_self: AlignSelf,
    pub(super) justify_self: AlignSelf,
    pub(super) crosses_flexible_col: bool,
    pub(super) crosses_flexible_row: bool,
    pub(super) crosses_intrinsic_col: bool,
    pub(super) crosses_intrinsic_row: bool,
    pub(super) grid_area_size_cache: Option<Size<Option<f32>>>,
    pub(super) known_dimensions_cache: Option<KnownDimsCache>,
    pub(super) min_content_cache: Size<Option<f32>>,
    pub(super) max_content_cache: Size<Option<f32>>,
    pub(super) minimum_cache: Size<Option<f32>>,
    pub(super) baseline_shim: f32,
}

impl SubGridItem {
    #[inline]
    pub(super) fn synthetic_floor(
        col_oz: Line<i16>,
        row_oz: Line<i16>,
        col_idx: Line<u16>,
        row_idx: Line<u16>,
        floor: f32,
    ) -> Self {
        let auto_sz = Size {
            width: SendCompact::Auto,
            height: SendCompact::Auto,
        };
        let zero_rect = Rect {
            left: SendCompact::ZERO,
            right: SendCompact::ZERO,
            top: SendCompact::ZERO,
            bottom: SendCompact::ZERO,
        };
        Self {
            node: None,
            subgrid_idx: None,
            col_oz,
            row_oz,
            col_idx,
            row_idx,
            extra_margin: Rect::zero(),
            known_other_axis_size: None,
            min_floor: floor.max(0.0),
            is_replaced: false,
            overflow: Point {
                x: Overflow::Visible,
                y: Overflow::Visible,
            },
            box_sizing: BoxSizing::BorderBox,
            size: auto_sz,
            min_size: auto_sz,
            max_size: auto_sz,
            aspect_ratio: None,
            padding: zero_rect,
            border: zero_rect,
            margin: zero_rect,
            align_self: AlignSelf::NORMAL,
            justify_self: AlignSelf::NORMAL,
            crosses_flexible_col: false,
            crosses_flexible_row: false,
            crosses_intrinsic_col: false,
            crosses_intrinsic_row: false,
            grid_area_size_cache: None,
            known_dimensions_cache: None,
            min_content_cache: Size::NONE,
            max_content_cache: Size::NONE,
            minimum_cache: Size::NONE,
            baseline_shim: 0.0,
        }
    }

    #[inline(always)]
    pub(super) fn placement_oz(&self, axis: AbstractAxis) -> Line<i16> {
        match axis {
            AbstractAxis::Inline => self.col_oz,
            AbstractAxis::Block => self.row_oz,
        }
    }

    #[inline(always)]
    pub(super) fn span(&self, axis: AbstractAxis) -> u16 {
        let p = self.placement_oz(axis);
        (p.end - p.start).max(0) as u16
    }

    #[inline(always)]
    pub(super) fn placement_idx(&self, axis: AbstractAxis) -> Line<u16> {
        match axis {
            AbstractAxis::Inline => self.col_idx,
            AbstractAxis::Block => self.row_idx,
        }
    }

    #[inline(always)]
    pub(super) fn track_range_excluding_lines(&self, axis: AbstractAxis) -> Range<usize> {
        let idx = self.placement_idx(axis);
        (idx.start as usize + 1)..(idx.end as usize)
    }

    #[inline(always)]
    pub(super) fn crosses_flexible(&self, axis: AbstractAxis) -> bool {
        match axis {
            AbstractAxis::Inline => self.crosses_flexible_col,
            AbstractAxis::Block => self.crosses_flexible_row,
        }
    }

    #[inline(always)]
    pub(super) fn crosses_intrinsic(&self, axis: AbstractAxis) -> bool {
        match axis {
            AbstractAxis::Inline => self.crosses_intrinsic_col,
            AbstractAxis::Block => self.crosses_intrinsic_row,
        }
    }

    #[inline(always)]
    pub(super) fn extra_margin_sum(&self, axis: AbstractAxis) -> f32 {
        match axis {
            AbstractAxis::Inline => self.extra_margin.left + self.extra_margin.right,
            AbstractAxis::Block => self.extra_margin.top + self.extra_margin.bottom,
        }
    }

    #[inline(always)]
    pub(super) fn is_stretch_aligned(&self, alignment: AlignSelf) -> bool {
        match alignment.keyword {
            AlignItemsKeyword::Stretch => true,
            AlignItemsKeyword::Normal => !self.is_replaced,
            _ => false,
        }
    }

    #[inline(always)]
    pub(super) fn clear_intrinsic_caches(&mut self, axis: AbstractAxis) {
        self.grid_area_size_cache = None;
        self.min_content_cache.axis_set(axis, None);
        self.max_content_cache.axis_set(axis, None);
        self.minimum_cache.axis_set(axis, None);
    }
}

/// Metadata for a subgrid container participating in an outer grid's track sizing and placement.
#[derive(Copy, Clone, Debug)]
pub(super) struct SubgridNode {
    pub(super) node: NodeId,
    pub(super) subgrid_cols: bool,
    pub(super) subgrid_rows: bool,
    /// Inline direction of the grid owning this subgrid's adopted column tracks (`true` = RTL).
    pub(super) col_owner_rtl: bool,
    pub(super) root_col_oz: Line<i16>,
    pub(super) root_row_oz: Line<i16>,
    pub(super) adopted_col_count: u16,
    pub(super) adopted_row_count: u16,
    pub(super) effective_gap: Size<f32>,
    pub(super) half_gap_diff: Size<f32>,
    pub(super) outer_start_inset: Size<f32>,
    pub(super) outer_end_inset: Size<f32>,
    pub(super) own_mbp_start: Size<f32>,
    pub(super) own_mbp_end: Size<f32>,
    pub(super) children_start: u32,
    pub(super) children_len: u32,
    pub(super) indep_col_start: u32,
    pub(super) indep_col_len: u32,
    pub(super) indep_col_inner_w: f32,
    pub(super) indep_col_auto_rep: u16,
    /// Optional explicit track slice of the column owner (non-empty for orthogonal nested
    /// column-subgrids adopting an ancestor row-subgrid's independent columns).
    pub(super) col_owner_tracks_start: u32,
    pub(super) col_owner_tracks_len: u32,
    pub(super) indep_col_counts: TrackCounts,
    pub(super) indep_row_counts: TrackCounts,
    pub(super) children_placed: bool,
}

impl SubgridNode {
    #[inline]
    pub(super) fn children_range(&self) -> Range<usize> {
        let s = self.children_start as usize;
        s..(s + self.children_len as usize)
    }

    #[inline]
    pub(super) fn indep_col_range(&self) -> Range<usize> {
        let s = self.indep_col_start as usize;
        s..(s + self.indep_col_len as usize)
    }

    #[inline]
    pub(super) fn col_owner_tracks_range(&self) -> Option<Range<usize>> {
        (self.col_owner_tracks_len > 0).then(|| {
            let s = self.col_owner_tracks_start as usize;
            s..(s + self.col_owner_tracks_len as usize)
        })
    }
}

/// Resolved single-axis track frame (index-based, `Copy`, zero borrows) used for positioning
/// in-flow items and resolving out-of-flow (`position: absolute | fixed`) static-position areas.
#[derive(Copy, Clone)]
pub(super) struct AxisTrackFrame {
    pub(super) tracks_start: u32,
    pub(super) tracks_len: u32,
    pub(super) counts: TrackCounts,
    pub(super) is_subgridded: bool,
    pub(super) root_oz_start: i16,
    pub(super) adopted_count: u16,
    pub(super) owner_origin: f32,
    pub(super) outer_start_inset: f32,
    pub(super) outer_end_inset: f32,
    pub(super) half_gap_diff: f32,
    pub(super) reversed: bool,
}

impl AxisTrackFrame {
    #[inline]
    pub(super) fn tracks_range(&self) -> Range<usize> {
        let s = self.tracks_start as usize;
        s..(s + self.tracks_len as usize)
    }

    #[inline]
    pub(super) fn root_grid(tracks: Range<usize>, counts: TrackCounts, reversed: bool) -> Self {
        Self {
            tracks_start: tracks.start as u32,
            tracks_len: tracks.len() as u32,
            counts,
            is_subgridded: false,
            root_oz_start: 0,
            adopted_count: 0,
            owner_origin: 0.0,
            outer_start_inset: 0.0,
            outer_end_inset: 0.0,
            half_gap_diff: 0.0,
            reversed,
        }
    }
}

/// Compact placed direct child record of a [`SubgridNode`].
#[derive(Copy, Clone, Debug)]
pub(super) struct SubChildPlacement {
    pub(super) node: NodeId,
    pub(super) local_col: Line<i16>,
    pub(super) local_row: Line<i16>,
    pub(super) subgrid_idx: Option<u32>,
}

/// Saved high-water marks for stack-like recursive slicing of [`SubgridScratch`].
#[derive(Copy, Clone, Debug)]
pub(super) struct ScratchMark {
    pub(super) tracks: usize,
    pub(super) items: usize,
    pub(super) placements: usize,
    pub(super) subgrids: usize,
    pub(super) sub_children: usize,
    pub(super) sort_indices: usize,
}

/// Reusable caller-owned scratch slab for subgrid-aware grid passes (0 heap allocs after warm-up).
#[derive(Default)]
pub(in crate::taffy_store) struct SubgridScratch {
    pub(super) tracks: Vec<SubTrack>,
    pub(super) items: Vec<SubGridItem>,
    pub(super) placements: Vec<SubPlacement>,
    pub(super) subgrids: Vec<SubgridNode>,
    pub(super) sub_children: Vec<SubChildPlacement>,
    pub(super) occupancy: Vec<u8>,
    pub(super) occupancy_scratch: Vec<u8>,
    pub(super) sort_indices: Vec<usize>,
}

impl SubgridScratch {
    #[inline]
    pub(super) fn mark(&self) -> ScratchMark {
        ScratchMark {
            tracks: self.tracks.len(),
            items: self.items.len(),
            placements: self.placements.len(),
            subgrids: self.subgrids.len(),
            sub_children: self.sub_children.len(),
            sort_indices: self.sort_indices.len(),
        }
    }

    #[inline]
    pub(super) fn restore(&mut self, mark: ScratchMark) {
        self.tracks.truncate(mark.tracks);
        self.items.truncate(mark.items);
        self.placements.truncate(mark.placements);
        self.subgrids.truncate(mark.subgrids);
        self.sub_children.truncate(mark.sub_children);
        self.sort_indices.truncate(mark.sort_indices);
        for sg in &mut self.subgrids {
            if sg.children_placed && (sg.children_start as usize) >= mark.sub_children {
                sg.children_placed = false;
                sg.children_start = 0;
                sg.children_len = 0;
            }
            if sg.indep_col_len > 0 && (sg.indep_col_start as usize) >= mark.tracks {
                sg.indep_col_start = 0;
                sg.indep_col_len = 0;
            }
            if sg.col_owner_tracks_len > 0 && (sg.col_owner_tracks_start as usize) >= mark.tracks {
                sg.col_owner_tracks_start = 0;
                sg.col_owner_tracks_len = 0;
            }
        }
        for ch in &mut self.sub_children {
            if let Some(idx) = ch.subgrid_idx
                && (idx as usize) >= mark.subgrids
            {
                ch.subgrid_idx = None;
            }
        }
    }

    #[inline]
    pub(in crate::taffy_store) fn clear(&mut self) {
        self.tracks.clear();
        self.items.clear();
        self.placements.clear();
        self.subgrids.clear();
        self.sub_children.clear();
        self.occupancy.clear();
        self.occupancy_scratch.clear();
        self.sort_indices.clear();
    }

    #[inline]
    pub(in crate::taffy_store) fn reset(&mut self) {
        self.clear();
        self.tracks.shrink_to_fit();
        self.items.shrink_to_fit();
        self.placements.shrink_to_fit();
        self.subgrids.shrink_to_fit();
        self.sub_children.shrink_to_fit();
        self.occupancy.shrink_to_fit();
        self.occupancy_scratch.shrink_to_fit();
        self.sort_indices.shrink_to_fit();
    }
}
