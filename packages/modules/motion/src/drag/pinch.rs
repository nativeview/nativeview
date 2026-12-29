//! [`PinchZoomConfig`] and [`PinchZoomController`]: drives scale, optional rotation, and
//! optional centroid-anchored pan [`MotionValue`]s from pinch/rotation gestures with log-scale
//! rubber-band overscale, velocity handoff, spring settle on release, and `ReducedMotion` snap.

use std::rc::Rc;

use nativeview_physics::{RubberBandSpec, SpringSpec};

use crate::value::{with_spring, MotionValue};

/// Default minimum scale bound (`1.0x`).
pub const DEFAULT_MIN_SCALE: f32 = 1.0;
/// Default maximum scale bound (`4.0x`).
pub const DEFAULT_MAX_SCALE: f32 = 4.0;
/// Default log-scale rubber-band asymptotic range (`ln(e^0.5) ~= 1.65x` past bounds).
pub const DEFAULT_ELASTIC_LOG_RANGE: f32 = 0.5;
/// Hard safety floor preventing singular/negative scale factors.
const MIN_SAFE_SCALE: f32 = 0.05;
/// Hard safety ceiling preventing `.exp()` overflow to infinity.
const MAX_SAFE_SCALE: f32 = 1.0e6;

/// Snapshot of a [`PinchZoomController`] emitted to callbacks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchZoomState {
    /// Current scale factor (`> 0.0`).
    pub scale: f32,
    /// Current rotation in degrees (`0.0` when rotation is unbound).
    pub rotation_deg: f32,
    /// Latest gesture focal X (surface/node logical dp).
    pub focal_x: f32,
    /// Latest gesture focal Y (surface/node logical dp).
    pub focal_y: f32,
    /// Scale release velocity (scale/s; `0.0` while active).
    pub velocity_scale: f32,
    /// Rotation release velocity (deg/s; `0.0` while active).
    pub velocity_rotation_deg: f32,
    /// Resting scale once release settles (`scale` while active).
    pub target_scale: f32,
    /// Resting rotation in degrees once release settles (`rotation_deg` while active).
    pub target_rotation_deg: f32,
}

impl Default for PinchZoomState {
    fn default() -> Self {
        Self { scale: 1.0, rotation_deg: 0.0, focal_x: 0.0, focal_y: 0.0, velocity_scale: 0.0, velocity_rotation_deg: 0.0, target_scale: 1.0, target_rotation_deg: 0.0 }
    }
}

/// Callback invoked on pinch-zoom lifecycle transitions.
pub type PinchZoomCallback = Rc<dyn Fn(&PinchZoomState)>;

/// Deferred pinch-zoom callbacks run after releasing any `RefCell` borrow (re-entrancy safe).
#[must_use]
pub(crate) struct PinchZoomCalls {
    calls: [Option<PinchZoomCallback>; 2],
    state: PinchZoomState,
}

impl PinchZoomCalls {
    #[inline] fn none() -> Self { Self { calls: [None, None], state: PinchZoomState::default() } }
    pub(crate) fn run(self, still_active: impl Fn() -> bool) {
        let [first, second] = self.calls;
        let ran = first.inspect(|f| f(&self.state)).is_some();
        if let Some(f) = second && (!ran || still_active()) { f(&self.state); }
    }
}

/// Configuration for `.pinch_zoom(...)` / [`PinchZoomController`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchZoomConfig {
    min_scale: f32,
    max_scale: f32,
    elastic: Option<RubberBandSpec>,
    elastic_log_range: f32,
    allow_rotation: bool,
    rotation_snap_deg: Option<f32>,
    spring: SpringSpec,
    reduced_motion_instant: bool,
}

impl Default for PinchZoomConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl PinchZoomConfig {
    /// Default pinch-zoom configuration: `1.0x..=4.0x`, Apple rubber-band overscale, rotation
    /// enabled, snappy spring settle, and instant snap under `ReducedMotion`.
    #[inline]
    pub fn new() -> Self {
        Self {
            min_scale: DEFAULT_MIN_SCALE,
            max_scale: DEFAULT_MAX_SCALE,
            elastic: Some(RubberBandSpec::APPLE),
            elastic_log_range: DEFAULT_ELASTIC_LOG_RANGE,
            allow_rotation: true,
            rotation_snap_deg: None,
            spring: SpringSpec::snappy(),
            reduced_motion_instant: true,
        }
    }

