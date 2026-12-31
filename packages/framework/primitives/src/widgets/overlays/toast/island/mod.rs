//! Zero-allocation spring-morphing geometry & interaction state machine for Island Toasts
//! anchored to hardware display cutouts (Dynamic Island, iPhone / MacBook Pro camera notch,
//! Android punch-hole / waterfall, or top-center floating capsule).
//!
//! Designed strictly for `Copy` stack evaluation (`CountingAlloc`-verified 0 allocations per
//! frame) so 120 Hz spring frames, mid-flight toast retargeting, and swipe-up velocity gestures
//! never allocate on the heap.

mod geometry;

pub use geometry::{
    CUTOUT_AVOIDANCE_MARGIN_PT, IslandToastAnchor, IslandToastFrame, IslandToastGeometry,
    IslandToastPhase, IslandToastRect, SWIPE_DISMISS_DISTANCE_PT, SWIPE_DISMISS_VELOCITY_PT_S,
    SWIPE_REVERSAL_VELOCITY_PT_S, VIEWPORT_SIDE_MARGIN_PT, resolve_island_geometry,
};

use nativeview_physics::{
    RubberBandSpec, SpringSpec, SpringState, VelocityTracker, VelocityTrackerConfig,
};

use super::swipe::{TOAST_RETURN_SETTLE_PX, TOAST_RETURN_SPRING, bounded_toast_return_velocity};

const ISLAND_RUBBER_BAND_VP_PT: f32 = 120.0;

/// Returns `true` when releasing an island toast at cumulative vertical displacement `dy`
/// (`< 0` = upward toward the top edge, `> 0` = downward rubber-band pull) and vertical velocity
/// `vy_pt_s` commits swipe-up dismissal.
///
/// Velocity-based dismissal requires `dy < 0.0` so snapping back upward from a downward
/// rubber-band pull never falsely dismisses the toast, and sharp downward reversal velocity
/// (`vy_pt_s >= SWIPE_REVERSAL_VELOCITY_PT_S`) cancels distance-based dismissal.
#[inline]
#[must_use]
pub fn should_dismiss_island_swipe(dy: f32, vy_pt_s: f32) -> bool {
    if !dy.is_finite() || !vy_pt_s.is_finite() {
        return false;
    }
    (dy <= -SWIPE_DISMISS_DISTANCE_PT && vy_pt_s < SWIPE_REVERSAL_VELOCITY_PT_S)
        || (dy < 0.0 && vy_pt_s <= -SWIPE_DISMISS_VELOCITY_PT_S)
}

#[inline]
fn island_drag_visual(raw_dy: f32) -> f32 {
    if !raw_dy.is_finite() {
        return 0.0;
    }
    if raw_dy <= 0.0 {
        raw_dy
    } else {
        RubberBandSpec::APPLE.forward(raw_dy, ISLAND_RUBBER_BAND_VP_PT)
    }
}

/// Zero-allocation spring-morphing physics controller for Island Toasts.
#[derive(Debug, Clone, Copy)]
pub struct IslandToastPhysics {
    center_x: SpringState,
    top_y: SpringState,
    width: SpringState,
    height: SpringState,
    corner_radius: SpringState,
    opacity: SpringState,
    content_opacity: SpringState,
    drag_y: SpringState,
    velocity_tracker: VelocityTracker,
    expand_spring: SpringSpec,
    collapse_spring: SpringSpec,
    fade_spring: SpringSpec,
    geom: IslandToastGeometry,
    phase: IslandToastPhase,
    active_id: Option<u64>,
    reduced_motion: bool,
    raw_drag_y: f32,
    drag_origin_raw: f32,
}

impl Default for IslandToastPhysics {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandToastPhysics {
    /// Creates an idle hidden [`IslandToastPhysics`] controller tuned for lively Dynamic Island
    /// morphing (`stiffness = 420`, `damping = 30` on expand; `500 / 36` on collapse).
    #[must_use]
    pub fn new() -> Self {
        Self {
            center_x: SpringState::settled(0.0),
            top_y: SpringState::settled(0.0),
            width: SpringState::settled(0.0),
            height: SpringState::settled(0.0),
            corner_radius: SpringState::settled(0.0),
            opacity: SpringState::settled(0.0),
            content_opacity: SpringState::settled(0.0),
            drag_y: SpringState::settled(0.0),
            velocity_tracker: VelocityTracker::new(VelocityTrackerConfig::DRAG),
            expand_spring: SpringSpec::from_raw(420.0, 30.0, 1.0),
            collapse_spring: SpringSpec::from_raw(500.0, 36.0, 1.0),
            fade_spring: SpringSpec::from_raw(360.0, 38.0, 1.0),
            geom: IslandToastGeometry::default(),
            phase: IslandToastPhase::Hidden,
            active_id: None,
            reduced_motion: false,
            raw_drag_y: 0.0,
            drag_origin_raw: 0.0,
        }
    }

