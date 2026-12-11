//! Viewport-banded O(log N) visibility culling for large clipping scroll containers (RN #59246).
//!
//! Shared zero-allocation band classification and binary-search lookup consumed by both
//! `LaidOutScene` (hit-testing and visible-band queries) and `nativeview-compositor` (`SkiaBackend`
//! and other 2D renderers). Non-monotonic layouts (absolute/fixed/sticky/negative-margin overlap,
//! transforms, or escaping descendants) fall back to [`BandAxis::None`] (exact linear scan).

use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;

use super::{ClipScrollIdx, SPATIAL_GRID_THRESHOLD, ScopeIdx, StackingItem, StackingPlan};

/// Minimum item count in a clipping scroll scope before viewport-banded binary search activates.
pub const BAND_CULL_MIN_ITEMS: usize = 32;

/// Monotonic scroll axis of a [`StackingScope`](super::StackingScope)'s ordered item span.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BandAxis {
    /// Non-monotonic, unclipped, transformed, sticky, or small span — scan linearly.
    #[default]
    None = 0,
    /// Vertical top-to-bottom ascending (`y` and `y + height` non-decreasing).
    VerticalAsc = 1,
    /// Horizontal LTR left-to-right ascending (`x` and `x + width` non-decreasing).
    HorizontalAsc = 2,
    /// Horizontal RTL right-to-left descending (`-(x + width)` and `-x` non-decreasing).
    HorizontalDesc = 3,
}

/// Compact 16-byte POD metadata enabling O(log N) viewport-banded culling on one [`StackingScope`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScopeBand {
    /// Active monotonic axis (`BandAxis::None` when ineligible).
    pub axis: BandAxis,
    /// The scroll container's own `ClipScrollNode` index (`ClipScrollIdx::NONE` when ineligible).
    pub child_cs: ClipScrollIdx,
    /// Maximum visual/overflow outset before an item's leading edge along `axis` (`>= 0.0`).
    pub pad_before: f32,
    /// Maximum visual/overflow outset after an item's trailing edge along `axis` (`>= 0.0`).
    pub pad_after: f32,
}

const _: () = assert!(core::mem::size_of::<ScopeBand>() <= 16);

impl ScopeBand {
    /// Sentinel disabling viewport-banded culling for a scope.
    pub const NONE: Self = Self {
        axis: BandAxis::None,
        child_cs: ClipScrollIdx::NONE,
        pad_before: 0.0,
        pad_after: 0.0,
    };

    /// Returns `true` when this scope can be binary-searched along its scroll axis.
    #[inline]
    pub const fn is_active(self) -> bool {
        !matches!(self.axis, BandAxis::None) && self.child_cs.is_some()
    }
}

/// Directional `(before, after)` visual outset pads for one node along `(x, y)` axes:
/// `(pad_left, pad_top, pad_right, pad_bottom)`, each non-negative and finite.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemOutsetPads {
    /// Outward visual extent past the left edge (`x`).
    pub left: f32,
    /// Outward visual extent past the top edge (`y`).
    pub top: f32,
    /// Outward visual extent past the right edge (`x + width`).
    pub right: f32,
    /// Outward visual extent past the bottom edge (`y + height`).
    pub bottom: f32,
}

impl ItemOutsetPads {
    /// Zero outset on all four sides.
    pub const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    /// Uniform outset on all four sides (e.g. `1.0 + outline_outset_px`).
    #[inline]
    pub fn uniform(pad: f32) -> Self {
        let p = if pad.is_finite() && pad > 0.0 { pad } else { 0.0 };
        Self {
            left: p,
            top: p,
            right: p,
            bottom: p,
        }
    }
}