    /// Sets resting `[min, max]` scale bounds (sanitized to finite positive values with `min <= max`).
    #[must_use]
    pub fn scale_bounds(mut self, min: f32, max: f32) -> Self {
        let a = if min.is_finite() && min > 0.0 { min.max(MIN_SAFE_SCALE) } else { DEFAULT_MIN_SCALE };
        let b = if max.is_finite() && max > 0.0 { max.max(MIN_SAFE_SCALE) } else { DEFAULT_MAX_SCALE };
        (self.min_scale, self.max_scale) = if a <= b { (a, b) } else { (b, a) };
        self
    }

    /// Sets the minimum resting scale (non-finite or non-positive values leave config unchanged).
    #[must_use]
    pub fn min_scale(self, min: f32) -> Self {
        if !(min.is_finite() && min > 0.0) {
            return self;
        }
        let m = min.max(MIN_SAFE_SCALE);
        self.scale_bounds(m, self.max_scale.max(m))
    }
    /// Sets the maximum resting scale (non-finite or non-positive values leave config unchanged).
    #[must_use]
    pub fn max_scale(self, max: f32) -> Self {
        if !(max.is_finite() && max > 0.0) {
            return self;
        }
        let m = max.max(MIN_SAFE_SCALE);
        self.scale_bounds(self.min_scale.min(m), m)
    }
    /// Overscale resistance past `[min_scale, max_scale]` (`None` hard-clamps).
    #[must_use] pub fn elastic(mut self, spec: Option<RubberBandSpec>) -> Self { self.elastic = spec; self }
    /// Log-scale asymptotic resistance range (must be finite and `> 0.0`).
    #[must_use] pub fn elastic_log_range(mut self, range: f32) -> Self { self.elastic_log_range = if range.is_finite() && range > 0.0 { range } else { DEFAULT_ELASTIC_LOG_RANGE }; self }
    /// Enables or disables rotation tracking.
    #[must_use] pub fn allow_rotation(mut self, allow: bool) -> Self { self.allow_rotation = allow; self }
    /// Snaps rotation to multiples of `step_deg` on release (e.g. `Some(90.0)`).
    #[must_use] pub fn rotation_snap_deg(mut self, step_deg: Option<f32>) -> Self { self.rotation_snap_deg = step_deg.filter(|d| d.is_finite() && *d > 0.0); self }
    /// Spring used to settle overscale and rotation snaps on release.
    #[must_use] pub fn spring(mut self, spring: SpringSpec) -> Self { self.spring = spring; self }
    /// Whether release springs snap immediately under `MotionPreference::Reduce` (`true` by default).
    #[must_use] pub fn reduced_motion_instant(mut self, instant: bool) -> Self { self.reduced_motion_instant = instant; self }

    /// Minimum resting scale bound.
    #[inline] pub fn min_scale_value(&self) -> f32 { self.min_scale }
    /// Maximum resting scale bound.
    #[inline] pub fn max_scale_value(&self) -> f32 { self.max_scale }
    /// Whether rotation is enabled.
    #[inline] pub fn is_rotation_enabled(&self) -> bool { self.allow_rotation }
    /// Settling spring.
    #[inline] pub fn spring_spec(&self) -> SpringSpec { self.spring }
}

/// Interactive pinch-zoom and rotation controller driving [`MotionValue`]s.
pub struct PinchZoomController {
    config: PinchZoomConfig,
    scale: MotionValue<f32>,
    rotation: Option<MotionValue<f32>>,
    pan: Option<(MotionValue<f32>, MotionValue<f32>)>,
    anchor_origin: [f32; 2],
    pinch_active: bool,
    rotate_active: bool,
    started: bool,
    origin_log_scale: f32,
    origin_shown_scale: f32,
    origin_pinch_rotation_deg: f32,
    origin_rotation_deg: f32,
    origin_pan: [f32; 2],
    origin_focal: [f32; 2],
    last_focal: [f32; 2],
    on_start: Option<PinchZoomCallback>,
    on_update: Option<PinchZoomCallback>,
    on_end: Option<PinchZoomCallback>,
}

impl std::fmt::Debug for PinchZoomController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PinchZoomController")
            .field("config", &self.config)
            .field("scale", &self.scale)
            .field("rotation", &self.rotation)
            .field("pinch_active", &self.pinch_active)
            .field("rotate_active", &self.rotate_active)
            .finish_non_exhaustive()
    }
}