    /// Configures reduced-motion preference (`true` swaps spring morphing for in-place cross-fade
    /// and immediately settles any in-flight drag-return / geometry morph springs).
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        let turned_on = reduced && !self.reduced_motion;
        self.reduced_motion = reduced;
        if !turned_on {
            return;
        }
        if !matches!(self.phase, IslandToastPhase::Dragging) {
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.drag_origin_raw = 0.0;
        }
        match self.phase {
            IslandToastPhase::Expanding => {
                self.snap_geometry_to(self.geom.expanded);
                if self.opacity.is_settled(&self.fade_spring)
                    && self.content_opacity.is_settled(&self.fade_spring)
                {
                    self.opacity.snap_to_target();
                    self.content_opacity.snap_to_target();
                    self.phase = IslandToastPhase::Open;
                }
            }
            IslandToastPhase::Collapsing => {
                if self.opacity.is_settled(&self.fade_spring)
                    && self.content_opacity.is_settled(&self.fade_spring)
                {
                    self.snap_to_rect(self.geom.collapsed, 0.0, 0.0);
                    self.phase = IslandToastPhase::Hidden;
                } else {
                    self.freeze_geometry();
                }
            }
            IslandToastPhase::Dragging => {
                self.snap_geometry_to(self.geom.expanded);
            }
            IslandToastPhase::Open | IslandToastPhase::Hidden => {}
        }
    }

    /// Current lifecycle phase.
    #[inline]
    pub const fn phase(&self) -> IslandToastPhase {
        self.phase
    }

    /// Currently active toast ID, if any.
    #[inline]
    pub const fn active_id(&self) -> Option<u64> {
        self.active_id
    }

    /// Returns `true` when the toast shell should stay mounted (visible or animating out).
    #[inline]
    pub const fn is_mounted(&self) -> bool {
        !matches!(self.phase, IslandToastPhase::Hidden)
    }

    /// Returns `true` when any spring is actively stepping and needs another frame.
    #[inline]
    pub const fn is_animating(&self) -> bool {
        matches!(
            self.phase,
            IslandToastPhase::Expanding | IslandToastPhase::Collapsing
        )
    }

    /// Presents `toast_id` with target `geom`, seamlessly retargeting live spring velocities if a
    /// toast is already mid-flight!
    pub fn present(&mut self, toast_id: u64, geom: IslandToastGeometry, animated: bool) {
        let was_active = matches!(
            self.phase,
            IslandToastPhase::Expanding | IslandToastPhase::Open | IslandToastPhase::Dragging
        );
        let id_changed = self.active_id != Some(toast_id);
        self.geom = geom;
        self.active_id = Some(toast_id);

        if !animated {
            self.snap_to_rect(geom.expanded, 1.0, 1.0);
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.drag_origin_raw = 0.0;
            self.phase = IslandToastPhase::Open;
            return;
        }

        if self.reduced_motion {
            // Reduced motion: snap geometry immediately and cross-fade opacity in place.
            let prev_opacity = if was_active { self.opacity.value } else { 0.0 };
            self.snap_to_rect(
                geom.expanded,
                prev_opacity,
                if id_changed {
                    0.2
                } else {
                    self.content_opacity.value
                },
            );
            self.opacity.retarget(1.0);
            self.content_opacity.retarget(1.0);
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.drag_origin_raw = 0.0;
            self.phase = IslandToastPhase::Expanding;
            return;
        }

        if matches!(self.phase, IslandToastPhase::Hidden) {
            let start_opacity = match geom.anchor {
                IslandToastAnchor::DynamicIsland | IslandToastAnchor::TopNotch => 1.0,
                IslandToastAnchor::FloatingAvoidingCutout
                | IslandToastAnchor::FloatingTopCenter => 0.0,
            };
            self.snap_to_rect(geom.collapsed, start_opacity, 0.0);
        }

        self.retarget_geometry_to(geom.expanded);
        self.opacity.retarget(1.0);
        self.content_opacity.retarget(1.0);
        self.drag_y.retarget(0.0);
        self.raw_drag_y = 0.0;
        self.drag_origin_raw = 0.0;

        if was_active && id_changed {
            // Smooth spring retarget impulse so rapid toast replacement feels organic and alive.
            self.width.velocity += 220.0;
            self.height.velocity += 140.0;
            self.content_opacity.value = 0.35;
            self.content_opacity.velocity = 0.0;
        }

        self.phase = IslandToastPhase::Expanding;
    }

