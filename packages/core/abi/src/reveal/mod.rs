//! One-axis scroll-into-view geometry shared by the layout scene's ancestor scroll walk,
//! `nativeview-primitives::into_view`, and host keyboard reveals.

/// Target alignment along one scroll axis when revealing a box inside a scroll viewport.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RevealAlign {
    /// Scroll the smallest distance needed to bring the target inside the padded viewport.
    #[default]
    Nearest = 0,
    /// Align the target's start edge (left in LTR, right in RTL, top vertically) with the padded
    /// viewport's start edge.
    Start = 1,
    /// Center the target within the padded viewport.
    Center = 2,
    /// Align the target's end edge (right in LTR, left in RTL, bottom vertically) with the padded
    /// viewport's end edge.
    End = 3,
}

/// Insets `[view_lo, view_hi]` by non-negative physical `scroll-padding` `(pad_lo, pad_hi)`.
///
/// When `pad_lo + pad_hi` meets or exceeds the viewport span, collapses cleanly to a weighted
/// midpoint so `inner_lo <= inner_hi` always holds and never inverts the scrollport.
#[inline]
pub fn inset_scroll_padding(view_lo: f32, view_hi: f32, pad_lo: f32, pad_hi: f32) -> (f32, f32) {
    if !(view_lo.is_finite() && view_hi.is_finite()) {
        return (view_lo, view_hi);
    }
    let p_lo = if pad_lo.is_finite() { pad_lo.max(0.0) } else { 0.0 };
    let p_hi = if pad_hi.is_finite() { pad_hi.max(0.0) } else { 0.0 };
    if p_lo == 0.0 && p_hi == 0.0 {
        return (view_lo, view_hi);
    }
    let span = (view_hi - view_lo).max(0.0);
    let total = p_lo + p_hi;
    if total >= span {
        let mid = if total > 0.0 {
            view_lo + span * (p_lo / total)
        } else {
            view_lo + 0.5 * span
        };
        (mid, mid)
    } else {
        (view_lo + p_lo, view_hi - p_hi)
    }
}

/// Scroll delta along one axis that positions `[lo, hi]` inside `[view_lo, view_hi]` according to
/// `align` and reading direction `rtl` (same coordinate space; positive scrolls content toward
/// `lo`, negative scrolls content toward `hi`).
///
/// - For [`RevealAlign::Nearest`], a span already inside needs `0.0`; an oversized span aligns its
///   logical start edge (`lo` in LTR, `hi` in RTL).
/// - Non-finite input yields `0.0`.
#[inline]
pub fn reveal_delta_aligned(
    lo: f32,
    hi: f32,
    view_lo: f32,
    view_hi: f32,
    align: RevealAlign,
    rtl: bool,
) -> f32 {
    if !(lo.is_finite() && hi.is_finite() && view_lo.is_finite() && view_hi.is_finite()) {
        return 0.0;
    }
    match align {
        RevealAlign::Nearest => {
            if rtl {
                if hi > view_hi {
                    hi - view_hi
                } else if lo < view_lo {
                    (lo - view_lo).max(hi - view_hi)
                } else {
                    0.0
                }
            } else if lo < view_lo {
                lo - view_lo
            } else if hi > view_hi {
                (hi - view_hi).min(lo - view_lo)
            } else {
                0.0
            }
        }
        RevealAlign::Start => {
            if rtl {
                hi - view_hi
            } else {
                lo - view_lo
            }
        }
        RevealAlign::End => {
            if rtl {
                lo - view_lo
            } else {
                hi - view_hi
            }
        }
        RevealAlign::Center => 0.5 * ((lo + hi) - (view_lo + view_hi)),
    }
}