impl PinchZoomController {
    /// Creates a pinch-zoom controller driving `scale` and optional `rotation` (in degrees).
    pub fn new(
        config: PinchZoomConfig,
        scale: MotionValue<f32>,
        rotation: Option<MotionValue<f32>>,
    ) -> Self {
        Self {
            config,
            scale,
            rotation,
            pan: None,
            anchor_origin: [0.0; 2],
            pinch_active: false,
            rotate_active: false,
            started: false,
            origin_log_scale: 0.0,
            origin_shown_scale: 1.0,
            origin_pinch_rotation_deg: 0.0,
            origin_rotation_deg: 0.0,
            origin_pan: [0.0; 2],
            origin_focal: [0.0; 2],
            last_focal: [0.0; 2],
            on_start: None,
            on_update: None,
            on_end: None,
        }
    }

    /// Attaches `(pan_x, pan_y)` values for 1:1 centroid-anchored zooming around the pinch focal point.
    #[must_use]
    pub fn with_pan(mut self, x: MotionValue<f32>, y: MotionValue<f32>) -> Self {
        self.pan = Some((x, y));
        self
    }

    /// Sets the element's reference center `(cx, cy)` used for centroid-anchored zoom math.
    #[must_use]
    pub fn anchor_origin(mut self, cx: f32, cy: f32) -> Self {
        if cx.is_finite() && cy.is_finite() {
            self.anchor_origin = [cx, cy];
        }
        self
    }

    /// Callback fired when a pinch or rotation gesture first moves.
    #[must_use]
    pub fn on_start(mut self, f: impl Fn(&PinchZoomState) + 'static) -> Self {
        self.on_start = Some(Rc::new(f));
        self
    }

    /// Callback fired on every pinch or rotation update.
    #[must_use]
    pub fn on_update(mut self, f: impl Fn(&PinchZoomState) + 'static) -> Self {
        self.on_update = Some(Rc::new(f));
        self
    }

    /// Callback fired when the gesture releases or cancels.
    #[must_use]
    pub fn on_end(mut self, f: impl Fn(&PinchZoomState) + 'static) -> Self {
        self.on_end = Some(Rc::new(f));
        self
    }

    /// Active configuration.
    #[inline] pub fn config(&self) -> &PinchZoomConfig { &self.config }
    /// Driven scale value.
    #[inline] pub fn scale(&self) -> MotionValue<f32> { self.scale }
    /// Driven rotation value (degrees), if configured.
    #[inline] pub fn rotation(&self) -> Option<MotionValue<f32>> { self.rotation }
    /// Driven centroid-anchored pan values, if configured.
    #[inline] pub fn pan(&self) -> Option<(MotionValue<f32>, MotionValue<f32>)> { self.pan }
    /// Returns `true` while either pinch or rotation is active.
    #[inline] pub fn is_active(&self) -> bool { self.pinch_active || self.rotate_active }

    /// Begins a pinch gesture at `(focal_x, focal_y)`, catching any running scale/pan spring
    /// without jumping.
    pub fn begin_pinch(&mut self, focal_x: f32, focal_y: f32) {
        self.scale.cancel();
        let cur_scale = self.current_scale();
        self.origin_shown_scale = cur_scale;
        self.origin_log_scale = self.unresisted_log_scale(cur_scale.ln());
        self.origin_pinch_rotation_deg = self.current_rotation_deg();
        let fx = if focal_x.is_finite() { focal_x } else { self.anchor_origin[0] };
        let fy = if focal_y.is_finite() { focal_y } else { self.anchor_origin[1] };
        self.origin_focal = [fx, fy];
        self.last_focal = [fx, fy];
        if let Some((px, py)) = self.pan {
            px.cancel();
            py.cancel();
            self.origin_pan = [px.get(), py.get()];
        }
        self.pinch_active = true;
    }

    /// Updates pinch zoom with cumulative `gesture_scale` (`1.0` = start) and focal point `(focal_x, focal_y)`.
    pub fn update_pinch(&mut self, gesture_scale: f32, focal_x: f32, focal_y: f32) {
        self.update_pinch_deferred(gesture_scale, focal_x, focal_y).run(|| true);
    }

