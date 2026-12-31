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

/// Universal critically/overdamped spring (`k = 420, c = 41, m = 1`, exact roots `-20, -21`,
/// `zeta ≈ 1.0003 >= 1.0`) shared by corner and island toast drag-return animations.
pub(crate) const TOAST_RETURN_SPRING: SpringSpec = SpringSpec::from_raw(420.0, 41.0, 1.0);

/// Sub-pixel settle floor below which a toast drag-return snaps straight to `0.0` without
/// spawning a spring animation loop.
pub(crate) const TOAST_RETURN_SETTLE_PX: f32 = 0.25;

/// Converts raw release velocity `raw_v` into a physically faithful visual launch velocity for
/// [`TOAST_RETURN_SPRING`] starting at visual displacement `x0`:
/// - On a resisted `RubberBandSpec` side (`reverse_band = Some((spec, viewport))`), scales `raw_v`
///   by the exact local rubber-band derivative `c * (1 - |x0| / D)^2` where `D = max(viewport, spec.min_viewport)`.
/// - Clamps inward velocity directed toward `0.0` (`launch_v * x0 < 0`) to `omega_0 * |x0|`,
///   mathematically preventing zero-crossing overshoot across all frame deltas.
/// - Clamps outward velocity on a resisted side (`launch_v * x0 > 0`) to `min(900, 50 * (D - |x0|))`,
///   guaranteeing peak excursion `<= |x0| + |v0| / (20 * e) < D` for every finite velocity.
#[inline]
pub(crate) fn bounded_toast_return_velocity(
    x0: f32,
    raw_v: f32,
    reverse_band: Option<(RubberBandSpec, f32)>,
    max_free_v: f32,
) -> f32 {
    if !x0.is_finite() || !raw_v.is_finite() {
        return 0.0;
    }
    let mut launch_v = if let Some((spec, viewport)) = reverse_band {
        let d = viewport.max(spec.min_viewport).max(1.0);
        let ratio = (x0.abs() / d).clamp(0.0, 1.0);
        let slope = spec.c * (1.0 - ratio) * (1.0 - ratio);
        (raw_v * slope).clamp(-900.0, 900.0)
    } else {
        raw_v.clamp(-max_free_v, max_free_v)
    };
    if launch_v * x0 < 0.0 {
        let max_return_v = TOAST_RETURN_SPRING.angular_frequency() * x0.abs();
        launch_v = launch_v.clamp(-max_return_v, max_return_v);
    } else if let Some((spec, viewport)) = reverse_band
        && launch_v * x0 > 0.0
    {
        let d = viewport.max(spec.min_viewport);
        let headroom = (d - x0.abs()).max(0.0);
        let max_outward_v = 900.0_f32.min(50.0 * headroom);
        launch_v = launch_v.clamp(-max_outward_v, max_outward_v);
    }
    launch_v
}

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
            dx != 0.0 && (dx.signum() * vx) > 0.0 && vx.abs() >= CORNER_SWIPE_VELOCITY_PX_S;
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
            return_spring: TOAST_RETURN_SPRING,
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
        let origin = self.drag_origin_raw;
        self.drag_origin_raw = 0.0;
        if !total_dx.is_finite() {
            self.start_spring_back(0.0, animated && !reduced_motion);
            return false;
        }
        let effective_dx = origin + total_dx;
        let visual = corner_toast_rubber_band_offset(effective_dx, is_rtl, is_compact);
        self.offset_x = SpringState::settled(visual);
        let v = if vx.is_finite() { vx } else { 0.0 };
        if should_dismiss_corner_swipe(effective_dx, v, is_rtl, is_compact) {
            self.animating = false;
            return true;
        }
        let x0 = self.offset_x.value;
        let dismiss_dir = if is_rtl { -1.0 } else { 1.0 };
        let reverse_band = (!is_compact && x0 * dismiss_dir < 0.0)
            .then(|| (corner_rubber_band(), CORNER_SWIPE_RUBBER_BAND_DIM_PX));
        let launch_v = bounded_toast_return_velocity(x0, v, reverse_band, 1400.0);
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
        if !animate || self.offset_x.value.abs() <= TOAST_RETURN_SETTLE_PX {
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
mod tests;
