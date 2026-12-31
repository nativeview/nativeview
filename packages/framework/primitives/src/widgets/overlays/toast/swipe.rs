//! Zero-allocation corner-toast horizontal swipe physics ([`CornerToastSwipePhysics`]) with 1:1
//! dismiss-axis tracking, [`RubberBandSpec::APPLE`] rising friction along the reverse non-dismiss
//! axis (matching Sonner / Apple elasticity), velocity-based dismiss/reversal detection, and
//! critically-damped spring-back on non-dismiss release or cancellation.

use nativeview_physics::{RubberBandSpec, SpringSpec, SpringState};

/// Horizontal dismiss distance threshold in logical pixels for corner toasts.
pub const CORNER_SWIPE_DISMISS_PX: f32 = 72.0;

/// Horizontal flick velocity threshold in logical pixels/sec that immediately commits dismissal.
pub const CORNER_SWIPE_VELOCITY_PX_S: f32 = 450.0;

/// Reversal velocity threshold in logical pixels/sec that cancels distance-based dismissal when
/// the user pulls the toast sharply back toward rest before releasing.
pub const CORNER_SWIPE_REVERSAL_VELOCITY_PX_S: f32 = 180.0;

/// Characteristic rubber-band asymptote in logical pixels governing rising friction along the
/// non-dismiss axis (`RubberBandSpec` with `c = 0.55`, smoothly rising past 18 px on deep pulls
/// and asymptotically bounded below `48.0 px` instead of a flat linear clamp).
pub const CORNER_SWIPE_RUBBER_BAND_DIM_PX: f32 = 48.0;

#[inline]
fn corner_rubber_band() -> RubberBandSpec {
    RubberBandSpec::new(RubberBandSpec::APPLE.c, CORNER_SWIPE_RUBBER_BAND_DIM_PX)
}

/// Returns `true` when releasing a corner toast at cumulative horizontal displacement `dx` and
/// horizontal velocity `vx` commits dismissal (bidirectional in compact full-width mode;
/// inline-end dismiss in desktop corner mode with RTL mirroring).
#[inline]
#[must_use]
pub fn should_dismiss_corner_swipe(dx: f32, vx: f32, is_rtl: bool, is_compact: bool) -> bool {
    if !dx.is_finite() || !vx.is_finite() {
        return false;
    }
    if is_compact {
        let by_dist = dx.abs() >= CORNER_SWIPE_DISMISS_PX
            && (dx.signum() * vx) > -CORNER_SWIPE_REVERSAL_VELOCITY_PX_S;
        let by_vel =
            (dx == 0.0 || dx.signum() * vx > 0.0) && vx.abs() >= CORNER_SWIPE_VELOCITY_PX_S;
        return by_dist || by_vel;
    }
    let dir = if is_rtl { -1.0 } else { 1.0 };
    let along = dx * dir;
    let vel_along = vx * dir;
    (along >= CORNER_SWIPE_DISMISS_PX && vel_along > -CORNER_SWIPE_REVERSAL_VELOCITY_PX_S)
        || (along > 0.0 && vel_along >= CORNER_SWIPE_VELOCITY_PX_S)
}

/// Maps raw cumulative horizontal displacement `total_dx` into the visual `translateX` offset:
/// - Compact mode: 1:1 bidirectional tracking in both horizontal directions.
/// - Corner mode: 1:1 tracking along the dismiss edge (`+x` in LTR, `-x` in RTL) and smooth
///   [`RubberBandSpec::APPLE`] rising friction along the opposite non-dismiss edge.
#[inline]
#[must_use]
pub fn corner_toast_rubber_band_offset(total_dx: f32, is_rtl: bool, is_compact: bool) -> f32 {
    if !total_dx.is_finite() {
        return 0.0;
    }
    if is_compact {
        return total_dx;
    }
    let dismiss_dir = if is_rtl { -1.0 } else { 1.0 };
    let along = total_dx * dismiss_dir;
    if along >= 0.0 {
        total_dx
    } else {
        let resisted = corner_rubber_band().forward(-along, CORNER_SWIPE_RUBBER_BAND_DIM_PX);
        -resisted * dismiss_dir
    }
}