    pub(crate) fn update_pinch_deferred(
        &mut self,
        gesture_scale: f32,
        focal_x: f32,
        focal_y: f32,
    ) -> PinchZoomCalls {
        if !self.pinch_active {
            self.begin_pinch(focal_x, focal_y);
        }
        if !(gesture_scale.is_finite() && gesture_scale > 0.0) {
            return PinchZoomCalls::none();
        }
        let fx = if focal_x.is_finite() { focal_x } else { self.last_focal[0] };
        let fy = if focal_y.is_finite() { focal_y } else { self.last_focal[1] };
        self.last_focal = [fx, fy];

        let raw_log = self.origin_log_scale + gesture_scale.ln();
        let next_scale = Self::safe_exp_scale(self.resisted_log_scale(raw_log));
        self.scale.set(next_scale);
        self.sync_anchored_pan(next_scale, fx, fy);
        let start = if std::mem::replace(&mut self.started, true) {
            None
        } else {
            self.on_start.clone()
        };
        PinchZoomCalls {
            calls: [start, self.on_update.clone()],
            state: self.snapshot(0.0, 0.0, None, None),
        }
    }

    /// Ends the pinch with `velocity_scale` (scale/s), springing overscale back to `[min_scale, max_scale]`.
    pub fn release_pinch(&mut self, velocity_scale: f32) {
        self.release_pinch_deferred(velocity_scale).run(|| true);
    }

    pub(crate) fn release_pinch_deferred(&mut self, velocity_scale: f32) -> PinchZoomCalls {
        if !self.pinch_active {
            return PinchZoomCalls::none();
        }
        self.pinch_active = false;
        let raw_vel = if velocity_scale.is_finite() { velocity_scale } else { 0.0 };
        let cur = self.current_scale();
        let target = cur.clamp(self.config.min_scale, self.config.max_scale);
        // Damp overscale release velocity by the local rubber-band slope so rapid outward
        // gestures never fling past the elastic asymptote.
        let vel = self.damped_release_velocity(cur, target, raw_vel);
        if (target - cur).abs() > 1e-4 {
            let anim = with_spring(target, self.config.spring)
                .with_velocity(vel)
                .reduced_motion_instant(self.config.reduced_motion_instant);
            self.scale.animate(anim);
            // Re-anchor pan smoothly when bouncing back to bounds.
            if let Some((px, py)) = self.pan {
                let ratio = target / cur.max(MIN_SAFE_SCALE);
                let rel_x = self.last_focal[0] - self.anchor_origin[0] - px.get();
                let rel_y = self.last_focal[1] - self.anchor_origin[1] - py.get();
                let tpx = (self.last_focal[0] - self.anchor_origin[0]) - rel_x * ratio;
                let tpy = (self.last_focal[1] - self.anchor_origin[1]) - rel_y * ratio;
                if tpx.is_finite() && tpy.is_finite() {
                    px.animate(
                        with_spring(tpx, self.config.spring)
                            .reduced_motion_instant(self.config.reduced_motion_instant),
                    );
                    py.animate(
                        with_spring(tpy, self.config.spring)
                            .reduced_motion_instant(self.config.reduced_motion_instant),
                    );
                }
            }
        }
        let end = (!self.rotate_active && std::mem::take(&mut self.started))
            .then(|| self.on_end.clone())
            .flatten();
        PinchZoomCalls {
            calls: [end, None],
            state: self.snapshot(vel, 0.0, Some(target), None),
        }
    }

    /// Cancels an active pinch without velocity.
    #[inline]
    pub fn cancel_pinch(&mut self) {
        self.release_pinch(0.0);
    }

    /// Begins a rotation gesture at `(focal_x, focal_y)`, catching any running rotation spring.
    pub fn begin_rotate(&mut self, focal_x: f32, focal_y: f32) {
        if !self.config.allow_rotation {
            return;
        }
        let Some(rot) = self.rotation else {
            return;
        };
        rot.cancel();
        self.origin_rotation_deg = rot.get();
        if focal_x.is_finite() && focal_y.is_finite() {
            self.last_focal = [focal_x, focal_y];
        }
        self.rotate_active = true;
    }

    /// Updates rotation with cumulative `rotation_rad` (clockwise radians).
    pub fn update_rotate(&mut self, rotation_rad: f32, focal_x: f32, focal_y: f32) {
        self.update_rotate_deferred(rotation_rad, focal_x, focal_y).run(|| true);
    }