/// The smallest scroll delta along one axis that brings the span `[lo, hi]` into the visible span
/// `[view_lo, view_hi]` (same coordinate space; positive scrolls content toward `lo`).
///
/// A span already inside needs `0.0`; one past the end moves until its end edge meets `view_hi`,
/// but never so far that its start edge leaves `view_lo` (the start wins for spans taller than the
/// view). Non-finite input yields `0.0`.
#[inline]
pub fn reveal_delta(lo: f32, hi: f32, view_lo: f32, view_hi: f32) -> f32 {
    reveal_delta_aligned(lo, hi, view_lo, view_hi, RevealAlign::Nearest, false)
}

#[cfg(test)]
mod tests {
    use super::{RevealAlign, inset_scroll_padding, reveal_delta, reveal_delta_aligned};

    #[test]
    fn reveal_delta_moves_the_least_and_keeps_the_start_edge() {
        // Inside, touching both edges, and zero-sized spans inside need nothing.
        assert_eq!(reveal_delta(10.0, 20.0, 0.0, 100.0), 0.0);
        assert_eq!(reveal_delta(0.0, 100.0, 0.0, 100.0), 0.0);
        assert_eq!(reveal_delta(50.0, 50.0, 0.0, 100.0), 0.0);
        // Below the end: scroll forward until the end edge meets view_hi.
        assert_eq!(reveal_delta(90.0, 130.0, 0.0, 100.0), 30.0);
        // Above the start: scroll back to the start edge.
        assert_eq!(reveal_delta(-40.0, -10.0, 0.0, 100.0), -40.0);
        // Taller than the view: the start edge wins.
        assert_eq!(reveal_delta(60.0, 300.0, 0.0, 100.0), 60.0);
        assert_eq!(reveal_delta(-10.0, 300.0, 0.0, 100.0), -10.0);
        // Offset views (a keyboard limit as view_hi).
        assert_eq!(reveal_delta(500.0, 540.0, 64.0, 470.0), 70.0);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(reveal_delta(bad, 10.0, 0.0, 100.0), 0.0);
            assert_eq!(reveal_delta(0.0, bad, 0.0, 100.0), 0.0);
            assert_eq!(reveal_delta(0.0, 10.0, bad, 100.0), 0.0);
            assert_eq!(reveal_delta(0.0, 10.0, 0.0, bad), 0.0);
        }
    }

    #[test]
    fn reveal_delta_aligned_supports_all_alignments_rtl_and_scroll_padding() {
        // Start / Center / End in LTR
        assert_eq!(reveal_delta_aligned(40.0, 60.0, 0.0, 100.0, RevealAlign::Start, false), 40.0);
        assert_eq!(reveal_delta_aligned(40.0, 60.0, 0.0, 100.0, RevealAlign::End, false), -40.0);
        assert_eq!(reveal_delta_aligned(70.0, 90.0, 0.0, 100.0, RevealAlign::Center, false), 30.0);
        // RTL: start is view_hi (right edge), end is view_lo (left edge).
        assert_eq!(reveal_delta_aligned(20.0, 50.0, 0.0, 100.0, RevealAlign::Start, true), -50.0);
        assert_eq!(reveal_delta_aligned(20.0, 50.0, 0.0, 100.0, RevealAlign::End, true), 20.0);
        assert_eq!(reveal_delta_aligned(-30.0, 10.0, 0.0, 100.0, RevealAlign::Nearest, true), -30.0);
        assert_eq!(reveal_delta_aligned(80.0, 130.0, 0.0, 100.0, RevealAlign::Nearest, true), 30.0);
        // Oversized in RTL Nearest: RTL start edge (hi) wins.
        assert_eq!(reveal_delta_aligned(-150.0, 60.0, 0.0, 100.0, RevealAlign::Nearest, true), -40.0);
        // Scroll padding insets and over-padding collapse without inversion.
        assert_eq!(inset_scroll_padding(0.0, 100.0, 12.0, 16.0), (12.0, 84.0));
        let (ilo, ihi) = inset_scroll_padding(0.0, 100.0, 80.0, 80.0);
        assert_eq!((ilo, ihi), (50.0, 50.0));
        assert_eq!(inset_scroll_padding(0.0, 100.0, f32::NAN, -5.0), (0.0, 100.0));
    }
}