/// Zero-allocation `Copy` horizontal swipe & spring-back controller for a single corner toast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerToastSwipePhysics {
    offset_x: SpringState,
    return_spring: SpringSpec,
    drag_origin_raw: f32,
    dragging: bool,
    animating: bool,
}

impl Default for CornerToastSwipePhysics {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl CornerToastSwipePhysics {
    /// Creates a settled corner-toast swipe physics state tuned for snappy, critically-damped
    /// spring-back (`stiffness = 420`, `damping = 41`, `mass = 1.0`, `zeta >= 1.0`).
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            offset_x: SpringState::settled(0.0),
            return_spring: SpringSpec::from_raw(420.0, 41.0, 1.0),
            drag_origin_raw: 0.0,
            dragging: false,
            animating: false,
        }
    }

    /// Starts a new horizontal drag, seamlessly interrupting any in-flight spring-back without
    /// snapping the visual position.
    #[inline]
    pub fn begin_drag(&mut self, is_rtl: bool, is_compact: bool) {
        let cur_visual = if self.animating && self.offset_x.value.is_finite() {
            self.offset_x.value
        } else {
            0.0
        };
        // Invert rubber-band when interrupting a reverse-axis return so finger tracking stays 1:1
        // from the exact grabbed visual coordinate.
        self.drag_origin_raw = if is_compact {
            cur_visual
        } else {
            let dismiss_dir = if is_rtl { -1.0 } else { 1.0 };
            let along = cur_visual * dismiss_dir;
            if along >= 0.0 {
                cur_visual
            } else {
                let raw_mag =
                    corner_rubber_band().inverse(-along, CORNER_SWIPE_RUBBER_BAND_DIM_PX);
                if raw_mag.is_finite() {
                    -raw_mag * dismiss_dir
                } else {
                    cur_visual
                }
            }
        };
        self.dragging = true;
        self.animating = false;
        self.offset_x = SpringState::settled(cur_visual);
    }

    /// Updates the drag position from cumulative horizontal pan delta `total_dx` and returns the
    /// resolved visual `translateX` offset.
    #[inline]
    pub fn update_drag(&mut self, total_dx: f32, is_rtl: bool, is_compact: bool) -> f32 {
        let dx = if total_dx.is_finite() { total_dx } else { 0.0 };
        let visual =
            corner_toast_rubber_band_offset(self.drag_origin_raw + dx, is_rtl, is_compact);
        self.offset_x = SpringState::settled(visual);
        visual
    }

    /// Finishes an active drag. Returns `true` when dismissal commits; otherwise starts a
    /// velocity-preserving spring-back to `0.0` (or snaps immediately when `reduced_motion` or
    /// `!animated`).
    #[inline]
    pub fn end_drag(
        &mut self,
        total_dx: f32,
        vx: f32,
        is_rtl: bool,
        is_compact: bool,
        animated: bool,
        reduced_motion: bool,
    ) -> bool {
        self.dragging = false;
        let dx = if total_dx.is_finite() { total_dx } else { 0.0 };
        let effective_dx = self.drag_origin_raw + dx;
        self.drag_origin_raw = 0.0;
        if dx != 0.0 {
            let visual = corner_toast_rubber_band_offset(effective_dx, is_rtl, is_compact);
            self.offset_x = SpringState::settled(visual);
        }
        let v = if vx.is_finite() { vx } else { 0.0 };
        if should_dismiss_corner_swipe(effective_dx, v, is_rtl, is_compact) {
            self.animating = false;
            return true;
        }
        // Map raw pointer speed into instantaneous visual speed on the rubber-band curve
        // (`f'(u) = c * (1 - |x0| / D)^2`), and clamp velocity directed toward rest to
        // `omega_0 * |x0|` so the critically-damped spring never overshoots past 0.
        let x0 = self.offset_x.value;
        let dismiss_dir = if is_rtl { -1.0 } else { 1.0 };
        let mut launch_v = if !is_compact && x0 * dismiss_dir < 0.0 {
            let ratio = (x0.abs() / CORNER_SWIPE_RUBBER_BAND_DIM_PX).clamp(0.0, 1.0);
            let slope = RubberBandSpec::APPLE.c * (1.0 - ratio) * (1.0 - ratio);
            (v * slope).clamp(-900.0, 900.0)
        } else {
            v.clamp(-1400.0, 1400.0)
        };
        if launch_v * x0 < 0.0 {
            let max_return_v = self.return_spring.angular_frequency() * x0.abs();
            launch_v = launch_v.clamp(-max_return_v, max_return_v);
        }
        self.start_spring_back(launch_v, animated && !reduced_motion);
        false
    }

    /// Cancels an active drag (or mid-drag toast revision change) and springs back to rest without
    /// evaluating dismissal thresholds.
    #[inline]
    pub fn cancel_drag(&mut self, animated: bool, reduced_motion: bool) {
        self.dragging = false;
        self.drag_origin_raw = 0.0;
        self.start_spring_back(0.0, animated && !reduced_motion);
    }

    #[inline]
    fn start_spring_back(&mut self, velocity: f32, animate: bool) {
        if !animate || self.offset_x.value.abs() <= 0.25 {
            self.offset_x = SpringState::settled(0.0);
            self.animating = false;
        } else {
            self.offset_x.retarget(0.0);
            self.offset_x.velocity = velocity;
            self.animating = true;
        }
    }

    /// Advances the spring-back simulation by `dt_s` seconds (zero heap allocations).
    /// Returns `true` while further animation frames are needed.
    #[inline]
    pub fn step(&mut self, dt_s: f32) -> bool {
        if !self.animating {
            return false;
        }
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s.min(0.1)
        } else {
            1.0 / 60.0
        };
        let settled = self.offset_x.step(&self.return_spring, dt);
        if settled {
            self.offset_x = SpringState::settled(0.0);
            self.animating = false;
        }
        self.animating
    }

    /// Resets offset and animation state immediately back to `0.0`.
    #[inline]
    pub fn reset(&mut self) {
        self.offset_x = SpringState::settled(0.0);
        self.drag_origin_raw = 0.0;
        self.dragging = false;
        self.animating = false;
    }

    /// Current visual horizontal offset in logical pixels.
    #[inline]
    #[must_use]
    pub const fn offset_x(&self) -> f32 {
        self.offset_x.value
    }

    /// Current opacity corresponding to horizontal displacement (fades along the dismiss axis;
    /// stays crisp `>= 0.85` during reverse-axis rubber-band resistance).
    #[inline]
    #[must_use]
    pub fn opacity(&self, is_rtl: bool, is_compact: bool) -> f32 {
        let dx = self.offset_x.value;
        if !dx.is_finite() {
            return 1.0;
        }
        if is_compact {
            return (1.0 - (dx.abs() / 160.0)).clamp(0.25, 1.0);
        }
        let dismiss_dir = if is_rtl { -1.0 } else { 1.0 };
        let along = dx * dismiss_dir;
        if along >= 0.0 {
            (1.0 - (along / 160.0)).clamp(0.25, 1.0)
        } else {
            (1.0 - ((-along) / 260.0)).clamp(0.85, 1.0)
        }
    }

    /// Returns `true` while the user is actively dragging this toast.
    #[inline]
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Returns `true` while the spring-back animation is in flight.
    #[inline]
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.animating
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::overlays::toast::island::{IslandToastPhysics, resolve_island_geometry};
    use nativeview_abi::{DisplayCutout, SafeAreaInsets};

    #[test]
    fn rubber_band_monotonic_rising_friction_asymptote_and_axis_symmetry() {
        assert_eq!(corner_toast_rubber_band_offset(0.0, false, false), 0.0);
        assert_eq!(corner_toast_rubber_band_offset(0.0, true, false), 0.0);

        // Dismiss axis is strictly 1:1 in LTR (+x) and RTL (-x); compact is 1:1 both ways.
        for d in [1.0_f32, 32.5, 72.0, 240.0] {
            assert_eq!(corner_toast_rubber_band_offset(d, false, false), d);
            assert_eq!(corner_toast_rubber_band_offset(-d, true, false), -d);
            assert_eq!(corner_toast_rubber_band_offset(d, false, true), d);
            assert_eq!(corner_toast_rubber_band_offset(-d, false, true), -d);
        }

        // Reverse axis: strictly increasing, strictly bounded < 48px, strictly decreasing slope,
        // and rises smoothly past the old 18px flat clamp.
        let pulls = [5.0_f32, 10.0, 20.0, 40.0, 80.0, 120.0, 200.0, 400.0, 800.0, 2000.0];
        let mut prev_x = 0.0_f32;
        let mut prev_mag = 0.0_f32;
        let mut prev_slope = f32::INFINITY;
        for pull in pulls {
            let ltr = corner_toast_rubber_band_offset(-pull, false, false);
            let rtl = corner_toast_rubber_band_offset(pull, true, false);
            assert!(ltr < 0.0, "LTR reverse pull must displace negatively: {ltr}");
            assert!(
                (rtl + ltr).abs() < 1e-4,
                "RTL reverse pull must mirror LTR exactly ({rtl} vs {ltr})"
            );
            let mag = ltr.abs();
            assert!(
                mag > prev_mag && mag < CORNER_SWIPE_RUBBER_BAND_DIM_PX,
                "pull={pull}: mag={mag} must strictly rise below asymptote (prev={prev_mag})"
            );
            let slope = (mag - prev_mag) / (pull - prev_x);
            assert!(
                slope < prev_slope,
                "friction must strictly rise (slope={slope} >= prev={prev_slope} at pull={pull})"
            );
            prev_x = pull;
            prev_mag = mag;
            prev_slope = slope;
        }
        assert!(corner_toast_rubber_band_offset(-80.0, false, false).abs() > 18.0);
        assert!(corner_toast_rubber_band_offset(-120.0, false, false).abs() > 25.0);
    }

    #[test]
    fn reverse_side_snap_back_flick_never_dismisses_in_corner_rtl_or_compact() {
        // Corner LTR: fast +vx snap-back flick while still on reverse side (dx <= 0) must NOT dismiss.
        for (dx, vx) in [(-90.0, 600.0), (-30.0, 500.0), (-1.0, 1200.0), (0.0, 600.0)] {
            assert!(
                !should_dismiss_corner_swipe(dx, vx, false, false),
                "LTR reverse-side snap-back (dx={dx}, vx={vx}) must not dismiss"
            );
        }
        assert!(should_dismiss_corner_swipe(
            1.0,
            CORNER_SWIPE_VELOCITY_PX_S,
            false,
            false
        ));

        // Corner RTL: fast -vx snap-back flick while still on reverse side (dx >= 0) must NOT dismiss.
        for (dx, vx) in [(90.0, -600.0), (30.0, -500.0), (1.0, -1200.0), (0.0, -600.0)] {
            assert!(
                !should_dismiss_corner_swipe(dx, vx, true, false),
                "RTL reverse-side snap-back (dx={dx}, vx={vx}) must not dismiss"
            );
        }
        assert!(should_dismiss_corner_swipe(
            -1.0,
            -CORNER_SWIPE_VELOCITY_PX_S,
            true,
            false
        ));

        // Compact bidirectional: snapping back toward center from either side must NOT dismiss.
        assert!(!should_dismiss_corner_swipe(-20.0, 600.0, false, true));
        assert!(!should_dismiss_corner_swipe(20.0, -600.0, false, true));
        assert!(!should_dismiss_corner_swipe(80.0, -250.0, false, true));
        assert!(!should_dismiss_corner_swipe(-80.0, 250.0, false, true));
        // Compact bidirectional: continuing flick or distance on either side DOES dismiss.
        assert!(should_dismiss_corner_swipe(-20.0, -450.0, false, true));
        assert!(should_dismiss_corner_swipe(20.0, 450.0, false, true));
        assert!(should_dismiss_corner_swipe(0.0, 450.0, false, true));
        assert!(should_dismiss_corner_swipe(0.0, -450.0, false, true));
        assert!(should_dismiss_corner_swipe(-80.0, -10.0, false, true));
        assert!(should_dismiss_corner_swipe(80.0, 10.0, false, true));

        // Stateful end_drag check for corner LTR, corner RTL, and compact snap-back flicks.
        for (is_rtl, is_compact, dx, vx) in [
            (false, false, -90.0, 600.0),
            (true, false, 90.0, -600.0),
            (false, true, -20.0, 600.0),
            (false, true, 20.0, -600.0),
        ] {
            let mut phys = CornerToastSwipePhysics::new();
            phys.begin_drag(is_rtl, is_compact);
            let _ = phys.update_drag(dx, is_rtl, is_compact);
            assert!(
                !phys.end_drag(dx, vx, is_rtl, is_compact, true, false),
                "stateful snap-back (rtl={is_rtl}, compact={is_compact}, dx={dx}, vx={vx}) must not dismiss"
            );
        }
    }

    #[test]
    fn critically_damped_return_spring_never_overshoots_across_reverse_and_dismiss_axes() {
        let base = CornerToastSwipePhysics::new();
        assert!(
            base.return_spring.damping_ratio() >= 1.0,
            "return spring must be critically or over-damped (got zeta={})",
            base.return_spring.damping_ratio()
        );

        // Reverse-axis pulls with arbitrary outward OR snap-back velocities must NEVER cross 0
        // into the dismiss axis.
        for is_rtl in [false, true] {
            let dir = if is_rtl { -1.0_f32 } else { 1.0_f32 };
            for raw_mag in [5.0_f32, 20.0, 60.0, 120.0, 400.0] {
                for vel_toward_dismiss in [-1500.0_f32, -300.0, 0.0, 300.0, 600.0, 1200.0, 3000.0] {
                    let mut phys = CornerToastSwipePhysics::new();
                    phys.begin_drag(is_rtl, false);
                    let raw = -raw_mag * dir;
                    let _ = phys.update_drag(raw, is_rtl, false);
                    let dismissed =
                        phys.end_drag(raw, vel_toward_dismiss * dir, is_rtl, false, true, false);
                    assert!(!dismissed);
                    for step in 0..800 {
                        let along = phys.offset_x() * dir;
                        assert!(
                            along <= 0.0,
                            "reverse spring overshot into dismiss axis: rtl={is_rtl} raw={raw_mag} v={vel_toward_dismiss} step={step} offset={}",
                            phys.offset_x()
                        );
                        assert!(
                            phys.offset_x().abs() < CORNER_SWIPE_RUBBER_BAND_DIM_PX,
                            "reverse spring exceeded asymptote: {}",
                            phys.offset_x()
                        );
                        if !phys.step(1.0 / 240.0) {
                            break;
                        }
                    }
                    assert!(!phys.is_animating());
                    assert_eq!(phys.offset_x(), 0.0);
                }
            }

            // Aborted dismiss-side pull with sharp snap-back velocity must also return without
            // crossing 0 into the reverse side.
            let mut phys = CornerToastSwipePhysics::new();
            phys.begin_drag(is_rtl, false);
            let raw = 40.0 * dir;
            let _ = phys.update_drag(raw, is_rtl, false);
            assert!(!phys.end_drag(raw, -1000.0 * dir, is_rtl, false, true, false));
            for step in 0..800 {
                assert!(
                    phys.offset_x() * dir >= 0.0,
                    "aborted dismiss spring overshot past 0: rtl={is_rtl} step={step} offset={}",
                    phys.offset_x()
                );
                if !phys.step(1.0 / 240.0) {
                    break;
                }
            }
            assert!(!phys.is_animating());
            assert_eq!(phys.offset_x(), 0.0);
        }
    }

    #[test]
    fn mid_flight_regrab_continuity_from_reverse_and_dismiss_axes() {
        for (is_rtl, is_compact, initial_raw) in [
            (false, false, -120.0_f32), // LTR reverse-axis rubber-band
            (true, false, 120.0_f32),   // RTL reverse-axis rubber-band
            (false, false, 50.0_f32),   // LTR dismiss-axis
            (true, false, -50.0_f32),   // RTL dismiss-axis
            (false, true, -50.0_f32),   // Compact bidirectional
        ] {
            let mut phys = CornerToastSwipePhysics::new();
            phys.begin_drag(is_rtl, is_compact);
            let _ = phys.update_drag(initial_raw, is_rtl, is_compact);
            assert!(!phys.end_drag(initial_raw, 0.0, is_rtl, is_compact, true, false));
            assert!(phys.is_animating());
            for _ in 0..3 {
                assert!(phys.step(1.0 / 60.0));
            }
            let mid = phys.offset_x();
            assert!(mid.abs() > 2.0, "expected mid-flight offset, got {mid}");

            phys.begin_drag(is_rtl, is_compact);
            assert!(phys.is_dragging() && !phys.is_animating());
            assert!(
                (phys.offset_x() - mid).abs() < 1e-4,
                "begin_drag jumped from {mid} to {}",
                phys.offset_x()
            );
            let zero_delta = phys.update_drag(0.0, is_rtl, is_compact);
            assert!(
                (zero_delta - mid).abs() < 1e-4,
                "update_drag(0) jumped from {mid} to {zero_delta} (rtl={is_rtl}, compact={is_compact}, init={initial_raw})"
            );
        }
    }

    #[test]
    fn reduced_motion_nan_safety_rapid_toggling_opacity_and_island_downward_resistance() {
        // ReducedMotion: tracks finger during drag, snaps immediately on release & cancel.
        let mut phys = CornerToastSwipePhysics::new();
        phys.begin_drag(false, false);
        let rev = phys.update_drag(-100.0, false, false);
        assert!(rev < -18.0 && phys.is_dragging());
        assert!(!phys.end_drag(-100.0, 400.0, false, false, true, true));
        assert!(!phys.is_animating() && !phys.is_dragging() && phys.offset_x() == 0.0);

        phys.begin_drag(false, false);
        let _ = phys.update_drag(48.0, false, false);
        phys.cancel_drag(true, true);
        assert!(!phys.is_animating() && !phys.is_dragging() && phys.offset_x() == 0.0);

        // NaN / Inf safety everywhere.
        for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!should_dismiss_corner_swipe(odd, 600.0, false, false));
            assert!(!should_dismiss_corner_swipe(100.0, odd, false, false));
            assert!(!should_dismiss_corner_swipe(odd, 600.0, false, true));
            assert_eq!(corner_toast_rubber_band_offset(odd, false, false), 0.0);
            assert_eq!(corner_toast_rubber_band_offset(odd, false, true), 0.0);
            phys.begin_drag(false, false);
            assert!(phys.update_drag(odd, false, false).is_finite());
            assert!(!phys.end_drag(odd, odd, false, false, true, false));
            let _ = phys.step(odd);
            assert!(phys.offset_x().is_finite());
            assert!((0.25..=1.0).contains(&phys.opacity(false, false)));
        }

        // Rapid toggling and opacity bounds.
        for i in 0..20 {
            let rtl = i % 2 == 1;
            let dir = if rtl { -1.0 } else { 1.0 };
            phys.begin_drag(rtl, false);
            let _ = phys.update_drag(-120.0 * dir, rtl, false);
            let rev_op = phys.opacity(rtl, false);
            assert!((0.85..=1.0).contains(&rev_op), "reverse opacity={rev_op}");
            phys.cancel_drag(true, false);
            let _ = phys.step(1.0 / 60.0);
            phys.begin_drag(rtl, false);
            let _ = phys.update_drag(120.0 * dir, rtl, false);
            let dis_op = phys.opacity(rtl, false);
            assert!((0.25..=1.0).contains(&dis_op), "dismiss opacity={dis_op}");
            phys.reset();
            assert_eq!(phys.offset_x(), 0.0);
            assert!(!phys.is_dragging() && !phys.is_animating());
        }

        // IslandToastPhysics downward rubber-band resistance remains untouched.
        let geo = resolve_island_geometry(
            DisplayCutout::default(),
            SafeAreaInsets::ZERO,
            393.0,
            320.0,
            56.0,
        );
        let mut island = IslandToastPhysics::new();
        island.present(1, geo, false);
        let rest_y = island.frame().y;
        island.begin_drag(0.0, 0);
        island.update_drag(80.0, 80.0, 32);
        let pulled_dy = island.frame().y - rest_y;
        let expected_dy = RubberBandSpec::APPLE.forward(80.0, 120.0);
        assert!(
            (pulled_dy - expected_dy).abs() < 1e-3,
            "island downward resistance changed ({pulled_dy} vs {expected_dy})"
        );
        assert!(!island.end_drag());
    }
}
