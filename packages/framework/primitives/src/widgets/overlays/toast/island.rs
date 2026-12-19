//! Zero-allocation spring-morphing geometry & interaction state machine for Island Toasts
//! anchored to hardware display cutouts (Dynamic Island, iPhone / MacBook Pro camera notch,
//! Android punch-hole / waterfall, or top-center floating capsule).
//!
//! Designed strictly for `Copy` stack evaluation (`CountingAlloc`-verified 0 allocations per
//! frame) so 120 Hz spring frames, mid-flight toast retargeting, and swipe-up velocity gestures
//! never allocate on the heap.

use nativeview_abi::{DisplayCutout, DisplayCutoutKind};
use nativeview_interop::SafeAreaInsets;
use nativeview_physics::{
    RubberBandSpec, SpringSpec, SpringState, VelocityTracker, VelocityTrackerConfig,
};

/// Margin around hardware punch-holes / side cutouts when avoiding collisions (logical pt).
pub const CUTOUT_AVOIDANCE_MARGIN_PT: f32 = 8.0;
/// Upward swipe distance threshold that commits dismissal (logical pt).
pub const SWIPE_DISMISS_DISTANCE_PT: f32 = 24.0;
/// Upward fling velocity threshold that commits dismissal (logical pt/s).
pub const SWIPE_DISMISS_VELOCITY_PT_S: f32 = 320.0;
/// Minimum horizontal viewport margin on each side of the expanded toast (logical pt).
pub const VIEWPORT_SIDE_MARGIN_PT: f32 = 12.0;

/// How an Island Toast anchors itself relative to the active [`DisplayCutout`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IslandToastAnchor {
    /// Engulfs and morphs directly out of a top Dynamic Island pill.
    DynamicIsland = 0,
    /// Emerges from and drops cleanly below a top camera notch (iPhone / MacBook Pro).
    TopNotch = 1,
    /// Top-center floating capsule shifted cleanly clear of punch-hole / off-center cutouts.
    FloatingAvoidingCutout = 2,
    /// Standard top-center floating capsule respecting safe-area insets (no hardware cutout).
    #[default]
    FloatingTopCenter = 3,
}

impl IslandToastAnchor {
    /// Stable lowercase identifier for `data-anchor` attributes and tests.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DynamicIsland => "dynamic-island",
            Self::TopNotch => "top-notch",
            Self::FloatingAvoidingCutout => "floating-avoiding-cutout",
            Self::FloatingTopCenter => "floating-top-center",
        }
    }
}

/// Lifecycle phase of an [`IslandToastPhysics`] controller.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IslandToastPhase {
    /// Unmounted and settled at rest.
    #[default]
    Hidden = 0,
    /// Springing open (or retargeting mid-flight) toward the active toast's expanded geometry.
    Expanding = 1,
    /// Settled at the expanded toast geometry.
    Open = 2,
    /// User is interactively swiping vertically.
    Dragging = 3,
    /// Springing back into the cutout / fading out on dismiss or timeout.
    Collapsing = 4,
}

impl IslandToastPhase {
    /// Stable lowercase identifier for `data-phase` attributes and tests.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Expanding => "expanding",
            Self::Open => "open",
            Self::Dragging => "dragging",
            Self::Collapsing => "collapsing",
        }
    }
}

/// Logical-point rectangle with corner radius used for collapsed/expanded island bounds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IslandToastRect {
    /// Left offset in logical points.
    pub x: f32,
    /// Top offset in logical points.
    pub y: f32,
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
    /// Continuous corner / capsule radius in logical points.
    pub corner_radius: f32,
}

impl IslandToastRect {
    /// Horizontal center (`x + width * 0.5`).
    #[inline]
    pub const fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }
}

/// Resolved rest (collapsed) and target (expanded) geometry for an Island Toast.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IslandToastGeometry {
    /// Anchor strategy selected for the active display cutout.
    pub anchor: IslandToastAnchor,
    /// Collapsed / origin rect (exact Dynamic Island pill when present).
    pub collapsed: IslandToastRect,
    /// Target expanded toast rect.
    pub expanded: IslandToastRect,
    /// Extra top padding inside the expanded toast so content stays clear of physical sensors.
    pub content_top_inset: f32,
}

