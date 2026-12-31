//! Pure, zero-allocation geometry calculator for [`super::SlidingPanes`].
//!
//! Decides how many fixed-measure panes sit side-by-side in the available width and how overflowed
//! ancestor (and trailing) panes fold into vertical spines plus an optional overflow counter spine.

use nativeview_abi::ColorRgba;

/// Default width of a reference (non-active) pane in logical pixels (dp).
pub const DEFAULT_PANE_WIDTH_PX: f32 = 434.0;
/// Default minimum width reserved for the active pane in logical pixels (dp).
pub const DEFAULT_ACTIVE_MIN_WIDTH_PX: f32 = 560.0;
/// Default width of a collapsed vertical spine in logical pixels (dp).
pub const DEFAULT_SPINE_WIDTH_PX: f32 = 44.0;
/// Default maximum number of side-by-side visible panes.
pub const DEFAULT_MAX_VISIBLE_PANES: usize = 3;
/// Default maximum number of leading spine slots (including an overflow counter when exceeded).
pub const DEFAULT_MAX_SPINES: usize = 3;

/// Visual badge/accent indicator shown on a collapsed vertical spine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpineAccent {
    /// Optional top-edge color strip painted across the top of the spine.
    pub edge_color: Option<ColorRgba>,
    /// Optional bottom status indicator dot color (always pair with `status_label` for a11y).
    pub status_color: Option<ColorRgba>,
}

impl SpineAccent {
    /// Empty accent with no edge strip or status dot.
    pub const NONE: Self = Self {
        edge_color: None,
        status_color: None,
    };

    /// Attaches a top-edge color strip.
    #[inline]
    pub const fn with_edge_color(mut self, color: ColorRgba) -> Self {
        self.edge_color = Some(color);
        self
    }

    /// Attaches a bottom status dot color.
    #[inline]
    pub const fn with_status_color(mut self, color: ColorRgba) -> Self {
        self.status_color = Some(color);
        self
    }
}

/// Partition of `0..pane_count` into leading overflow counter, leading vertical spines,
/// side-by-side visible panes, and optional trailing vertical spines.
///
/// Invariants for every non-empty pane list (`pane_count > 0`):
/// - `overflow_count == spine_start`
/// - `spine_end == visible_start`
/// - `visible_start <= active_index < visible_end <= pane_count`
/// - `trailing_start == visible_end`
/// - `trailing_end + trailing_overflow == pane_count`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlidingPanesLayout {
    /// Number of leading panes (`0..overflow_count`) folded into one overflow counter spine.
    pub overflow_count: usize,
    /// First pane index rendered as an individual leading vertical spine.
    pub spine_start: usize,
    /// Exclusive end index of leading individual vertical spines (`== visible_start`).
    pub spine_end: usize,
    /// First pane index rendered side-by-side at full measure.
    pub visible_start: usize,
    /// Exclusive end index of side-by-side visible panes.
    pub visible_end: usize,
    /// First pane index rendered as an individual trailing vertical spine (`== visible_end`).
    pub trailing_start: usize,
    /// Exclusive end index of individual trailing vertical spines.
    pub trailing_end: usize,
    /// Number of trailing panes (`trailing_end..pane_count`) folded into a trailing counter spine.
    pub trailing_overflow: usize,
    /// Maximum number of side-by-side panes that fit the current container width.
    pub capacity: usize,
}