    pub(crate) fn update_rotate_deferred(
        &mut self,
        rotation_rad: f32,
        focal_x: f32,
        focal_y: f32,
    ) -> PinchZoomCalls {
        if !self.config.allow_rotation {
            return PinchZoomCalls::none();
        }
        let Some(rot) = self.rotation else {
            return PinchZoomCalls::none();
        };
        if !self.rotate_active {
            self.begin_rotate(focal_x, focal_y);
        }
        if !rotation_rad.is_finite() {
            return PinchZoomCalls::none();
        }
        if focal_x.is_finite() && focal_y.is_finite() {
            self.last_focal = [focal_x, focal_y];
        }
        rot.set(self.origin_rotation_deg + rotation_rad.to_degrees());
        if self.pinch_active {
            self.sync_anchored_pan(self.current_scale(), self.last_focal[0], self.last_focal[1]);
        }
        let start = if std::mem::replace(&mut self.started, true) {
            None
        } else {
            self.on_start.clone()
        };
        PinchZoomCalls {
            calls: [start, self.on_update.clone()],
            state: self.snapshot(0.0, 0.0, None, None),
        }
    }

    /// Ends the rotation with `velocity_rad_s`, snapping if [`PinchZoomConfig::rotation_snap_deg`] is set.
    pub fn release_rotate(&mut self, velocity_rad_s: f32) {
        self.release_rotate_deferred(velocity_rad_s).run(|| true);
    }

    pub(crate) fn release_rotate_deferred(&mut self, velocity_rad_s: f32) -> PinchZoomCalls {
        if !self.rotate_active {
            return PinchZoomCalls::none();
        }
        self.rotate_active = false;
        let vel_deg = if velocity_rad_s.is_finite() {
            velocity_rad_s.to_degrees()
        } else {
            0.0
        };
        let mut target_rot = self.current_rotation_deg();
        if let (Some(rot), Some(step)) = (self.rotation, self.config.rotation_snap_deg) {
            let cur = self.current_rotation_deg();
            let snapped = (cur / step).round() * step;
            if snapped.is_finite() {
                target_rot = snapped;
                if (target_rot - cur).abs() > 1e-3 || vel_deg.abs() > 1e-2 {
                    rot.animate(
                        with_spring(target_rot, self.config.spring)
                            .with_velocity(vel_deg)
                            .reduced_motion_instant(self.config.reduced_motion_instant),
                    );
                }
            }
        }
        let end = (!self.pinch_active && std::mem::take(&mut self.started))
            .then(|| self.on_end.clone())
            .flatten();
        PinchZoomCalls {
            calls: [end, None],
            state: self.snapshot(0.0, vel_deg, None, Some(target_rot)),
        }
    }

    /// Cancels an active rotation without velocity.
    #[inline]
    pub fn cancel_rotate(&mut self) {
        self.release_rotate(0.0);
    }