/// Evaluated visual state for one rendered frame of an Island Toast.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IslandToastFrame {
    /// Current left edge in logical points.
    pub x: f32,
    /// Current top edge in logical points (including live drag offset).
    pub y: f32,
    /// Current width in logical points.
    pub width: f32,
    /// Current height in logical points.
    pub height: f32,
    /// Current corner radius in logical points.
    pub corner_radius: f32,
    /// Outer shell opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Inner content opacity (`0.0..=1.0`, fades in slightly after pill expansion starts).
    pub content_opacity: f32,
    /// Active lifecycle phase.
    pub phase: IslandToastPhase,
    /// Active anchor strategy.
    pub anchor: IslandToastAnchor,
    /// Extra top padding inside the shell to keep content below physical camera hardware.
    pub content_top_inset: f32,
    /// Whether the toast node should remain mounted in the overlay tree.
    pub mounted: bool,
}

/// Computes exact collapsed & expanded Island Toast geometry for `cutout`, `safe_area`, and
/// `viewport_width` (zero allocations).
#[must_use]
pub fn resolve_island_geometry(
    cutout: DisplayCutout,
    safe_area: SafeAreaInsets,
    viewport_width: f32,
    desired_width: f32,
    desired_height: f32,
) -> IslandToastGeometry {
    let cutout = cutout.sanitized();
    let safe = safe_area.sanitized();
    let vw = if viewport_width.is_finite() && viewport_width > 0.0 {
        viewport_width
    } else {
        393.0
    };
    let max_w = (vw - VIEWPORT_SIDE_MARGIN_PT * 2.0).max(160.0);
    let base_w = if desired_width.is_finite() && desired_width > 0.0 {
        desired_width
    } else {
        336.0
    };
    let base_h = if desired_height.is_finite() && desired_height > 0.0 {
        desired_height
    } else {
        56.0
    };

    if let Some(top_rect) = cutout.primary_top_rect() {
        match top_rect.cutout_kind() {
            DisplayCutoutKind::DynamicIsland => {
                let collapsed = IslandToastRect {
                    x: top_rect.x,
                    y: top_rect.y,
                    width: top_rect.width,
                    height: top_rect.height,
                    corner_radius: top_rect.corner_radius.max(top_rect.height * 0.5),
                };
                let target_w = base_w
                    .max(top_rect.width + 88.0)
                    .min(max_w.max(top_rect.width));
                let content_top_inset = top_rect.height + 6.0;
                let target_h = (base_h + content_top_inset).max(top_rect.height + 44.0);
                let target_x = (top_rect.center_x() - target_w * 0.5)
                    .clamp(VIEWPORT_SIDE_MARGIN_PT, (vw - target_w - VIEWPORT_SIDE_MARGIN_PT).max(VIEWPORT_SIDE_MARGIN_PT));
                let target_y = top_rect.y;
                let target_radius = if target_h <= 56.0 {
                    target_h * 0.5
                } else {
                    28.0
                };
                return IslandToastGeometry {
                    anchor: IslandToastAnchor::DynamicIsland,
                    collapsed,
                    expanded: IslandToastRect {
                        x: target_x,
                        y: target_y,
                        width: target_w,
                        height: target_h,
                        corner_radius: target_radius,
                    },
                    content_top_inset,
                };
            }
            DisplayCutoutKind::Notch => {
                let collapsed = IslandToastRect {
                    x: top_rect.x,
                    y: top_rect.y,
                    width: top_rect.width,
                    height: top_rect.height,
                    corner_radius: top_rect.corner_radius.max(12.0),
                };
                let target_w = base_w
                    .max(top_rect.width + 48.0)
                    .min(max_w.max(top_rect.width));
                let target_h = base_h.max(54.0);
                let target_x = (top_rect.center_x() - target_w * 0.5)
                    .clamp(VIEWPORT_SIDE_MARGIN_PT, (vw - target_w - VIEWPORT_SIDE_MARGIN_PT).max(VIEWPORT_SIDE_MARGIN_PT));
                let target_y = top_rect.bottom() + CUTOUT_AVOIDANCE_MARGIN_PT;
                let target_radius = (target_h * 0.5).min(24.0);
                return IslandToastGeometry {
                    anchor: IslandToastAnchor::TopNotch,
                    collapsed,
                    expanded: IslandToastRect {
                        x: target_x,
                        y: target_y,
                        width: target_w,
                        height: target_h,
                        corner_radius: target_radius,
                    },
                    content_top_inset: 0.0,
                };
            }
            DisplayCutoutKind::PunchHole | DisplayCutoutKind::Waterfall | DisplayCutoutKind::None => {}
        }
    }

    // Floating top-center capsule (avoiding any punch-hole or side cutout bounding rects).
    let target_w = base_w.min(max_w);
    let target_h = base_h.max(52.0);
    let target_x = ((vw - target_w) * 0.5).max(VIEWPORT_SIDE_MARGIN_PT);
    let mut target_y = safe.top.max(cutout.safe_top).max(12.0) + 8.0;
    let mut avoided = false;
    for rect in cutout.rects() {
        if rect.intersects_with_margin(target_x, target_y, target_w, target_h, CUTOUT_AVOIDANCE_MARGIN_PT) {
            let below = rect.bottom() + CUTOUT_AVOIDANCE_MARGIN_PT;
            if below > target_y {
                target_y = below;
                avoided = true;
            }
        }
    }
    let anchor = if avoided || cutout.has_cutout() {
        IslandToastAnchor::FloatingAvoidingCutout
    } else {
        IslandToastAnchor::FloatingTopCenter
    };
    let collapsed_w = 112.0f32.min(target_w);
    let collapsed_h = 32.0f32;
    let collapsed = IslandToastRect {
        x: ((vw - collapsed_w) * 0.5).max(VIEWPORT_SIDE_MARGIN_PT),
        y: (target_y - 16.0).max(4.0),
        width: collapsed_w,
        height: collapsed_h,
        corner_radius: collapsed_h * 0.5,
    };
    IslandToastGeometry {
        anchor,
        collapsed,
        expanded: IslandToastRect {
            x: target_x,
            y: target_y,
            width: target_w,
            height: target_h,
            corner_radius: (target_h * 0.5).min(24.0),
        },
        content_top_inset: 0.0,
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
        }
    }

    /// Configures reduced-motion preference (`true` swaps spring morphing for in-place cross-fade).
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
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
        matches!(self.phase, IslandToastPhase::Expanding | IslandToastPhase::Collapsing)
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
            self.phase = IslandToastPhase::Open;
            return;
        }

        if self.reduced_motion {
            // Reduced motion: snap geometry immediately and cross-fade opacity in place.
            let prev_opacity = if was_active { self.opacity.value } else { 0.0 };
            self.snap_to_rect(geom.expanded, prev_opacity, if id_changed { 0.2 } else { self.content_opacity.value });
            self.opacity.retarget(1.0);
            self.content_opacity.retarget(1.0);
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.phase = IslandToastPhase::Expanding;
            return;
        }

        if matches!(self.phase, IslandToastPhase::Hidden) {
            let start_opacity = match geom.anchor {
                IslandToastAnchor::DynamicIsland | IslandToastAnchor::TopNotch => 1.0,
                IslandToastAnchor::FloatingAvoidingCutout | IslandToastAnchor::FloatingTopCenter => 0.0,
            };
            self.snap_to_rect(geom.collapsed, start_opacity, 0.0);
        }

        self.center_x.retarget(geom.expanded.center_x());
        self.top_y.retarget(geom.expanded.y);
        self.width.retarget(geom.expanded.width);
        self.height.retarget(geom.expanded.height);
        self.corner_radius.retarget(geom.expanded.corner_radius);
        self.opacity.retarget(1.0);
        self.content_opacity.retarget(1.0);
        self.drag_y.retarget(0.0);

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
                self.center_x.retarget(geom.expanded.center_x());
                self.top_y.retarget(geom.expanded.y);
                self.width.retarget(geom.expanded.width);
                self.height.retarget(geom.expanded.height);
                self.corner_radius.retarget(geom.expanded.corner_radius);
            }
            IslandToastPhase::Collapsing => {
                if !self.reduced_motion {
                    self.center_x.retarget(geom.collapsed.center_x());
                    self.top_y.retarget(geom.collapsed.y);
                    self.width.retarget(geom.collapsed.width);
                    self.height.retarget(geom.collapsed.height);
                    self.corner_radius.retarget(geom.collapsed.corner_radius);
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
            self.phase = IslandToastPhase::Hidden;
            return;
        }
        if self.reduced_motion {
            // Fade out in place without morphing geometry.
            self.opacity.retarget(0.0);
            self.content_opacity.retarget(0.0);
            self.drag_y = SpringState::settled(0.0);
            self.raw_drag_y = 0.0;
            self.phase = IslandToastPhase::Collapsing;
            return;
        }

        // Bake live drag offset into `top_y` so collapse starts seamlessly from finger release.
        self.top_y.value += self.drag_y.value;
        self.drag_y = SpringState::settled(0.0);
        self.raw_drag_y = 0.0;
        if release_velocity_y.is_finite() {
            self.top_y.velocity += release_velocity_y.clamp(-2400.0, 600.0);
        }

        self.center_x.retarget(self.geom.collapsed.center_x());
        self.top_y.retarget(self.geom.collapsed.y);
        self.width.retarget(self.geom.collapsed.width);
        self.height.retarget(self.geom.collapsed.height);
        self.corner_radius.retarget(self.geom.collapsed.corner_radius);
        self.opacity.retarget(0.0);
        self.content_opacity.retarget(0.0);
        self.phase = IslandToastPhase::Collapsing;
    }

    /// Starts an interactive vertical swipe gesture at monotonic timestamp `now_ms`.
    pub fn begin_drag(&mut self, _y: f32, now_ms: u64) {
        if !matches!(self.phase, IslandToastPhase::Open | IslandToastPhase::Expanding) {
            return;
        }
        self.velocity_tracker.start(now_ms);
        self.raw_drag_y = 0.0;
        self.drag_y = SpringState::settled(0.0);
        self.phase = IslandToastPhase::Dragging;
    }

    /// Updates an active vertical swipe gesture (`dy` = cumulative pointer delta from drag start).
    pub fn update_drag(&mut self, dy: f32, _y: f32, now_ms: u64) {
        if !matches!(self.phase, IslandToastPhase::Dragging) || !dy.is_finite() {
            return;
        }
        let step_dy = dy - self.raw_drag_y;
        self.velocity_tracker.record_at(step_dy, now_ms);
        self.raw_drag_y = dy;
        let visual = if dy <= 0.0 {
            dy
        } else {
            // Downward pull resists gently with Apple rubber-band elasticity.
            RubberBandSpec::APPLE.forward(dy, 120.0)
        };
        self.drag_y = SpringState::settled(visual);
    }

    /// Ends an active vertical swipe gesture. Returns `true` when the gesture commits swipe-up
    /// dismissal (launching collapse with release velocity); otherwise springs back to `Open`.
    pub fn end_drag(&mut self) -> bool {
        if !matches!(self.phase, IslandToastPhase::Dragging) {
            return false;
        }
        let vy_pt_s = self.velocity_tracker.velocity();
        let should_dismiss =
            self.raw_drag_y <= -SWIPE_DISMISS_DISTANCE_PT || vy_pt_s <= -SWIPE_DISMISS_VELOCITY_PT_S;
        if should_dismiss {
            self.dismiss(vy_pt_s, true);
            true
        } else {
            self.drag_y.retarget(0.0);
            self.drag_y.velocity = vy_pt_s.clamp(-1200.0, 1200.0);
            self.raw_drag_y = 0.0;
            self.phase = IslandToastPhase::Expanding;
            false
        }
    }

    /// Advances all active springs by `dt_s` seconds (zero heap allocations).
    /// Returns `true` while further animation frames are required.
    pub fn step(&mut self, dt_s: f32) -> bool {
        if !matches!(self.phase, IslandToastPhase::Expanding | IslandToastPhase::Collapsing) {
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
            active |= !self.drag_y.step(&spec, dt);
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
        let radius = self.corner_radius.value.clamp(0.0, (w.min(h) * 0.5).max(0.0));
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
    fn snap_to_rect(&mut self, r: IslandToastRect, opacity: f32, content_opacity: f32) {
        self.center_x = SpringState::settled(r.center_x());
        self.top_y = SpringState::settled(r.y);
        self.width = SpringState::settled(r.width);
        self.height = SpringState::settled(r.height);
        self.corner_radius = SpringState::settled(r.corner_radius);
        self.opacity = SpringState::settled(opacity);
        self.content_opacity = SpringState::settled(content_opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_dynamic_island_notch_punch_hole_and_none() {
        let di = DisplayCutout::dynamic_island(393.0);
        let di_geom = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 340.0, 56.0);
        assert_eq!(di_geom.anchor, IslandToastAnchor::DynamicIsland);
        assert_eq!(di_geom.collapsed.width, 126.0);
        assert_eq!(di_geom.collapsed.height, 37.0);
        assert_eq!(di_geom.expanded.y, di_geom.collapsed.y);
        assert!(di_geom.content_top_inset >= 37.0);

        let notch = DisplayCutout::macbook_notch(1280.0);
        let notch_geom = resolve_island_geometry(notch, SafeAreaInsets::new(37.0, 0.0, 0.0, 0.0), 1280.0, 340.0, 56.0);
        assert_eq!(notch_geom.anchor, IslandToastAnchor::TopNotch);
        assert!(notch_geom.expanded.y >= 37.0 + CUTOUT_AVOIDANCE_MARGIN_PT);

        let ph = DisplayCutout::android_punch_hole(412.0);
        let ph_geom = resolve_island_geometry(ph, SafeAreaInsets::new(24.0, 0.0, 0.0, 0.0), 412.0, 340.0, 56.0);
        assert_eq!(ph_geom.anchor, IslandToastAnchor::FloatingAvoidingCutout);
        let ph_rect = ph.rects()[0];
        assert!(
            !ph_rect.intersects_with_margin(
                ph_geom.expanded.x,
                ph_geom.expanded.y,
                ph_geom.expanded.width,
                ph_geom.expanded.height,
                0.0,
            ),
            "floating toast must not collide with Android punch-hole rect"
        );

        let none_geom = resolve_island_geometry(DisplayCutout::NONE, SafeAreaInsets::ZERO, 1280.0, 340.0, 56.0);
        assert_eq!(none_geom.anchor, IslandToastAnchor::FloatingTopCenter);
        assert!((none_geom.expanded.x - (1280.0 - 340.0) * 0.5).abs() < 0.01);
    }

    #[test]
    fn spring_morph_mid_flight_retargeting_and_swipe_up_dismiss() {
        let di = DisplayCutout::dynamic_island(393.0);
        let geom1 = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 320.0, 52.0);
        let geom2 = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 356.0, 82.0);

        let mut phys = IslandToastPhysics::new();
        phys.present(1, geom1, true);
        assert_eq!(phys.phase(), IslandToastPhase::Expanding);
        assert_eq!(phys.frame().width, 126.0);

        // Step 4 frames (~66ms) — mid-flight!
        for _ in 0..4 {
            assert!(phys.step(1.0 / 60.0));
        }
        let mid_w = phys.frame().width;
        assert!(mid_w > 126.0 && mid_w < geom1.expanded.width);

        // Retarget to toast 2 mid-flight: width must continue smoothly without jumping back to 126pt!
        phys.present(2, geom2, true);
        assert_eq!(phys.active_id(), Some(2));
        assert!((phys.frame().width - mid_w).abs() < 0.01);

        // Step until settled Open.
        for _ in 0..180 {
            if !phys.step(1.0 / 60.0) {
                break;
            }
        }
        assert_eq!(phys.phase(), IslandToastPhase::Open);
        assert!((phys.frame().width - geom2.expanded.width).abs() < 1.0);

        // Swipe up past threshold -> launches collapse back to Dynamic Island pill.
        phys.begin_drag(80.0, 0);
        phys.update_drag(-15.0, 65.0, 16);
        phys.update_drag(-36.0, 44.0, 32);
        assert!(phys.end_drag());
        assert_eq!(phys.phase(), IslandToastPhase::Collapsing);

        for _ in 0..180 {
            if !phys.step(1.0 / 60.0) {
                break;
            }
        }
        assert_eq!(phys.phase(), IslandToastPhase::Hidden);
        assert!(!phys.is_mounted());
    }

    #[test]
    fn reduced_motion_crossfades_in_place_without_morphing_geometry() {
        let di = DisplayCutout::dynamic_island(393.0);
        let geom = resolve_island_geometry(di, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), 393.0, 340.0, 60.0);

        let mut phys = IslandToastPhysics::new();
        phys.set_reduced_motion(true);
        phys.present(1, geom, true);
        assert_eq!(phys.frame().width, geom.expanded.width);
        assert_eq!(phys.frame().height, geom.expanded.height);
        assert_eq!(phys.frame().opacity, 0.0);

        for _ in 0..90 {
            if !phys.step(1.0 / 60.0) {
                break;
            }
        }
        assert_eq!(phys.phase(), IslandToastPhase::Open);
        assert!((phys.frame().opacity - 1.0).abs() < 0.02);

        phys.dismiss(0.0, true);
        assert_eq!(phys.frame().width, geom.expanded.width, "reduced motion must not shrink geometry");
        for _ in 0..90 {
            if !phys.step(1.0 / 60.0) {
                break;
            }
        }
        assert_eq!(phys.phase(), IslandToastPhase::Hidden);
    }
}