/// Extracted `(start, end)` along `axis` such that both `start` and `end` are non-decreasing for a
/// monotonic sequence of items.
#[inline]
fn axis_interval(axis: BandAxis, r: LayoutRect) -> (f32, f32) {
    match axis {
        BandAxis::VerticalAsc => (r.y, r.y + r.height),
        BandAxis::HorizontalAsc => (r.x, r.x + r.width),
        BandAxis::HorizontalDesc => (-(r.x + r.width), -r.x),
        BandAxis::None => (0.0, 0.0),
    }
}

/// Directional `(pad_before, pad_after)` along `axis` corresponding to `axis_interval`.
#[inline]
fn axis_pads(axis: BandAxis, p: ItemOutsetPads) -> (f32, f32) {
    match axis {
        BandAxis::VerticalAsc => (p.top, p.bottom),
        BandAxis::HorizontalAsc => (p.left, p.right),
        // Negating `x` swaps leading/trailing: `-(x + w + right) = -(x + w) - right`,
        // `-(x - left) = -x + left`.
        BandAxis::HorizontalDesc => (p.right, p.left),
        BandAxis::None => (0.0, 0.0),
    }
}

/// Converts surface-space `clip_rect` and accumulated `child_offset` (including scroll shift) plus
/// symmetric `buffer_px` into unscrolled `(band_lo, band_hi)` along `axis`.
#[inline]
fn clip_band_bounds(
    axis: BandAxis,
    clip_rect: LayoutRect,
    child_offset: (f32, f32),
    buffer_px: f32,
) -> (f32, f32) {
    let buf = if buffer_px.is_finite() && buffer_px > 0.0 {
        buffer_px
    } else {
        0.0
    };
    match axis {
        BandAxis::VerticalAsc => (
            clip_rect.y - child_offset.1 - buf,
            clip_rect.y + clip_rect.height - child_offset.1 + buf,
        ),
        BandAxis::HorizontalAsc => (
            clip_rect.x - child_offset.0 - buf,
            clip_rect.x + clip_rect.width - child_offset.0 + buf,
        ),
        BandAxis::HorizontalDesc => (
            child_offset.0 - (clip_rect.x + clip_rect.width) - buf,
            child_offset.0 - clip_rect.x + buf,
        ),
        BandAxis::None => (f32::NEG_INFINITY, f32::INFINITY),
    }
}

/// Subtree extent computed bottom-up per `StackingScope` for `classify_scope_band` (32 B POD).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScopeExtentScratch {
    pub(super) min_x: f32,
    pub(super) min_y: f32,
    pub(super) max_x: f32,
    pub(super) max_y: f32,
    pub(super) has_bounds: bool,
    pub(super) disqualified: bool,
}

impl Default for ScopeExtentScratch {
    fn default() -> Self {
        Self {
            min_x: f32::INFINITY,
            min_y: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            max_y: f32::NEG_INFINITY,
            has_bounds: false,
            disqualified: false,
        }
    }
}

impl ScopeExtentScratch {
    #[inline]
    fn expand_rect(&mut self, r: LayoutRect, pads: ItemOutsetPads) {
        let x0 = r.x - pads.left;
        let y0 = r.y - pads.top;
        let x1 = r.x + r.width + pads.right;
        let y1 = r.y + r.height + pads.bottom;
        if x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite() {
            self.min_x = self.min_x.min(x0);
            self.min_y = self.min_y.min(y0);
            self.max_x = self.max_x.max(x1);
            self.max_y = self.max_y.max(y1);
            self.has_bounds = true;
        } else {
            self.disqualified = true;
        }
    }

    #[inline]
    fn union_child(&mut self, child: Self) {
        self.disqualified |= child.disqualified;
        if child.has_bounds {
            self.min_x = self.min_x.min(child.min_x);
            self.min_y = self.min_y.min(child.min_y);
            self.max_x = self.max_x.max(child.max_x);
            self.max_y = self.max_y.max(child.max_y);
            self.has_bounds = true;
        }
    }
}

