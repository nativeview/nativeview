//! One-axis scroll-into-view geometry shared by the layout scene's ancestor scroll walk and the
//! web host's keyboard reveal of a focused field.

/// The smallest scroll delta along one axis that brings the span `[lo, hi]` into the visible span
/// `[view_lo, view_hi]` (same coordinate space; positive scrolls content toward `lo`).
///
/// A span already inside needs `0.0`; one past the end moves until its end edge meets `view_hi`,
/// but never so far that its start edge leaves `view_lo` (the start wins for spans taller than the
/// view). Non-finite input yields `0.0`.
#[inline]
pub fn reveal_delta(lo: f32, hi: f32, view_lo: f32, view_hi: f32) -> f32 {
    if !(lo.is_finite() && hi.is_finite() && view_lo.is_finite() && view_hi.is_finite()) {
        return 0.0;
    }
    if lo < view_lo {
        lo - view_lo
    } else if hi > view_hi {
        (hi - view_hi).min(lo - view_lo)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::reveal_delta;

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
}
