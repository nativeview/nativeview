//! Programmatic scroll echo and same-batch stale-snapshot guards shared across 1D
//! (`VirtualList`/`VirtualGrid`/`VirtualMasonry`), 2D (`VirtualGrid2D`), and `SliverScrollView`.

use crate::px::{Px16, Px16Sum};

/// Time-to-live (ms) for an un-echoed programmatic scroll target so a host that never echoes a
/// seek cannot swallow a later user scroll.
pub(crate) const EMITTED_SCROLL_TTL_MS: u64 = 120;

/// Clock provenance of a recorded `stale_pre_emit` snapshot so anchoring an earlier unanchored
/// programmatic seek to a host tick never blocks a fresh host-triggered resize from replacing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClockOrigin {
    Unanchored,
    AnchoredFromPrior,
    Host,
}

/// Suppresses both the host echo of the latest programmatic [`super::types::ScrollCommand`] and
/// any stale pre-commit scroll snapshot delivered in the same event batch (e.g. a resize-coupled
/// `ScrollEvent::Scroll` carrying the pre-resize offset right after `LayoutEvent::Resize`).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EmittedScrollGuard {
    target: Option<(Px16Sum, u64, bool)>,
    stale_pre_emit: Option<(Px16Sum, u64, ClockOrigin)>,
}

impl EmittedScrollGuard {
    #[inline]
    pub(crate) fn record(
        &mut self,
        prev: Px16Sum,
        target: Px16Sum,
        raw_now_ms: u64,
        clock_ms: u64,
    ) {
        let tol = u64::from(Px16::from_px_u32(1).raw());
        let anchored = raw_now_ms > 0;
        let ts = if anchored { raw_now_ms } else { clock_ms };
        let origin = if anchored { ClockOrigin::Host } else { ClockOrigin::Unanchored };
        self.target = Some((target, ts, anchored));
        let keep_existing = self
            .stale_pre_emit
            .is_some_and(|(_, existing_ts, existing_origin)| {
                existing_ts == ts && existing_origin == origin
            });
        if prev.abs_diff(target).raw() > tol {
            if !keep_existing {
                self.stale_pre_emit = Some((prev, ts, origin));
            }
        } else if !keep_existing {
            self.stale_pre_emit = None;
        }
    }

    /// Anchors any pending unanchored programmatic record to a real host timestamp (`raw_now_ms > 0`)
    /// so its TTL and same-frame stale-snapshot window run in the host clock domain.
    #[inline]
    pub(crate) fn anchor_host_clock(&mut self, raw_now_ms: u64) {
        if raw_now_ms == 0 {
            return;
        }
        if let Some((target, _, false)) = self.target {
            self.target = Some((target, raw_now_ms, true));
        }
        if let Some((stale, _, ClockOrigin::Unanchored)) = self.stale_pre_emit {
            self.stale_pre_emit = Some((stale, raw_now_ms, ClockOrigin::AnchoredFromPrior));
        }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.target = None;
        self.stale_pre_emit = None;
    }

    /// Returns `Some(true)` on a matching non-expired target echo, `Some(false)` on a stale
    /// same-batch pre-emit snapshot (keeping `target` armed), or `None` on a real user scroll.
    #[inline]
    pub(crate) fn check_host_scroll(
        &mut self,
        signed_px: f64,
        raw_now_ms: u64,
        synthetic_ms: u64,
    ) -> Option<bool> {
        if signed_px < -1.0 {
            self.clear();
            return None;
        }
        let cur = Px16Sum::from_f64(signed_px.max(0.0));
        let tol = u64::from(Px16::from_px_u32(1).raw());
        let check_ts = if raw_now_ms > 0 { raw_now_ms } else { synthetic_ms };
        if let Some((stale, emitted_ms, origin)) = self.stale_pre_emit {
            let anchored = origin != ClockOrigin::Unanchored;
            let same_clock_match = if anchored || raw_now_ms == 0 {
                check_ts == emitted_ms
            } else {
                true
            };
            if same_clock_match && cur.abs_diff(stale).raw() <= tol {
                self.stale_pre_emit = None;
                if !anchored && raw_now_ms > 0 && let Some((t, _, _)) = self.target {
                    self.target = Some((t, raw_now_ms, true));
                }
                return Some(false);
            }
        }
        if let Some((target, emitted_ms, anchored)) = self.target {
            let expired = if anchored || raw_now_ms == 0 {
                check_ts.saturating_sub(emitted_ms) >= EMITTED_SCROLL_TTL_MS
            } else {
                false
            };
            if !expired && cur.abs_diff(target).raw() <= tol {
                self.clear();
                return Some(true);
            }
        }
        self.clear();
        None
    }
}