    /// Updates layout geometry (e.g. viewport resize or cutout rotation) while keeping the current
    /// toast active.
    pub fn sync_geometry(&mut self, geom: IslandToastGeometry) {
        self.geom = geom;
        match self.phase {
            IslandToastPhase::Open => {
                self.snap_to_rect(geom.expanded, 1.0, 1.0);
            }
            IslandToastPhase::Expanding => {
                if self.reduced_motion {
                    self.snap_geometry_to(geom.expanded);
                } else {
                    self.retarget_geometry_to(geom.expanded);
                }
            }
            IslandToastPhase::Collapsing => {
                if !self.reduced_motion {
                    self.retarget_geometry_to(geom.collapsed);
                }
            }
            IslandToastPhase::Hidden | IslandToastPhase::Dragging => {}
        }
    }

    /// Dismisses the active toast, springing back into the cutout with `release_velocity_y`
    /// (pt/s) or cross-fading out in place when `reduced_motion` is enabled.
    pub fn dismiss(&mut self, release_velocity_y: f32, animated: bool) {
        if matches!(self.phase, IslandToastPhase::Hidden) {
            return;
        }
        self.active_id = None;
        if !animated {
            self.snap_to_rect(self.geom.collapsed, 0.0, 0.0);
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.drag_origin_raw = 0.0;
            self.phase = IslandToastPhase::Hidden;
            return;
        }
        if self.reduced_motion {
            // Fade out in place without morphing geometry.
            self.opacity.retarget(0.0);
            self.content_opacity.retarget(0.0);
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.drag_origin_raw = 0.0;
            self.phase = IslandToastPhase::Collapsing;
            return;
        }

        // Bake live drag offset into `top_y` so collapse starts seamlessly from finger release.
        self.top_y.value += self.drag_y.value;
        self.drag_y = SpringState::settled(0.0);
        self.raw_drag_y = 0.0;
        self.drag_origin_raw = 0.0;
        if release_velocity_y.is_finite() {
            self.top_y.velocity += release_velocity_y.clamp(-2400.0, 600.0);
        }

        self.retarget_geometry_to(self.geom.collapsed);
        self.opacity.retarget(0.0);
        self.content_opacity.retarget(0.0);
        self.phase = IslandToastPhase::Collapsing;
    }

    /// Starts an interactive vertical swipe gesture at monotonic timestamp `now_ms`, seamlessly
    /// interrupting any in-flight drag-return spring without jumping visual `y`.
    pub fn begin_drag(&mut self, _y: f32, now_ms: u64) {
        if !matches!(
            self.phase,
            IslandToastPhase::Open | IslandToastPhase::Expanding
        ) {
            return;
        }
        let cur_visual = if matches!(self.phase, IslandToastPhase::Expanding)
            && self.drag_y.value.is_finite()
        {
            self.drag_y.value
        } else {
            0.0
        };
        self.drag_origin_raw = if cur_visual <= 0.0 {
            cur_visual
        } else {
            let raw = RubberBandSpec::APPLE.inverse(cur_visual, ISLAND_RUBBER_BAND_VP_PT);
            if raw.is_finite() { raw } else { cur_visual }
        };
        self.velocity_tracker.start(now_ms);
        self.raw_drag_y = self.drag_origin_raw;
        self.drag_y = SpringState::settled(cur_visual);
        self.phase = IslandToastPhase::Dragging;
    }

    /// Updates an active vertical swipe gesture (`dy` = cumulative pointer delta from drag start).
    pub fn update_drag(&mut self, dy: f32, _y: f32, now_ms: u64) {
        if !matches!(self.phase, IslandToastPhase::Dragging) || !dy.is_finite() {
            return;
        }
        let effective_dy = self.drag_origin_raw + dy;
        let step_dy = effective_dy - self.raw_drag_y;
        if !effective_dy.is_finite() || !step_dy.is_finite() {
            return;
        }
        self.velocity_tracker.record_at(step_dy, now_ms);
        self.raw_drag_y = effective_dy;
        self.drag_y = SpringState::settled(island_drag_visual(effective_dy));
    }

    /// Returns `true` when releasing the active vertical swipe at cumulative pointer delta `dy`
    /// and vertical velocity `vy_pt_s` satisfies swipe-up dismissal thresholds (pure read, zero
    /// mutation). Callers with reactive effects or `on_remove` hooks should evaluate this before
    /// mutating the toast controller so no exclusive signal borrow is held across callbacks.
    #[inline]
    #[must_use]
    pub fn would_dismiss_drag(&self, dy: f32, vy_pt_s: f32) -> bool {
        if !matches!(self.phase, IslandToastPhase::Dragging) || !dy.is_finite() {
            return false;
        }
        let effective_dy = self.drag_origin_raw + dy;
        let vy = if vy_pt_s.is_finite() { vy_pt_s } else { 0.0 };
        should_dismiss_island_swipe(effective_dy, vy)
    }

