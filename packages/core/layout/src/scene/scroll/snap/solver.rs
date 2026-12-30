//! Single-axis scroll-snap solver: from item spans to the offset where scrolling comes to rest.

use nativeview_abi::{
    NV_SCROLL_SNAP_PROXIMITY_MAX_PX, NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN,
    NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM,
};
use nativeview_tables::tables::{ScrollSnapAlign, ScrollSnapStop, ScrollSnapStrictness};

const SNAP_EPS: f32 = 0.5;
const TIE_EPS: f32 = 1e-4;

/// One snap-eligible child span along a single scroll axis (logical pixels, container-relative).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapItemSpan {
    /// Leading edge of this child relative to the scroll container's origin (`0.0`).
    pub start: f32,
    /// Size of this child along the scroll axis (width on X, height on Y).
    pub extent: f32,
    /// Child `scroll-snap-align` (`None` items do not participate).
    pub align: ScrollSnapAlign,
    /// Child `scroll-snap-stop` (`Always` prevents fast flings from skipping past this item).
    pub stop: ScrollSnapStop,
    /// 0-based index of this snap-aligned item within the container.
    pub index: u32,
}

/// Single-axis scroll-snap solver inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisSnapParams {
    /// Current scroll offset at release/settle (logical px).
    pub current_offset: f32,
    /// Velocity-projected natural resting scroll offset (logical px).
    pub projected_offset: f32,
    /// Release velocity along this axis (logical px/s; positive moves toward higher offset).
    pub velocity: f32,
    /// Container visible viewport extent along this axis (logical px).
    pub viewport: f32,
    /// Minimum valid scroll offset (`0.0` in LTR/Y; `-max_scroll` in negative-offset RTL).
    pub min_offset: f32,
    /// Maximum valid scroll offset (`max_scroll` in LTR/Y; `0.0` in negative-offset RTL).
    pub max_offset: f32,
    /// Physical leading `scroll-padding` (`scroll_padding_left` on X, `scroll_padding_top` on Y).
    pub pad_start: f32,
    /// Physical trailing `scroll-padding` (`scroll_padding_right` on X, `scroll_padding_bottom` on Y).
    pub pad_end: f32,
    /// Container snap strictness (`Proximity` vs `Mandatory`).
    pub strictness: ScrollSnapStrictness,
    /// Flips `Start`/`End` alignment when `true` (horizontal axis under `direction: rtl`).
    pub is_rtl: bool,
}

/// Resolved snap landing offset and 0-based snapped item index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSnapTarget {
    /// Clamped resting scroll offset along this axis (logical px).
    pub offset: f32,
    /// 0-based index among the container's snap-aligned items.
    pub item_index: SnapItemIndex,
}

/// Proximity capture distance in logical pixels derived from the single-source ABI constants.
#[inline]
pub fn scroll_snap_proximity_threshold(snapport_size: f32) -> f32 {
    if !snapport_size.is_finite() || snapport_size <= 0.0 {
        return 0.0;
    }
    let ratio =
        NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM as f32 / NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN as f32;
    let max_px = NV_SCROLL_SNAP_PROXIMITY_MAX_PX as f32;
    (snapport_size * ratio).min(max_px)
}

/// Computes the clamped target scroll offset for a single child item span along one axis.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn item_snap_offset(
    item_start: f32,
    item_extent: f32,
    align: ScrollSnapAlign,
    viewport: f32,
    min_offset: f32,
    max_offset: f32,
    pad_start: f32,
    pad_end: f32,
    is_rtl: bool,
) -> Option<f32> {
    if align == ScrollSnapAlign::None
        || !item_start.is_finite()
        || !item_extent.is_finite()
        || !viewport.is_finite()
        || viewport <= 0.0
        || !min_offset.is_finite()
        || !max_offset.is_finite()
    {
        return None;
    }
    let ps = if pad_start.is_finite() {
        pad_start.clamp(0.0, viewport)
    } else {
        0.0
    };
    let pe = if pad_end.is_finite() {
        pad_end.clamp(0.0, viewport - ps)
    } else {
        0.0
    };
    let snapport_start = ps;
    let snapport_end = (viewport - pe).max(snapport_start);
    let snapport_size = snapport_end - snapport_start;
    let effective = if is_rtl {
        align.flip_start_end()
    } else {
        align
    };
    let raw = match effective {
        ScrollSnapAlign::None => return None,
        ScrollSnapAlign::Start => item_start - snapport_start,
        ScrollSnapAlign::Center => {
            (item_start + 0.5 * item_extent) - (snapport_start + 0.5 * snapport_size)
        }
        ScrollSnapAlign::End => (item_start + item_extent) - snapport_end,
    };
    if !raw.is_finite() {
        return None;
    }
    let lo = min_offset.min(max_offset);
    let hi = min_offset.max(max_offset);
    Some(raw.clamp(lo, hi))
}