impl StackingPlan {
    /// Returns the precomputed [`ScopeBand`] for `scope` ([`ScopeBand::NONE`] when absent or
    /// ineligible for viewport-banded culling).
    #[inline]
    pub fn scope_band(&self, scope: ScopeIdx) -> ScopeBand {
        self.scope_bands
            .get(scope.index())
            .copied()
            .unwrap_or(ScopeBand::NONE)
    }

    /// Recomputes [`Self::scope_bands`] for every clipping scroll scope in this plan with **0
    /// steady-state heap allocations** once capacity is warm.
    ///
    /// `rect_of` returns each node's unscrolled layout rect; `outset_of` returns per-node outward
    /// visual pads (e.g. outline + outer box-shadow extents; pass `|_| ItemOutsetPads::ZERO` for
    /// hit-testing).
    pub fn build_scope_bands(
        &mut self,
        min_items: usize,
        rect_of: impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: impl Fn(NodeId) -> ItemOutsetPads,
    ) {
        let n_scopes = self.scopes.len();
        self.scope_bands.clear();
        self.scope_bands.resize(n_scopes, ScopeBand::NONE);
        if n_scopes == 0 {
            self.clear_scope_spatial_grids();
            return;
        }

        // Quick scan: if no scope meets either the band or spatial-grid threshold, skip the
        // bottom-up extent pass completely in O(#scopes).
        let mut any_candidate = false;
        for s in 0..n_scopes {
            if self.band_candidate_cs(s, min_items).is_some()
                || self.spatial_candidate_cs(s, SPATIAL_GRID_THRESHOLD).is_some()
            {
                any_candidate = true;
                break;
            }
        }
        if !any_candidate {
            self.clear_scope_spatial_grids();
            return;
        }

        // Compute exact subtree extents bottom-up in O(total items) so `overflow: visible` child
        // scopes inside a scroll list never lose overflowing descendants or shadows/outlines.
        self.scope_extents.clear();
        self.scope_extents
            .resize(n_scopes, ScopeExtentScratch::default());

        for s in (0..n_scopes).rev() {
            self.scope_extents[s] = self.compute_scope_extent(s, &rect_of, &outset_of);
        }

        for s in 0..n_scopes {
            let Some(child_cs) = self.band_candidate_cs(s, min_items) else {
                continue;
            };
            let sc = self.scopes[s];
            let start = sc.items_start as usize;
            let end = start + sc.items_len.as_usize();
            self.scope_bands[s] = classify_span_band(
                &self.ordered_items[start..end],
                child_cs,
                &self.scope_extents,
                &rect_of,
                &outset_of,
            );
        }
        self.build_scope_spatial_grids(SPATIAL_GRID_THRESHOLD, &rect_of, &outset_of);
    }

    /// Returns the scope's clipping `child_cs` when scope `s` satisfies all structural
    /// prerequisites for viewport-banded culling (`clips`, `all_descendants_clipped_by_self`,
    /// `neg_end == 0`, `items_len >= min_items`, and a clipping `child_cs`).
    #[inline]
    fn band_candidate_cs(&self, s: usize, min_items: usize) -> Option<ClipScrollIdx> {
        let sc = self.scopes[s];
        if !sc.clips()
            || !sc.all_descendants_clipped_by_self()
            || sc.neg_end != 0
            || sc.items_len.as_usize() < min_items
        {
            return None;
        }
        let child_cs = self.scope_child_cs.get(s).copied()?;
        (child_cs.is_some() && self.clips[child_cs.index()].clips()).then_some(child_cs)
    }