    fn end_drag_effective(
        &mut self,
        effective_dy: f32,
        vy_pt_s: f32,
        animated: bool,
        allow_collapse: bool,
    ) -> bool {
        if !matches!(self.phase, IslandToastPhase::Dragging) {
            return false;
        }
        if !effective_dy.is_finite() {
            self.finish_drag_return(0.0, animated);
            return false;
        }
        self.raw_drag_y = effective_dy;
        self.drag_y = SpringState::settled(island_drag_visual(effective_dy));
        let vy = if vy_pt_s.is_finite() { vy_pt_s } else { 0.0 };
        if should_dismiss_island_swipe(self.raw_drag_y, vy) {
            if allow_collapse {
                self.dismiss(vy, animated);
                true
            } else {
                self.finish_drag_return(0.0, animated);
                false
            }
        } else {
            self.finish_drag_return(vy, animated);
            false
        }
    }

    /// Ends an active vertical swipe gesture using caller-supplied cumulative delta `dy` and
    /// release velocity `vy_pt_s`, entering `Collapsing` only when dismissal thresholds are met
    /// and `allow_collapse` is `true`.
    ///
    /// Pass `allow_collapse = false` when the host already committed dismissal via
    /// [`Self::would_dismiss_drag`] and kept the island active (a stale revision was rejected or
    /// another queued toast is taking over): the island stays active and springs smoothly to rest
    /// with `velocity_y = 0.0` instead of entering `Collapsing` or injecting upward fling velocity.
    pub fn finish_drag_with_velocity(
        &mut self,
        dy: f32,
        vy_pt_s: f32,
        animated: bool,
        allow_collapse: bool,
    ) -> bool {
        let effective_dy = if dy.is_finite() {
            self.drag_origin_raw + dy
        } else {
            f32::NAN
        };
        self.end_drag_effective(effective_dy, vy_pt_s, animated, allow_collapse)
    }

    /// Ends an active vertical swipe gesture using caller-supplied cumulative delta `dy` and
    /// release velocity `vy_pt_s` (e.g. OS event-clock velocity from `PanEvent`). Returns `true`
    /// when swipe-up dismissal commits; otherwise springs back to `Open` (or snaps immediately
    /// when `!animated`, `reduced_motion`, or already at rest).
    pub fn end_drag_with_velocity(&mut self, dy: f32, vy_pt_s: f32, animated: bool) -> bool {
        self.finish_drag_with_velocity(dy, vy_pt_s, animated, true)
    }

    /// Ends an active vertical swipe gesture. Returns `true` when the gesture commits swipe-up
    /// dismissal (launching collapse with release velocity); otherwise springs back to `Open`.
    pub fn end_drag(&mut self) -> bool {
        self.end_drag_effective(self.raw_drag_y, self.velocity_tracker.velocity(), true, true)
    }

    /// Cancels an active vertical swipe gesture, always returning to `Open` without evaluating
    /// dismissal thresholds (e.g. pointer cancel or mid-drag keyed toast replacement). Pass
    /// `animated = false` on non-animating hosts (e.g. `HostToolkit::Headless`) to settle at rest.
    pub fn cancel_drag(&mut self, animated: bool) {
        if matches!(self.phase, IslandToastPhase::Dragging) {
            self.finish_drag_return(0.0, animated);
        }
    }

    fn is_non_drag_settled(&self) -> bool {
        let fade_done = self.opacity.is_settled(&self.fade_spring)
            && self.content_opacity.is_settled(&self.fade_spring);
        if self.reduced_motion {
            return fade_done;
        }
        fade_done
            && self.center_x.is_settled(&self.expand_spring)
            && self.top_y.is_settled(&self.expand_spring)
            && self.width.is_settled(&self.expand_spring)
            && self.height.is_settled(&self.expand_spring)
            && self.corner_radius.is_settled(&self.expand_spring)
    }