impl SlidingPanesLayout {
    /// Computes the exact leading/visible/trailing partition for `pane_count` panes around
    /// `active_index` inside `container_width_px` using uniform `pane_width_px`.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn compute(
        pane_count: usize,
        active_index: usize,
        container_width_px: f32,
        pane_width_px: f32,
        active_min_width_px: f32,
        spine_width_px: f32,
        max_visible: usize,
        max_spines: usize,
    ) -> Self {
        Self::compute_with_widths(
            pane_count,
            active_index,
            container_width_px,
            &[],
            pane_width_px,
            active_min_width_px,
            spine_width_px,
            max_visible,
            max_spines,
        )
    }

    /// Computes the exact leading/visible/trailing partition honoring optional external per-pane
    /// width overrides (`pane_widths[i]`, e.g. from draggable dividers), falling back to
    /// `pane_width_px` (reference panes) and `active_min_width_px` (active pane).
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn compute_with_widths(
        pane_count: usize,
        active_index: usize,
        container_width_px: f32,
        pane_widths: &[Option<f32>],
        pane_width_px: f32,
        active_min_width_px: f32,
        spine_width_px: f32,
        max_visible: usize,
        max_spines: usize,
    ) -> Self {
        if pane_count == 0 {
            return Self::default();
        }
        let active = active_index.min(pane_count - 1);
        let pane_w = sanitize_positive(pane_width_px, DEFAULT_PANE_WIDTH_PX);
        let active_min = sanitize_positive(active_min_width_px, DEFAULT_ACTIVE_MIN_WIDTH_PX);
        let spine_w = sanitize_positive(spine_width_px, DEFAULT_SPINE_WIDTH_PX);
        let max_vis = max_visible.max(1).min(pane_count);

        let width_for = |idx: usize| -> f32 {
            let override_w = pane_widths
                .get(idx)
                .copied()
                .flatten()
                .filter(|&w| w.is_finite() && w > 0.0);
            if idx == active {
                override_w.unwrap_or(active_min)
            } else {
                override_w.unwrap_or(pane_w)
            }
        };

        let capacity = if !container_width_px.is_finite() || container_width_px <= 0.0 {
            1
        } else {
            let mut best = 1usize;
            for k in (1..=max_vis).rev() {
                let (v_start, v_end) = window_for(pane_count, active, k);
                let leading_slots = spine_slot_count(v_start, max_spines);
                let trailing_slots = spine_slot_count(pane_count - v_end, max_spines);
                let panes_sum: f32 = (v_start..v_end).map(width_for).sum();
                let needed = panes_sum + ((leading_slots + trailing_slots) as f32) * spine_w;
                if needed <= container_width_px + 0.5 {
                    best = k;
                    break;
                }
            }
            best
        };

        let (visible_start, visible_end) = window_for(pane_count, active, capacity);
        let (overflow_count, spine_start, spine_end) =
            partition_leading_spines(visible_start, max_spines);
        let trailing_total = pane_count - visible_end;
        let (trailing_end, trailing_overflow) =
            partition_trailing_spines(visible_end, trailing_total, max_spines);

        Self {
            overflow_count,
            spine_start,
            spine_end,
            visible_start,
            visible_end,
            trailing_start: visible_end,
            trailing_end,
            trailing_overflow,
            capacity,
        }
    }

    /// Number of rendered leading spine slots (individual spines + optional overflow counter).
    #[inline]
    pub const fn leading_spine_slots(&self) -> usize {
        (self.spine_end - self.spine_start) + if self.overflow_count > 0 { 1 } else { 0 }
    }

    /// Number of rendered trailing spine slots (individual spines + optional overflow counter).
    #[inline]
    pub const fn trailing_spine_slots(&self) -> usize {
        (self.trailing_end - self.trailing_start) + if self.trailing_overflow > 0 { 1 } else { 0 }
    }

    /// Number of panes currently visible side-by-side.
    #[inline]
    pub const fn visible_count(&self) -> usize {
        self.visible_end - self.visible_start
    }
}

#[inline]
fn sanitize_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[inline]
fn window_for(pane_count: usize, active: usize, capacity: usize) -> (usize, usize) {
    let cap = capacity.max(1).min(pane_count);
    // Prefer showing `(cap - 1)` ancestor panes immediately preceding `active`.
    let mut start = active.saturating_sub(cap - 1);
    let mut end = (start + cap).min(pane_count);
    if end - start < cap {
        start = end.saturating_sub(cap);
        end = (start + cap).min(pane_count);
    }
    (start, end)
}

#[inline]
fn spine_slot_count(hidden_count: usize, max_spines: usize) -> usize {
    if hidden_count == 0 {
        0
    } else if max_spines == 0 {
        1
    } else {
        hidden_count.min(max_spines)
    }
}

#[inline]
fn partition_leading_spines(leading_count: usize, max_spines: usize) -> (usize, usize, usize) {
    if leading_count == 0 {
        return (0, 0, 0);
    }
    if max_spines == 0 {
        return (leading_count, leading_count, leading_count);
    }
    if leading_count <= max_spines {
        (0, 0, leading_count)
    } else {
        // Reserve 1 slot for the leading overflow counter spine; keep `(max_spines - 1)` nearest
        // ancestor spines directly adjacent to the visible panes.
        let individual = max_spines - 1;
        let overflow = leading_count - individual;
        (overflow, overflow, leading_count)
    }
}