/// Single-pass solver over the snap items of one axis: [`Self::push`] every item, then
/// [`Self::finish`]. `O(N)` time, `O(1)` space, no heap.
///
/// Honors `Start`/`Center`/`End`, RTL inline flipping, `scroll-padding`, `Mandatory`/`Proximity`
/// strictness, and `ScrollSnapStop::Always` fling barriers.
#[derive(Debug, Clone, Copy)]
pub struct AxisSnapSolver {
    /// The caller's parameters with ordered bounds, finite offsets and clamped padding.
    params: AxisSnapParams,
    /// The free target and how far it is from where scrolling would end.
    best: Option<(f32, ResolvedSnapTarget)>,
    /// The first `Always` item on the way there.
    barrier: Option<ResolvedSnapTarget>,
}

impl AxisSnapSolver {
    /// `None` when there is no viewport or no scroll range to resolve in.
    pub fn new(params: AxisSnapParams) -> Option<Self> {
        if !params.viewport.is_finite()
            || params.viewport <= 0.0
            || !params.min_offset.is_finite()
            || !params.max_offset.is_finite()
        {
            return None;
        }
        let min_offset = params.min_offset.min(params.max_offset);
        let max_offset = params.min_offset.max(params.max_offset);
        let within = |offset: f32, fallback: f32| {
            if offset.is_finite() { offset.clamp(min_offset, max_offset) } else { fallback }
        };
        let padding = |pad: f32, room: f32| if pad.is_finite() { pad.clamp(0.0, room) } else { 0.0 };
        let current_offset = within(params.current_offset, min_offset);
        let pad_start = padding(params.pad_start, params.viewport);
        Some(Self {
            params: AxisSnapParams {
                current_offset,
                projected_offset: within(params.projected_offset, current_offset),
                min_offset,
                max_offset,
                pad_start,
                pad_end: padding(params.pad_end, params.viewport - pad_start),
                ..params
            },
            best: None,
            barrier: None,
        })
    }

    /// Considers one item.
    pub fn push(&mut self, item: SnapItemSpan) {
        let p = &self.params;
        let Some(offset) = item_snap_offset(
            item.start,
            item.extent,
            item.align,
            p.viewport,
            p.min_offset,
            p.max_offset,
            p.pad_start,
            p.pad_end,
            p.is_rtl,
        ) else {
            return;
        };
        let target = ResolvedSnapTarget { offset, item_index: SnapItemIndex(item.index) };
        let dist = (offset - p.projected_offset).abs();
        let is_better = self.best.is_none_or(|(best_dist, best)| {
            dist + TIE_EPS < best_dist
                || ((dist - best_dist).abs() <= TIE_EPS && target.item_index < best.item_index)
        });
        if is_better {
            self.best = Some((dist, target));
        }
        if item.stop != ScrollSnapStop::Always {
            return;
        }
        let (from, to) = (p.current_offset, p.projected_offset);
        let is_ahead = to > from + SNAP_EPS && offset > from + SNAP_EPS && offset < to - SNAP_EPS;
        let is_behind = to < from - SNAP_EPS && offset < from - SNAP_EPS && offset > to + SNAP_EPS;
        let is_first = self.barrier.is_none_or(|first| {
            let (new, old) = ((offset - from).abs(), (first.offset - from).abs());
            new + TIE_EPS < old
                || ((new - old).abs() <= TIE_EPS && target.item_index < first.item_index)
        });
        if (is_ahead || is_behind) && is_first {
            self.barrier = Some(target);
        }
    }

    /// Where scrolling comes to rest, or `None` when no item captures it.
    pub fn finish(self) -> Option<ResolvedSnapTarget> {
        if self.barrier.is_some() {
            return self.barrier;
        }
        let (dist, target) = self.best?;
        let p = &self.params;
        let snapport = (p.viewport - p.pad_start - p.pad_end).max(0.0);
        let is_out_of_reach = p.strictness == ScrollSnapStrictness::Proximity
            && dist > scroll_snap_proximity_threshold(snapport);
        (!is_out_of_reach).then_some(target)
    }
}

/// [`AxisSnapSolver`] over any [`SnapItemSpan`] iterator.
pub fn resolve_axis_snap_iter<I>(params: AxisSnapParams, items: I) -> Option<ResolvedSnapTarget>
where
    I: IntoIterator<Item = SnapItemSpan>,
{
    let mut solver = AxisSnapSolver::new(params)?;
    for item in items {
        solver.push(item);
    }
    solver.finish()
}

/// Slice convenience wrapper over [`resolve_axis_snap_iter`].
#[inline]
pub fn resolve_axis_snap(
    params: AxisSnapParams,
    items: &[SnapItemSpan],
) -> Option<ResolvedSnapTarget> {
    resolve_axis_snap_iter(params, items.iter().copied())
}

/// Typed 0-based index of a snap item among those of its container, in document order.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SnapItemIndex(pub u32);

impl SnapItemIndex {
    /// Returns the raw `u32` item index.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for SnapItemIndex {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}
