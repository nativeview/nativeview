//! Zero-allocation CSS Scroll-Driven Animations Level 1 timeline solvers
//! ([`ScrollTimeline`], [`ViewTimeline`], [`ViewTimelineRange`]) and piecewise eased
//! [`KeyframeStop`] evaluation.
//!
//! All solvers are pure `Copy` value types evaluated in `f64` for numerical stability and
//! zero heap allocations on every scroll frame.

use crate::{finite_or, EasingCurve};

/// CSS Scroll-Driven Animations Level 1 `scroll()` progress timeline mapping a scroll container's
/// scroll offset into `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollTimeline {
    /// Start fraction (`0.0..=1.0`) of the scrollable distance where progress begins (`0.0`).
    pub start_fraction: f32,
    /// End fraction (`0.0..=1.0`) of the scrollable distance where progress completes (`1.0`).
    pub end_fraction: f32,
    /// When `true`, reverses progress (`1.0` at offset `0`, `0.0` at max scroll — useful for RTL
    /// or bottom-anchored chat feeds).
    pub inverted: bool,
}

impl ScrollTimeline {
    /// Full scroll-range timeline (`0%..=100%`, non-inverted).
    pub const FULL: Self = Self {
        start_fraction: 0.0,
        end_fraction: 1.0,
        inverted: false,
    };

    /// Creates a [`ScrollTimeline`] spanning `[start_fraction, end_fraction]`.
    #[inline]
    pub const fn new(start_fraction: f32, end_fraction: f32) -> Self {
        Self {
            start_fraction,
            end_fraction,
            inverted: false,
        }
    }

    /// Sets whether progress is inverted across the scroll range.
    #[inline]
    pub const fn inverted(mut self, inverted: bool) -> Self {
        self.inverted = inverted;
        self
    }

    /// Evaluates clamped timeline progress in `0.0..=1.0` for `scroll_offset` inside a scroll
    /// container of total `content_extent` and visible `viewport_extent`.
    ///
    /// Returns `0.0` when the container cannot scroll (`content_extent <= viewport_extent`) or
    /// any extent is non-finite.
    pub fn progress(&self, scroll_offset: f32, content_extent: f32, viewport_extent: f32) -> f32 {
        self.progress_with_direction(scroll_offset, content_extent, viewport_extent, false)
    }

    /// Evaluates clamped timeline progress in `0.0..=1.0` for an RTL horizontal scroll container
    /// whose logical scroll offset runs from `0.0` (inline-start / right edge) down to
    /// `-max_scroll` (inline-end / left edge).
    #[inline]
    pub fn progress_rtl(
        &self,
        scroll_offset: f32,
        content_extent: f32,
        viewport_extent: f32,
    ) -> f32 {
        self.progress_with_direction(scroll_offset, content_extent, viewport_extent, true)
    }

    /// Evaluates clamped timeline progress in `0.0..=1.0` with explicit writing direction:
    /// when `is_rtl` is `true`, logical scroll offset runs in `[-max_scroll, 0.0]`; otherwise
    /// in `[0.0, max_scroll]`.
    pub fn progress_with_direction(
        &self,
        scroll_offset: f32,
        content_extent: f32,
        viewport_extent: f32,
        is_rtl: bool,
    ) -> f32 {
        if !scroll_offset.is_finite()
            || !content_extent.is_finite()
            || !viewport_extent.is_finite()
        {
            return 0.0;
        }
        let max_scroll = (content_extent as f64) - (viewport_extent as f64);
        if max_scroll <= 1e-6 {
            return 0.0;
        }
        let directed_offset = if is_rtl {
            -(scroll_offset as f64)
        } else {
            scroll_offset as f64
        };
        let raw = (directed_offset / max_scroll).clamp(0.0, 1.0);
        let directed = if self.inverted { 1.0 - raw } else { raw };
        remap_unit(directed, self.start_fraction as f64, self.end_fraction as f64)
    }
}

impl Default for ScrollTimeline {
    #[inline]
    fn default() -> Self {
        Self::FULL
    }
}

/// Standard CSS Scroll-Driven Animations Level 1 named view-progress timeline ranges.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi_macros::ReprEnum)]
pub enum ViewTimelineRange {
    /// `cover`: `0%` when the subject's leading edge enters the viewport, `100%` when its
    /// trailing edge leaves the viewport.
    #[default]
    Cover = 0,
    /// `contain`: `0%` when the subject is first fully contained within the viewport, `100%` when
    /// it starts leaving the viewport (degrades gracefully when the subject is larger than the
    /// viewport by matching CSS `contain` range semantics).
    Contain = 1,
    /// `entry`: `0%` when the subject's leading edge enters, `100%` when its trailing edge enters.
    Entry = 2,
    /// `exit`: `0%` when the subject's leading edge exits, `100%` when its trailing edge exits.
    Exit = 3,
}

/// CSS Scroll-Driven Animations Level 1 `view()` timeline tracking an element's visibility
/// traversal through its scrollport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewTimeline {
    /// Named visibility range (`Cover`, `Contain`, `Entry`, or `Exit`).
    pub range: ViewTimelineRange,
    /// Inset (dp) applied to the start edge of the scrollport (positive shrinks the effective port).
    pub inset_start: f32,
    /// Inset (dp) applied to the end edge of the scrollport (positive shrinks the effective port).
    pub inset_end: f32,
}

impl ViewTimeline {
    /// Creates a [`ViewTimeline`] for `range` with zero insets.
    #[inline]
    pub const fn new(range: ViewTimelineRange) -> Self {
        Self {
            range,
            inset_start: 0.0,
            inset_end: 0.0,
        }
    }