    /// Recomputes the [`ScopeBand`] for a single scope `scope_idx` (used by incremental layout
    /// deltas when one scroll container's children moved/resized without rebuilding `StackingPlan`).
    pub fn refresh_single_scope_band(
        &mut self,
        scope_idx: ScopeIdx,
        min_items: usize,
        rect_of: impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: impl Fn(NodeId) -> ItemOutsetPads,
    ) {
        let s = scope_idx.index();
        if s >= self.scopes.len() {
            return;
        }
        if self.scope_bands.len() < self.scopes.len() {
            self.scope_bands.resize(self.scopes.len(), ScopeBand::NONE);
        }
        let band_cs = self.band_candidate_cs(s, min_items);
        let spatial_eligible = self.spatial_candidate_cs(s, SPATIAL_GRID_THRESHOLD).is_some();
        if band_cs.is_none() && !spatial_eligible {
            self.scope_bands[s] = ScopeBand::NONE;
            self.invalidate_single_scope_spatial(scope_idx);
            return;
        }
        let sc = self.scopes[s];
        // Recompute extents only for scopes within `scope_idx`'s span.
        if self.scope_extents.len() < self.scopes.len() {
            self.scope_extents
                .resize(self.scopes.len(), ScopeExtentScratch::default());
        }
        let start = sc.items_start as usize;
        let end = start + sc.items_len.as_usize();
        for i in start..end {
            let cs = self.ordered_items[i].child_scope;
            if cs.is_some() {
                self.recompute_subtree_extent(cs, &rect_of, &outset_of);
            }
        }
        self.scope_bands[s] = if let Some(child_cs) = band_cs {
            classify_span_band(
                &self.ordered_items[start..end],
                child_cs,
                &self.scope_extents,
                &rect_of,
                &outset_of,
            )
        } else {
            ScopeBand::NONE
        };
        self.refresh_single_scope_spatial(scope_idx, SPATIAL_GRID_THRESHOLD, &rect_of, &outset_of);
    }

    /// Expands `scope_idx`'s cached band pads monotonically when a paint-only edit increases a
    /// descendant's `outline` or `box-shadow` outset without changing layout.
    #[inline]
    pub fn expand_scope_band_pad(&mut self, scope_idx: ScopeIdx, pad: ItemOutsetPads) {
        if let Some(band) = self.scope_bands.get_mut(scope_idx.index())
            && band.is_active()
        {
            let (pb, pa) = axis_pads(band.axis, pad);
            if pb.is_finite() && pb > band.pad_before {
                band.pad_before = pb;
            }
            if pa.is_finite() && pa > band.pad_after {
                band.pad_after = pa;
            }
        }
    }

    fn recompute_subtree_extent(
        &mut self,
        root_scope: ScopeIdx,
        rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: &impl Fn(NodeId) -> ItemOutsetPads,
    ) {
        // Scopes are allocated in DFS pre-order, so every descendant scope of `root_scope` lies
        // in a contiguous range `root_scope..end_scope` (bounded by the next scope whose parent
        // is not inside this subtree). A small iterative post-order over `scope_extents` avoids
        // recursion and allocations.
        self.extent_stack.clear();
        self.extent_order.clear();
        self.extent_stack.push(root_scope);
        while let Some(si) = self.extent_stack.pop() {
            self.extent_order.push(si);
            let sc = self.scopes[si.index()];
            if sc.clips() && sc.all_descendants_clipped_by_self() {
                continue;
            }
            let start = sc.items_start as usize;
            let end = start + sc.items_len.as_usize();
            for it in &self.ordered_items[start..end] {
                if it.child_scope.is_some() {
                    self.extent_stack.push(it.child_scope);
                }
            }
        }
        for i in (0..self.extent_order.len()).rev() {
            let si = self.extent_order[i].index();
            self.scope_extents[si] = self.compute_scope_extent(si, rect_of, outset_of);
        }
    }