/// Dual-axis [`EmittedScrollGuard`] for [`crate::VirtualGrid2D`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EmittedScrollGuard2D {
    target: Option<(Px16Sum, Px16Sum, u64, bool)>,
    stale_pre_emit: Option<(Px16Sum, Px16Sum, u64, ClockOrigin)>,
}

impl EmittedScrollGuard2D {
    #[inline]
    pub(crate) fn record(
        &mut self,
        prev: (Px16Sum, Px16Sum),
        target: (Px16Sum, Px16Sum),
        raw_now_ms: u64,
        clock_ms: u64,
    ) {
        let tol = u64::from(Px16::from_px_u32(1).raw());
        let anchored = raw_now_ms > 0;
        let ts = if anchored { raw_now_ms } else { clock_ms };
        let origin = if anchored { ClockOrigin::Host } else { ClockOrigin::Unanchored };
        self.target = Some((target.0, target.1, ts, anchored));
        let keep_existing = self
            .stale_pre_emit
            .is_some_and(|(_, _, existing_ts, existing_origin)| {
                existing_ts == ts && existing_origin == origin
            });
        let moved = prev.0.abs_diff(target.0).raw() > tol || prev.1.abs_diff(target.1).raw() > tol;
        if moved {
            if !keep_existing {
                self.stale_pre_emit = Some((prev.0, prev.1, ts, origin));
            }
        } else if !keep_existing {
            self.stale_pre_emit = None;
        }
    }

    #[inline]
    pub(crate) fn anchor_host_clock(&mut self, raw_now_ms: u64) {
        if raw_now_ms == 0 {
            return;
        }
        if let Some((tx, ty, _, false)) = self.target {
            self.target = Some((tx, ty, raw_now_ms, true));
        }
        if let Some((sx, sy, _, ClockOrigin::Unanchored)) = self.stale_pre_emit {
            self.stale_pre_emit = Some((sx, sy, raw_now_ms, ClockOrigin::AnchoredFromPrior));
        }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.target = None;
        self.stale_pre_emit = None;
    }