    fn finish_drag_return(&mut self, velocity_y: f32, animated: bool) {
        self.raw_drag_y = 0.0;
        self.drag_origin_raw = 0.0;
        if !animated {
            self.drag_y = SpringState::settled(0.0);
            self.snap_to_rect(self.geom.expanded, 1.0, 1.0);
            self.phase = IslandToastPhase::Open;
            return;
        }
        if self.reduced_motion {
            self.snap_geometry_to(self.geom.expanded);
        } else {
            self.retarget_geometry_to(self.geom.expanded);
        }
        let y0 = self.drag_y.value;
        let snap_drag =
            self.reduced_motion || !y0.is_finite() || y0.abs() <= TOAST_RETURN_SETTLE_PX;
        if snap_drag {
            self.drag_y = SpringState::settled(0.0);
            self.phase = if self.is_non_drag_settled() {
                IslandToastPhase::Open
            } else {
                IslandToastPhase::Expanding
            };
        } else {
            let reverse_band =
                (y0 > 0.0).then_some((RubberBandSpec::APPLE, ISLAND_RUBBER_BAND_VP_PT));
            let launch_v = bounded_toast_return_velocity(y0, velocity_y, reverse_band, 1200.0);
            self.drag_y.retarget(0.0);
            self.drag_y.velocity = launch_v;
            self.phase = IslandToastPhase::Expanding;
        }
    }

    /// Advances all active springs by `dt_s` seconds (zero heap allocations).
    /// Returns `true` while further animation frames are required.
    pub fn step(&mut self, dt_s: f32) -> bool {
        if !matches!(
            self.phase,
            IslandToastPhase::Expanding | IslandToastPhase::Collapsing
        ) {
            return false;
        }
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s.min(0.1)
        } else {
            1.0 / 60.0
        };
        let spec = match self.phase {
            IslandToastPhase::Collapsing => self.collapse_spring,
            _ => self.expand_spring,
        };

        let mut active = false;
        if !self.reduced_motion {
            active |= !self.center_x.step(&spec, dt);
            active |= !self.top_y.step(&spec, dt);
            active |= !self.width.step(&spec, dt);
            active |= !self.height.step(&spec, dt);
            active |= !self.corner_radius.step(&spec, dt);
            active |= !self.drag_y.step(&TOAST_RETURN_SPRING, dt);
        }
        active |= !self.opacity.step(&self.fade_spring, dt);
        active |= !self.content_opacity.step(&self.fade_spring, dt);

        if !active {
            match self.phase {
                IslandToastPhase::Expanding => {
                    self.phase = IslandToastPhase::Open;
                }
                IslandToastPhase::Collapsing => {
                    self.phase = IslandToastPhase::Hidden;
                }
                _ => {}
            }
        }
        active
    }

    /// Evaluates the current render frame snapshot (zero allocations).
    #[must_use]
    pub fn frame(&self) -> IslandToastFrame {
        let w = self.width.value.max(0.0);
        let h = self.height.value.max(0.0);
        let x = self.center_x.value - w * 0.5;
        let y = self.top_y.value + self.drag_y.value;
        let radius = self
            .corner_radius
            .value
            .clamp(0.0, (w.min(h) * 0.5).max(0.0));
        IslandToastFrame {
            x,
            y,
            width: w,
            height: h,
            corner_radius: radius,
            opacity: self.opacity.value.clamp(0.0, 1.0),
            content_opacity: self.content_opacity.value.clamp(0.0, 1.0),
            phase: self.phase,
            anchor: self.geom.anchor,
            content_top_inset: self.geom.content_top_inset,
            mounted: self.is_mounted(),
        }
    }

    #[inline]
    fn retarget_geometry_to(&mut self, r: IslandToastRect) {
        self.center_x.retarget(r.center_x());
        self.top_y.retarget(r.y);
        self.width.retarget(r.width);
        self.height.retarget(r.height);
        self.corner_radius.retarget(r.corner_radius);
    }

    #[inline]
    fn freeze_geometry(&mut self) {
        self.center_x = SpringState::settled(self.center_x.value);
        self.top_y = SpringState::settled(self.top_y.value);
        self.width = SpringState::settled(self.width.value);
        self.height = SpringState::settled(self.height.value);
        self.corner_radius = SpringState::settled(self.corner_radius.value);
    }

    #[inline]
    fn snap_geometry_to(&mut self, r: IslandToastRect) {
        self.center_x = SpringState::settled(r.center_x());
        self.top_y = SpringState::settled(r.y);
        self.width = SpringState::settled(r.width);
        self.height = SpringState::settled(r.height);
        self.corner_radius = SpringState::settled(r.corner_radius);
    }

    #[inline]
    fn snap_to_rect(&mut self, r: IslandToastRect, opacity: f32, content_opacity: f32) {
        self.snap_geometry_to(r);
        self.opacity = SpringState::settled(opacity);
        self.content_opacity = SpringState::settled(content_opacity);
    }
}

#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod tests;