    #[inline]
    fn compute_scope_extent(
        &self,
        s: usize,
        rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: &impl Fn(NodeId) -> ItemOutsetPads,
    ) -> ScopeExtentScratch {
        let sc = self.scopes[s];
        let mut ext = ScopeExtentScratch::default();
        if sc.has_transform || sc.is_sticky() || sc.is_top_layer() {
            ext.disqualified = true;
        }
        if let Some(r) = rect_of(sc.node_id) {
            ext.expand_rect(r, outset_of(sc.node_id));
        } else {
            ext.disqualified = true;
        }
        if !(sc.clips() && sc.all_descendants_clipped_by_self()) {
            let start = sc.items_start as usize;
            let end = start + sc.items_len.as_usize();
            for it in &self.ordered_items[start..end] {
                if it.child_scope.is_some() {
                    ext.union_child(self.scope_extents[it.child_scope.index()]);
                } else if let Some(r) = rect_of(it.node_id) {
                    ext.expand_rect(r, outset_of(it.node_id));
                } else {
                    ext.disqualified = true;
                }
            }
        }
        ext
    }
}

fn classify_span_band(
    items: &[StackingItem],
    child_cs: ClipScrollIdx,
    scope_extents: &[ScopeExtentScratch],
    rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
    outset_of: &impl Fn(NodeId) -> ItemOutsetPads,
) -> ScopeBand {
    if items.len() < 2 {
        return ScopeBand::NONE;
    }

    // Track monotonicity across all 3 candidate axes in a single linear pass!
    let mut v_ok = true;
    let mut h_asc_ok = true;
    let mut h_desc_ok = true;

    let mut prev_v = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut prev_h_asc = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut prev_h_desc = (f32::NEG_INFINITY, f32::NEG_INFINITY);

    let mut first_v = (0.0f32, 0.0f32);
    let mut last_v = (0.0f32, 0.0f32);
    let mut first_h = (0.0f32, 0.0f32);
    let mut last_h = (0.0f32, 0.0f32);

    let mut pad_top = 0.0f32;
    let mut pad_bottom = 0.0f32;
    let mut pad_left = 0.0f32;
    let mut pad_right = 0.0f32;

    for (idx, it) in items.iter().enumerate() {
        // Every item in the banded span must be directly clipped by this scroll container.
        if it.clip_scroll != child_cs {
            return ScopeBand::NONE;
        }
        let Some(r) = rect_of(it.node_id) else {
            return ScopeBand::NONE;
        };
        if !r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite() {
            return ScopeBand::NONE;
        }

        if it.child_scope.is_some() {
            let ext = scope_extents[it.child_scope.index()];
            if ext.disqualified {
                return ScopeBand::NONE;
            }
            if ext.has_bounds {
                pad_left = pad_left.max((r.x - ext.min_x).max(0.0));
                pad_top = pad_top.max((r.y - ext.min_y).max(0.0));
                pad_right = pad_right.max((ext.max_x - (r.x + r.width)).max(0.0));
                pad_bottom = pad_bottom.max((ext.max_y - (r.y + r.height)).max(0.0));
            }
        } else {
            let p = outset_of(it.node_id);
            pad_left = pad_left.max(p.left);
            pad_top = pad_top.max(p.top);
            pad_right = pad_right.max(p.right);
            pad_bottom = pad_bottom.max(p.bottom);
        }

        let vy = (r.y, r.y + r.height);
        let hx = (r.x, r.x + r.width);
        let hr = (-(r.x + r.width), -r.x);

        if idx == 0 {
            first_v = vy;
            first_h = hx;
        }
        last_v = vy;
        last_h = hx;

        if v_ok {
            if vy.0 < prev_v.0 || vy.1 < prev_v.1 {
                v_ok = false;
            } else {
                prev_v = vy;
            }
        }
        if h_asc_ok {
            if hx.0 < prev_h_asc.0 || hx.1 < prev_h_asc.1 {
                h_asc_ok = false;
            } else {
                prev_h_asc = hx;
            }
        }
        if h_desc_ok {
            if hr.0 < prev_h_desc.0 || hr.1 < prev_h_desc.1 {
                h_desc_ok = false;
            } else {
                prev_h_desc = hr;
            }
        }
        if !v_ok && !h_asc_ok && !h_desc_ok {
            return ScopeBand::NONE;
        }
    }

    // Choose the axis with actual item-to-item progression (ignoring cross-axis item width/height:
    // a wide compact vertical list has `h_asc_prog == 0` even when `width > total_height`).
    let v_prog = if v_ok {
        (last_v.0 - first_v.0).abs().max((last_v.1 - first_v.1).abs())
    } else {
        -1.0
    };
    let h_asc_prog = if h_asc_ok {
        (last_h.0 - first_h.0).abs().max((last_h.1 - first_h.1).abs())
    } else {
        -1.0
    };
    let h_desc_prog = if h_desc_ok {
        (first_h.0 - last_h.0).abs().max((first_h.1 - last_h.1).abs())
    } else {
        -1.0
    };

    let (axis, pad_before, pad_after) =
        if v_ok && v_prog >= h_asc_prog && v_prog >= h_desc_prog && v_prog > 0.0 {
            (BandAxis::VerticalAsc, pad_top, pad_bottom)
        } else if h_asc_ok && h_asc_prog >= h_desc_prog && h_asc_prog > 0.0 {
            (BandAxis::HorizontalAsc, pad_left, pad_right)
        } else if h_desc_ok && h_desc_prog > 0.0 {
            (BandAxis::HorizontalDesc, pad_right, pad_left)
        } else {
            return ScopeBand::NONE;
        };

    ScopeBand {
        axis,
        child_cs,
        pad_before,
        pad_after,
    }
}