    #[inline]
    pub(crate) fn check_host_scroll(
        &mut self,
        signed_x: f64,
        signed_y: f64,
        raw_now_ms: u64,
        synthetic_ms: u64,
    ) -> Option<bool> {
        if signed_x < -1.0 || signed_y < -1.0 {
            self.clear();
            return None;
        }
        let cx = Px16Sum::from_f64(signed_x.max(0.0));
        let cy = Px16Sum::from_f64(signed_y.max(0.0));
        let tol = u64::from(Px16::from_px_u32(1).raw());
        let check_ts = if raw_now_ms > 0 { raw_now_ms } else { synthetic_ms };
        if let Some((sx, sy, emitted_ms, origin)) = self.stale_pre_emit {
            let anchored = origin != ClockOrigin::Unanchored;
            let same_clock_match = if anchored || raw_now_ms == 0 {
                check_ts == emitted_ms
            } else {
                true
            };
            if same_clock_match && cx.abs_diff(sx).raw() <= tol && cy.abs_diff(sy).raw() <= tol {
                self.stale_pre_emit = None;
                if !anchored && raw_now_ms > 0 && let Some((tx, ty, _, _)) = self.target {
                    self.target = Some((tx, ty, raw_now_ms, true));
                }
                return Some(false);
            }
        }
        if let Some((tx, ty, emitted_ms, anchored)) = self.target {
            let expired = if anchored || raw_now_ms == 0 {
                check_ts.saturating_sub(emitted_ms) >= EMITTED_SCROLL_TTL_MS
            } else {
                false
            };
            if !expired && cx.abs_diff(tx).raw() <= tol && cy.abs_diff(ty).raw() <= tol {
                self.clear();
                return Some(true);
            }
        }
        self.clear();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_suppresses_stale_same_batch_keeps_target_and_expires_after_ttl() {
        let mut g = EmittedScrollGuard::default();
        // Host-anchored resize adjusts 700 -> 350 at ts=48.
        g.record(Px16Sum::from_px_u64(700), Px16Sum::from_px_u64(350), 48, 48);
        // Same-batch stale 700 is suppressed without clearing target 350.
        assert_eq!(g.check_host_scroll(700.0, 48, 48), Some(false));
        // Second 700 at ts=48 (immediate user scroll back to 700) is NOT suppressed.
        assert_eq!(g.check_host_scroll(700.0, 48, 48), None);

        // Re-arm and verify target echo after stale suppression succeeds and clears guard.
        g.record(Px16Sum::from_px_u64(700), Px16Sum::from_px_u64(350), 64, 64);
        assert_eq!(g.check_host_scroll(700.0, 64, 64), Some(false));
        assert_eq!(g.check_host_scroll(350.0, 80, 80), Some(true));
        // Subsequent scroll to 350 is a genuine user scroll.
        assert_eq!(g.check_host_scroll(350.0, 96, 96), None);

        // Un-echoed host-anchored target expires after EMITTED_SCROLL_TTL_MS.
        g.record(Px16Sum::from_px_u64(700), Px16Sum::from_px_u64(350), 100, 100);
        assert_eq!(
            g.check_host_scroll(350.0, 100 + EMITTED_SCROLL_TTL_MS, 100 + EMITTED_SCROLL_TTL_MS),
            None
        );
    }

    #[test]
    fn guard_preserves_earliest_stale_on_rapid_resizes_avoids_overlap_and_bypasses_bounce() {
        let mut g = EmittedScrollGuard::default();
        // Rapid consecutive resizes in same tick: 400 -> 600 -> 350.
        g.record(Px16Sum::from_px_u64(400), Px16Sum::from_px_u64(600), 50, 50);
        g.record(Px16Sum::from_px_u64(600), Px16Sum::from_px_u64(350), 50, 50);
        // Earliest pre-resize snapshot (400) is suppressed, and target remains 350.
        assert_eq!(g.check_host_scroll(400.0, 50, 50), Some(false));
        assert_eq!(g.check_host_scroll(350.0, 66, 66), Some(true));

        // Sub-1px adjustment does not arm overlapping stale_pre_emit.
        g.record(Px16Sum::from_px_u64(100), Px16Sum::from_f64(100.5), 80, 80);
        assert_eq!(g.check_host_scroll(100.0, 80, 80), Some(true));

        // Negative rubber-band overscroll at target 0 always bypasses suppression.
        g.record(Px16Sum::from_px_u64(100), Px16Sum::ZERO, 100, 100);
        assert_eq!(g.check_host_scroll(-24.0, 100, 100), None);
        assert_eq!(g.check_host_scroll(0.0, 100, 100), None);

        // Synthetic clock (raw_now_ms == 0) matches synthetic_ms cleanly.
        g.record(Px16Sum::from_px_u64(700), Px16Sum::from_px_u64(350), 0, 16);
        assert_eq!(g.check_host_scroll(700.0, 0, 16), Some(false));
        assert_eq!(g.check_host_scroll(350.0, 0, 16), Some(true));

        // Post-idle programmatic seek (after prior host scroll at t=60, idle 500ms, synthetic=76)
        // must NOT falsely expire against stale synthetic_ms=76 when echo arrives at t=576.
        let mut idle_g = EmittedScrollGuard::default();
        assert_eq!(idle_g.check_host_scroll(120.0, 60, 60), None);
        idle_g.record(Px16Sum::from_px_u64(120), Px16Sum::from_f64(2000.3), 0, 76);
        assert_eq!(idle_g.check_host_scroll(120.0, 560, 76), Some(false));
        assert_eq!(idle_g.check_host_scroll(2000.0, 576, 560), Some(true));

        // Direct echo without intermediate stale snapshot also succeeds, and explicit host
        // anchoring (e.g. tick(560)) arms exact host-clock TTL expiry at 560 + 120 = 680.
        idle_g.record(Px16Sum::from_px_u64(120), Px16Sum::from_f64(2000.3), 0, 592);
        assert_eq!(idle_g.check_host_scroll(2000.0, 1200, 592), Some(true));
        idle_g.record(Px16Sum::from_px_u64(120), Px16Sum::from_px_u64(500), 0, 1216);
        idle_g.anchor_host_clock(1500);
        assert_eq!(idle_g.check_host_scroll(500.0, 1500 + EMITTED_SCROLL_TTL_MS, 1500), None);

        // Unanchored programmatic seek (0 -> 700) followed on a later frame by a host resize
        // (anchor_host_clock(64) + record(700 -> 350 at ts=64)): the resize must replace the
        // prior-anchored stale snapshot (0) with 700 so the resize-coupled 700 is suppressed.
        let mut resize_g = EmittedScrollGuard::default();
        resize_g.record(Px16Sum::ZERO, Px16Sum::from_px_u64(700), 0, 48);
        resize_g.anchor_host_clock(64);
        resize_g.record(Px16Sum::from_px_u64(700), Px16Sum::from_px_u64(350), 64, 64);
        assert_eq!(resize_g.check_host_scroll(700.0, 64, 64), Some(false));
        assert_eq!(resize_g.check_host_scroll(350.0, 80, 64), Some(true));
    }

    #[test]
    fn guard_2d_handles_stale_bounce_rapid_resizes_idle_seek_and_ttl() {
        let mut g = EmittedScrollGuard2D::default();
        g.record(
            (Px16Sum::from_px_u64(400), Px16Sum::from_px_u64(200)),
            (Px16Sum::from_px_u64(250), Px16Sum::from_px_u64(120)),
            32,
            32,
        );
        g.record(
            (Px16Sum::from_px_u64(250), Px16Sum::from_px_u64(120)),
            (Px16Sum::from_px_u64(100), Px16Sum::from_px_u64(80)),
            32,
            32,
        );
        assert_eq!(g.check_host_scroll(400.0, 200.0, 32, 32), Some(false));
        assert_eq!(g.check_host_scroll(100.0, 80.0, 48, 48), Some(true));

        g.record(
            (Px16Sum::from_px_u64(50), Px16Sum::from_px_u64(50)),
            (Px16Sum::ZERO, Px16Sum::ZERO),
            100,
            100,
        );
        assert_eq!(g.check_host_scroll(-10.0, 0.0, 100, 100), None);

        g.record(
            (Px16Sum::from_px_u64(50), Px16Sum::from_px_u64(50)),
            (Px16Sum::from_px_u64(10), Px16Sum::from_px_u64(10)),
            200,
            200,
        );
        assert_eq!(
            g.check_host_scroll(10.0, 10.0, 200 + EMITTED_SCROLL_TTL_MS, 200 + EMITTED_SCROLL_TTL_MS),
            None
        );

        // Post-idle programmatic 2D seek after prior host scroll at t=60.
        g.record(
            (Px16Sum::from_px_u64(10), Px16Sum::from_px_u64(10)),
            (Px16Sum::from_f64(200.3), Px16Sum::from_f64(400.3)),
            0,
            216,
        );
        assert_eq!(g.check_host_scroll(10.0, 10.0, 700, 216), Some(false));
        assert_eq!(g.check_host_scroll(200.0, 400.0, 716, 700), Some(true));
    }
}