#[inline]
fn partition_trailing_spines(
    visible_end: usize,
    trailing_count: usize,
    max_spines: usize,
) -> (usize, usize) {
    if trailing_count == 0 {
        return (visible_end, 0);
    }
    if max_spines == 0 {
        return (visible_end, trailing_count);
    }
    if trailing_count <= max_spines {
        (visible_end + trailing_count, 0)
    } else {
        let individual = max_spines - 1;
        let overflow = trailing_count - individual;
        (visible_end + individual, overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_panes_produce_empty_layout() {
        let l = SlidingPanesLayout::compute(0, 0, 1440.0, 434.0, 560.0, 44.0, 3, 3);
        assert_eq!(l, SlidingPanesLayout::default());
        assert_eq!(l.visible_count(), 0);
    }

    #[test]
    fn desktop_1440_shows_two_panes_and_collapses_ancestors_into_spines() {
        // 434 ref + 680 active_min = 1114 <= 1440 (2 panes); 3 panes need 1548 > 1440.
        let l2 = SlidingPanesLayout::compute(2, 1, 1440.0, 434.0, 680.0, 44.0, 3, 3);
        assert_eq!(l2.capacity, 2);
        assert_eq!(l2.overflow_count, 0);
        assert_eq!(l2.spine_start..l2.spine_end, 0..0);
        assert_eq!(l2.visible_start..l2.visible_end, 0..2);

        // 5 panes -> 3 individual spines (0,1,2) + 2 visible panes (3,4).
        let l5 = SlidingPanesLayout::compute(5, 4, 1440.0, 434.0, 680.0, 44.0, 3, 3);
        assert_eq!(l5.capacity, 2);
        assert_eq!(l5.overflow_count, 0);
        assert_eq!(l5.spine_start..l5.spine_end, 0..3);
        assert_eq!(l5.visible_start..l5.visible_end, 3..5);
        assert_eq!(l5.leading_spine_slots(), 3);

        // 6 panes -> overflow counter (+2 for 0..2) + 2 individual spines (2,3) + 2 visible (4,5).
        let l6 = SlidingPanesLayout::compute(6, 5, 1440.0, 434.0, 680.0, 44.0, 3, 3);
        assert_eq!(l6.capacity, 2);
        assert_eq!(l6.overflow_count, 2);
        assert_eq!(l6.spine_start..l6.spine_end, 2..4);
        assert_eq!(l6.visible_start..l6.visible_end, 4..6);
        assert_eq!(l6.leading_spine_slots(), 3);
    }

    #[test]
    fn wide_1920_shows_three_panes_side_by_side() {
        let l = SlidingPanesLayout::compute(4, 3, 1920.0, 456.0, 680.0, 44.0, 3, 3);
        assert_eq!(l.capacity, 3);
        assert_eq!(l.overflow_count, 0);
        assert_eq!(l.spine_start..l.spine_end, 0..1);
        assert_eq!(l.visible_start..l.visible_end, 1..4);
    }

    #[test]
    fn narrow_phone_shows_one_pane_and_caps_spines() {
        let l = SlidingPanesLayout::compute(4, 3, 402.0, 434.0, 560.0, 44.0, 3, 3);
        assert_eq!(l.capacity, 1);
        assert_eq!(l.visible_start..l.visible_end, 3..4);
        assert_eq!(l.spine_start..l.spine_end, 0..3);
    }

    #[test]
    fn selecting_earlier_pane_exposes_trailing_spines_without_losing_panes() {
        let l = SlidingPanesLayout::compute(6, 1, 1440.0, 434.0, 680.0, 44.0, 3, 3);
        // Active is 1, capacity 2 -> visible 0..2, trailing 2..6 (4 trailing -> 2 individual + overflow 2).
        assert_eq!(l.visible_start..l.visible_end, 0..2);
        assert_eq!(l.spine_start..l.spine_end, 0..0);
        assert_eq!(l.trailing_start..l.trailing_end, 2..4);
        assert_eq!(l.trailing_overflow, 2);
        assert_eq!(l.trailing_spine_slots(), 3);
        // Every single pane index is accounted for.
        let total = l.overflow_count
            + (l.spine_end - l.spine_start)
            + l.visible_count()
            + (l.trailing_end - l.trailing_start)
            + l.trailing_overflow;
        assert_eq!(total, 6);
    }

    #[test]
    fn invalid_dimensions_and_out_of_bounds_active_never_panic() {
        let l = SlidingPanesLayout::compute(3, 99, f32::NAN, -10.0, f32::INFINITY, 0.0, 0, 0);
        assert_eq!(l.capacity, 1);
        assert_eq!(l.visible_start..l.visible_end, 2..3);
        assert_eq!(l.overflow_count, 2);
        assert_eq!(l.leading_spine_slots(), 1);
    }

    #[test]
    fn external_per_pane_widths_control_capacity_and_ignore_invalid_overrides() {
        // 3 panes at default 434 + 434 + 560 = 1428 <= 1440 fits 3 panes.
        let base = SlidingPanesLayout::compute(3, 2, 1440.0, 434.0, 560.0, 44.0, 3, 3);
        assert_eq!(base.capacity, 3);

        // Widening pane 1 to 700 pushes 3-pane sum to 434+700+560 = 1694 > 1440 -> drops to 2 panes (1 spine + 700 + 560 = 1304 <= 1440).
        let wide = SlidingPanesLayout::compute_with_widths(
            3,
            2,
            1440.0,
            &[None, Some(700.0), None],
            434.0,
            560.0,
            44.0,
            3,
            3,
        );
        assert_eq!(wide.capacity, 2);
        assert_eq!(wide.visible_start..wide.visible_end, 1..3);

        // Invalid/non-positive overrides fall back cleanly to default pane_width_px / active_min.
        let fallback = SlidingPanesLayout::compute_with_widths(
            3,
            2,
            1440.0,
            &[Some(f32::NAN), Some(-20.0), Some(0.0)],
            434.0,
            560.0,
            44.0,
            3,
            3,
        );
        assert_eq!(fallback, base);
    }
}