/// Computes the exact half-open slice `[lo, hi)` within `items` whose expanded intervals intersect
/// `clip_rect` (expanded by `buffer_px`) under `child_offset` in **O(log N)** time and **0 heap
/// allocations**.
///
/// Returns `(0, items.len())` when `!band.is_active()`.
#[inline]
pub fn visible_item_band(
    band: ScopeBand,
    items: &[StackingItem],
    clip_rect: LayoutRect,
    child_offset: (f32, f32),
    buffer_px: f32,
    rect_of: impl Fn(NodeId) -> Option<LayoutRect>,
) -> (usize, usize) {
    if !band.is_active() || items.is_empty() {
        return (0, items.len());
    }
    let (band_lo, band_hi) = clip_band_bounds(band.axis, clip_rect, child_offset, buffer_px);
    if !band_lo.is_finite() || !band_hi.is_finite() {
        return (0, items.len());
    }
    let min_end = band_lo - band.pad_after;
    let max_start = band_hi + band.pad_before;

    let lo = items.partition_point(|it| {
        let Some(r) = rect_of(it.node_id) else {
            return false;
        };
        let (_, end) = axis_interval(band.axis, r);
        end <= min_end
    });
    if lo >= items.len() {
        return (items.len(), items.len());
    }
    let hi_rel = items[lo..].partition_point(|it| {
        let Some(r) = rect_of(it.node_id) else {
            return true;
        };
        let (start, _) = axis_interval(band.axis, r);
        start < max_start
    });
    (lo, lo + hi_rel)
}

/// Computes the exact half-open slice `[lo, hi)` within `items` that can contain pointer `point`
/// under `child_offset` in **O(log N)** time and **0 heap allocations**.
#[inline]
pub fn visible_point_band(
    band: ScopeBand,
    items: &[StackingItem],
    point: (f32, f32),
    child_offset: (f32, f32),
    rect_of: impl Fn(NodeId) -> Option<LayoutRect>,
) -> (usize, usize) {
    if !band.is_active() || items.is_empty() {
        return (0, items.len());
    }
    // Inclusive edge tolerance (`0.5px`) preserves exact `>=` / `<=` boundary hit semantics.
    let clip_rect = LayoutRect {
        x: point.0,
        y: point.1,
        width: 0.0,
        height: 0.0,
    };
    visible_item_band(band, items, clip_rect, child_offset, 0.5, rect_of)
}