    /// Configures start and end scrollport insets (dp) matching CSS `view-timeline-inset`.
    #[inline]
    pub const fn with_insets(mut self, inset_start: f32, inset_end: f32) -> Self {
        self.inset_start = inset_start;
        self.inset_end = inset_end;
        self
    }

    /// Evaluates clamped visibility progress in `0.0..=1.0` for a subject at
    /// `[subject_start, subject_start + subject_size]` in scroll content coordinates when the
    /// scrollport shows `[scroll_offset, scroll_offset + viewport_size]`.
    pub fn progress(
        &self,
        subject_start: f32,
        subject_size: f32,
        scroll_offset: f32,
        viewport_size: f32,
    ) -> f32 {
        if !subject_start.is_finite()
            || !subject_size.is_finite()
            || !scroll_offset.is_finite()
            || !viewport_size.is_finite()
            || viewport_size <= 0.0
        {
            return 0.0;
        }
        let s_start = subject_start as f64;
        let s_size = (subject_size as f64).max(0.0);
        let port_start = (scroll_offset as f64) + (finite_or(self.inset_start, 0.0) as f64);
        let port_end =
            (scroll_offset as f64) + (viewport_size as f64) - (finite_or(self.inset_end, 0.0) as f64);
        let port_size = (port_end - port_start).max(0.0);

        // Compute `(range_start_scroll, range_end_scroll)` in scroll-offset coordinates
        // (relative to `port_start`):
        // - Leading edge enters at port_end:   `port_start_enter = s_start - port_size`
        // - Trailing edge enters at port_end:  `port_start_full  = s_start + s_size - port_size`
        // - Leading edge exits at port_start:  `port_start_exit0 = s_start`
        // - Trailing edge exits at port_start: `port_start_exit1 = s_start + s_size`
        let enter_start = s_start - port_size;
        let enter_end = s_start + s_size - port_size;
        let exit_start = s_start;
        let exit_end = s_start + s_size;

        let (lo, hi) = match self.range {
            ViewTimelineRange::Cover => (enter_start, exit_end),
            ViewTimelineRange::Contain => {
                if s_size <= port_size {
                    (enter_end, exit_start)
                } else {
                    // Subject larger than scrollport: `contain` spans when subject fills scrollport.
                    (exit_start, enter_end)
                }
            }
            ViewTimelineRange::Entry => (enter_start, enter_end),
            ViewTimelineRange::Exit => (exit_start, exit_end),
        };

        let span = hi - lo;
        if span.abs() <= 1e-6 {
            return if port_start >= hi { 1.0 } else { 0.0 };
        }
        (((port_start - lo) / span).clamp(0.0, 1.0)) as f32
    }
}

impl Default for ViewTimeline {
    #[inline]
    fn default() -> Self {
        Self::new(ViewTimelineRange::Cover)
    }
}

/// One scalar stop along a normalized `[0.0, 1.0]` timeline for zero-allocation keyframe evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyframeStop {
    /// Normalized offset in `0.0..=1.0`. Stops passed to [`evaluate_keyframes`] must be sorted by
    /// non-decreasing `offset`.
    pub offset: f32,
    /// Scalar output value at `offset`.
    pub value: f32,
    /// Easing curve applied to the segment starting at this stop toward the next stop.
    pub easing: EasingCurve,
}

impl KeyframeStop {
    /// Creates a linear [`KeyframeStop`] at `offset` with `value`.
    #[inline]
    pub const fn linear(offset: f32, value: f32) -> Self {
        Self {
            offset,
            value,
            easing: EasingCurve::Linear,
        }
    }

    /// Creates a [`KeyframeStop`] at `offset` with `value` and segment `easing`.
    #[inline]
    pub const fn eased(offset: f32, value: f32, easing: EasingCurve) -> Self {
        Self {
            offset,
            value,
            easing,
        }
    }
}

/// Evaluates a slice of sorted [`KeyframeStop`]s at `progress` (`0.0..=1.0`) with zero allocations.
///
/// Returns `0.0` for an empty slice, clamps outside `[first.offset, last.offset]`, and evaluates
/// the preceding stop's [`EasingCurve`] within each segment.
pub fn evaluate_keyframes(stops: &[KeyframeStop], progress: f32) -> f32 {
    if stops.is_empty() {
        return 0.0;
    }
    let p = if progress.is_nan() {
        0.0
    } else {
        progress.clamp(0.0, 1.0)
    };
    if p <= stops[0].offset || stops.len() == 1 {
        return stops[0].value;
    }
    let last = stops[stops.len() - 1];
    if p >= last.offset {
        return last.value;
    }
    for pair in stops.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if p <= b.offset {
            let span = b.offset - a.offset;
            if span <= 1e-6 {
                return b.value;
            }
            let local_t = ((p - a.offset) / span).clamp(0.0, 1.0);
            let eased = a.easing.evaluate(local_t);
            return a.value + (b.value - a.value) * eased;
        }
    }
    last.value
}

#[inline]
fn remap_unit(v: f64, start: f64, end: f64) -> f32 {
    let lo = if start.is_finite() { start.clamp(0.0, 1.0) } else { 0.0 };
    let hi = if end.is_finite() { end.clamp(0.0, 1.0) } else { 1.0 };
    if hi < lo - 1e-6 {
        return 0.0;
    }
    let span = hi - lo;
    if span <= 1e-6 {
        return if v >= lo { 1.0 } else { 0.0 };
    }
    (((v - lo) / span).clamp(0.0, 1.0)) as f32
}