    /// Dispatches a `PinchEvent` from `nativeview-gestures`.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn handle_pinch(&mut self, ev: &nativeview_gestures::PinchEvent) {
        self.pinch_deferred(ev).run(|| true);
    }

    #[cfg(feature = "gestures")]
    pub(crate) fn pinch_deferred(&mut self, ev: &nativeview_gestures::PinchEvent) -> PinchZoomCalls {
        use nativeview_abi::NvGesturePhase as P;
        match ev.common.phase {
            P::Began => {
                self.begin_pinch(ev.common.x, ev.common.y);
                PinchZoomCalls::none()
            }
            P::Active | P::Update => self.update_pinch_deferred(ev.scale, ev.common.x, ev.common.y),
            P::End => self.release_pinch_deferred(ev.velocity),
            P::Failed | P::Cancelled => self.release_pinch_deferred(0.0),
            P::Undetermined => PinchZoomCalls::none(),
        }
    }

    /// Dispatches a `RotateEvent` from `nativeview-gestures`.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn handle_rotate(&mut self, ev: &nativeview_gestures::RotateEvent) {
        self.rotate_deferred(ev).run(|| true);
    }

    #[cfg(feature = "gestures")]
    pub(crate) fn rotate_deferred(&mut self, ev: &nativeview_gestures::RotateEvent) -> PinchZoomCalls {
        use nativeview_abi::NvGesturePhase as P;
        match ev.common.phase {
            P::Began => {
                self.begin_rotate(ev.common.x, ev.common.y);
                PinchZoomCalls::none()
            }
            P::Active | P::Update => {
                self.update_rotate_deferred(ev.rotation_rad, ev.common.x, ev.common.y)
            }
            P::End => self.release_rotate_deferred(ev.velocity_rad_s),
            P::Failed | P::Cancelled => self.release_rotate_deferred(0.0),
            P::Undetermined => PinchZoomCalls::none(),
        }
    }

    #[inline]
    fn current_scale(&self) -> f32 {
        let s = self.scale.get();
        if s.is_finite() && s > 0.0 {
            s.clamp(MIN_SAFE_SCALE, MAX_SAFE_SCALE)
        } else {
            1.0
        }
    }

    #[inline]
    fn current_rotation_deg(&self) -> f32 {
        if !self.config.allow_rotation {
            return 0.0;
        }
        self.rotation.map_or(0.0, |r| {
            let v = r.get();
            if v.is_finite() { v } else { 0.0 }
        })
    }

    #[inline]
    fn safe_exp_scale(log_scale: f32) -> f32 {
        if !log_scale.is_finite() {
            return 1.0;
        }
        log_scale
            .clamp(MIN_SAFE_SCALE.ln(), MAX_SAFE_SCALE.ln())
            .exp()
            .clamp(MIN_SAFE_SCALE, MAX_SAFE_SCALE)
    }

    /// Keeps the content point under `origin_focal` pinned at `(fx, fy)` across scale and
    /// simultaneous rotation around `anchor_origin`.
    fn sync_anchored_pan(&self, next_scale: f32, fx: f32, fy: f32) {
        let Some((px, py)) = self.pan else { return };
        let ratio = next_scale / self.origin_shown_scale.max(MIN_SAFE_SCALE);
        let rel_x = self.origin_focal[0] - self.anchor_origin[0] - self.origin_pan[0];
        let rel_y = self.origin_focal[1] - self.anchor_origin[1] - self.origin_pan[1];
        let d_theta = (self.current_rotation_deg() - self.origin_pinch_rotation_deg).to_radians();
        let (sin_t, cos_t) = d_theta.sin_cos();
        let rot_x = rel_x * cos_t - rel_y * sin_t;
        let rot_y = rel_x * sin_t + rel_y * cos_t;
        let next_px = (fx - self.anchor_origin[0]) - rot_x * ratio;
        let next_py = (fy - self.anchor_origin[1]) - rot_y * ratio;
        if next_px.is_finite() && next_py.is_finite() {
            px.set(next_px);
            py.set(next_py);
        }
    }

    fn damped_release_velocity(&self, cur: f32, target: f32, raw_vel: f32) -> f32 {
        if (cur - target).abs() <= 1e-4 {
            return raw_vel;
        }
        let Some(rb) = self.config.elastic else {
            return 0.0;
        };
        let d = self.config.elastic_log_range.max(1e-4);
        let u = (cur.ln() - target.ln()).abs();
        let frac = (1.0 - (u / d).clamp(0.0, 0.99)).powi(2);
        let slope = (rb.c * frac).clamp(0.0, 1.0);
        raw_vel * slope
    }

    fn log_rubber_band(&self, rb: RubberBandSpec) -> RubberBandSpec {
        RubberBandSpec {
            c: rb.c,
            min_viewport: self.config.elastic_log_range,
        }
    }

    fn resisted_log_scale(&self, raw_log: f32) -> f32 {
        let lo = self.config.min_scale.ln();
        let hi = self.config.max_scale.ln();
        let bound = raw_log.clamp(lo, hi);
        match self.config.elastic {
            Some(rb) if raw_log != bound => {
                let log_rb = self.log_rubber_band(rb);
                bound + log_rb.forward(raw_log - bound, self.config.elastic_log_range)
            }
            _ => bound,
        }
    }

    fn unresisted_log_scale(&self, shown_log: f32) -> f32 {
        let lo = self.config.min_scale.ln();
        let hi = self.config.max_scale.ln();
        let bound = shown_log.clamp(lo, hi);
        match self.config.elastic {
            Some(rb) if shown_log != bound => {
                let log_rb = self.log_rubber_band(rb);
                bound + log_rb.inverse(shown_log - bound, self.config.elastic_log_range)
            }
            _ => shown_log,
        }
    }

    fn snapshot(
        &self,
        velocity_scale: f32,
        velocity_rotation_deg: f32,
        target_scale: Option<f32>,
        target_rotation_deg: Option<f32>,
    ) -> PinchZoomState {
        let scale = self.current_scale();
        let rotation_deg = self.rotation.map_or(0.0, |r| r.get());
        PinchZoomState {
            scale,
            rotation_deg,
            focal_x: self.last_focal[0],
            focal_y: self.last_focal[1],
            velocity_scale,
            velocity_rotation_deg,
            target_scale: target_scale.unwrap_or(scale),
            target_rotation_deg: target_rotation_deg.unwrap_or(rotation_deg),
        }
    }
}
