//! Zero-allocation interactive edge-swipe back gesture state machine ([`InteractiveBackGesture`])
//! for iOS-style leading-edge swipe-back and Android 14+ predictive-back visual preview.
//!
//! Designed as a pure `Copy` stack state machine with zero heap allocations on pointer down,
//! move, commit, and cancel transitions so it can run directly inside `PointerMove` handlers
//! without triggering allocations or interfering with vertical scrolling near the screen edge.

/// Configuration for [`InteractiveBackGesture`] edge-band detection, axis locking, commit
/// thresholds, RTL mirroring, and underlay parallax.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeSwipeConfig {
    /// Leading-edge activation band width in logical pixels (dp). Defaults to `28.0`.
    pub edge_width: f32,
    /// Minimum horizontal displacement before locking the gesture as a back swipe (dp).
    /// Vertical movement exceeding horizontal movement before this slop aborts the gesture so
    /// vertical scroll containers near the edge keep working normally. Defaults to `8.0`.
    pub drag_slop: f32,
    /// Normalized progress threshold (`0.0..=1.0`) at release that commits the pop. Defaults to `0.35`.
    pub commit_progress: f32,
    /// Release velocity threshold in logical pixels per second (`dp/s`) toward pop that commits
    /// even when `progress < commit_progress`. Defaults to `500.0`.
    pub commit_velocity: f32,
    /// When `true`, mirrors the active edge to the right edge (`x >= viewport_width - edge_width`)
    /// and expects a right-to-left swipe for RTL layouts. Defaults to `false`.
    pub rtl: bool,
    /// When `true`, suppresses interactive translation and parallax (respecting system
    /// `prefers-reduced-motion`) while still allowing threshold/velocity-based commit.
    pub reduced_motion: bool,
    /// Underlay parallax ratio (`0.0..=1.0`) shifting the previous route from
    /// `-parallax_ratio * viewport_width` to `0.0` (mirrored in RTL). Defaults to `0.30`.
    pub parallax_ratio: f32,
    /// Maximum alpha (`0.0..=1.0`) of the dimming scrim over the previous route at `progress = 0`.
    /// Fades linearly to `0.0` as `progress -> 1.0`. Defaults to `0.25`.
    pub scrim_max_alpha: f32,
}

impl Default for EdgeSwipeConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl EdgeSwipeConfig {
    /// Creates an [`EdgeSwipeConfig`] with platform defaults (`28dp` edge, `35%` commit, `500dp/s`).
    #[inline]
    pub const fn new() -> Self {
        Self {
            edge_width: 28.0,
            drag_slop: 8.0,
            commit_progress: 0.35,
            commit_velocity: 500.0,
            rtl: false,
            reduced_motion: false,
            parallax_ratio: 0.30,
            scrim_max_alpha: 0.25,
        }
    }

    /// Sets the leading-edge activation band width in dp.
    #[inline]
    pub const fn edge_width(mut self, width: f32) -> Self {
        self.edge_width = width;
        self
    }

    /// Sets the horizontal drag slop in dp required before locking the gesture.
    #[inline]
    pub const fn drag_slop(mut self, slop: f32) -> Self {
        self.drag_slop = slop;
        self
    }

    /// Sets the normalized progress threshold (`0.0..=1.0`) required to commit on release.
    #[inline]
    pub const fn commit_progress(mut self, progress: f32) -> Self {
        self.commit_progress = progress;
        self
    }

    /// Sets the release velocity threshold (`dp/s`) toward pop required to commit a fast flick.
    #[inline]
    pub const fn commit_velocity(mut self, velocity: f32) -> Self {
        self.commit_velocity = velocity;
        self
    }

    /// Enables or disables RTL edge/direction mirroring.
    #[inline]
    pub const fn rtl(mut self, rtl: bool) -> Self {
        self.rtl = rtl;
        self
    }

    /// Enables or disables reduced-motion mode (zero interactive translation).
    #[inline]
    pub const fn reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        self
    }

    /// Sets the underlay parallax ratio (`0.0..=1.0`).
    #[inline]
    pub const fn parallax_ratio(mut self, ratio: f32) -> Self {
        self.parallax_ratio = ratio;
        self
    }

    /// Sets the maximum scrim alpha (`0.0..=1.0`) over the previous route.
    #[inline]
    pub const fn scrim_max_alpha(mut self, alpha: f32) -> Self {
        self.scrim_max_alpha = alpha;
        self
    }
}

/// Current lifecycle phase of [`InteractiveBackGesture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgeSwipePhase {
    /// No edge gesture is active.
    #[default]
    Idle,
    /// Pointer touched down inside the edge band; awaiting horizontal dominance past `drag_slop`.
    Pending,
    /// Horizontal edge-back drag is actively locked and updating visual progress.
    Dragging,
}

/// Per-frame visual preview values derived from an active back gesture (`0` heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeSwipeVisual {
    /// Clamped normalized completion progress in `0.0..=1.0`.
    pub progress: f32,
    /// Horizontal translation in dp applied to the active (top) route (`0.0` under `reduced_motion`).
    pub active_translate_x: f32,
    /// Horizontal parallax translation in dp applied to the underlying previous route
    /// (`0.0` under `reduced_motion`).
    pub underlay_translate_x: f32,
    /// Opacity (`0.0..=1.0`) of the dimming scrim painted above the previous route.
    pub scrim_alpha: f32,
}

/// Result returned by each [`InteractiveBackGesture`] transition method.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgeSwipeOutcome {
    /// Event did not start or affect an edge-back gesture (leave normal input/scrolling untouched).
    Ignored,
    /// Pointer is armed inside the edge band; waiting to exceed `drag_slop` along the back axis.
    Pending,
    /// Gesture is actively dragging (or updated externally) with fresh visual preview values.
    Updated(EdgeSwipeVisual),
    /// Gesture released past threshold/velocity and should commit a synchronous router pop.
    Committed,
    /// Gesture was cancelled or released below threshold and should snap back to the current route.
    Cancelled,
}

/// Zero-allocation stack state machine tracking an interactive leading-edge swipe-back gesture
/// (iOS `UIScreenEdgePanGestureRecognizer` semantics) and external predictive-back progress
/// (Android 14+ `OnBackAnimationCallback`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InteractiveBackGesture {
    config: EdgeSwipeConfig,
    phase: EdgeSwipePhase,
    pointer_id: u32,
    start_x: f32,
    start_y: f32,
    last_x: f32,
    last_timestamp_us: u64,
    viewport_width: f32,
    progress: f32,
    velocity_dp_s: f32,
    pub(crate) release: (f32, f32),
}

impl Default for InteractiveBackGesture {
    #[inline]
    fn default() -> Self {
        Self::new(EdgeSwipeConfig::default())
    }
}

impl InteractiveBackGesture {
    /// Creates a new idle [`InteractiveBackGesture`] with `config`.
    #[inline]
    pub const fn new(config: EdgeSwipeConfig) -> Self {
        Self {
            config,
            phase: EdgeSwipePhase::Idle,
            pointer_id: 0,
            start_x: 0.0,
            start_y: 0.0,
            last_x: 0.0,
            last_timestamp_us: 0,
            viewport_width: 0.0,
            progress: 0.0,
            velocity_dp_s: 0.0,
            release: (0.0, 0.0),
        }
    }

    /// Returns the active [`EdgeSwipeConfig`].
    #[inline]
    pub const fn config(&self) -> EdgeSwipeConfig {
        self.config
    }

    /// Replaces the configuration (e.g. when layout direction or `prefers-reduced-motion` changes).
    #[inline]
    pub fn set_config(&mut self, config: EdgeSwipeConfig) {
        self.config = config;
    }

    /// Returns the current [`EdgeSwipePhase`].
    #[inline]
    pub const fn phase(&self) -> EdgeSwipePhase {
        self.phase
    }

    /// Returns `true` when the gesture has locked horizontally and is actively dragging.
    #[inline]
    pub const fn is_dragging(&self) -> bool {
        matches!(self.phase, EdgeSwipePhase::Dragging)
    }

    /// Returns the current clamped progress (`0.0..=1.0`), or `0.0` when idle.
    #[inline]
    pub const fn progress(&self) -> f32 {
        self.progress
    }

    /// Returns the latest smoothed horizontal velocity toward pop in `dp/s`.
    #[inline]
    pub const fn velocity_dp_s(&self) -> f32 {
        self.velocity_dp_s
    }

    /// Computes [`EdgeSwipeVisual`] for the current progress and viewport width.
    #[inline]
    pub fn visual(&self) -> EdgeSwipeVisual {
        self.visual_for(self.progress, self.viewport_width)
    }

    #[inline]
    pub(crate) fn visual_for(&self, progress: f32, viewport_width: f32) -> EdgeSwipeVisual {
        let p = clamp_unit(progress);
        if self.config.reduced_motion || !viewport_width.is_finite() || viewport_width <= 0.0 {
            return EdgeSwipeVisual {
                progress: p,
                active_translate_x: 0.0,
                underlay_translate_x: 0.0,
                scrim_alpha: 0.0,
            };
        }
        let dir = if self.config.rtl { -1.0 } else { 1.0 };
        let parallax = clamp_unit(self.config.parallax_ratio);
        let scrim_max = clamp_unit(self.config.scrim_max_alpha);
        EdgeSwipeVisual {
            progress: p,
            active_translate_x: dir * p * viewport_width,
            underlay_translate_x: -dir * (1.0 - p) * parallax * viewport_width,
            scrim_alpha: (1.0 - p) * scrim_max,
        }
    }

    /// Resets the state machine back to [`EdgeSwipePhase::Idle`].
    #[inline]
    pub fn reset(&mut self) {
        self.phase = EdgeSwipePhase::Idle;
        self.pointer_id = 0;
        self.start_x = 0.0;
        self.start_y = 0.0;
        self.last_x = 0.0;
        self.last_timestamp_us = 0;
        self.progress = 0.0;
        self.velocity_dp_s = 0.0;
    }

    /// Handles a `PointerDown` event at `(x, y)` inside a viewport of `viewport_width` dp.
    ///
    /// Arms the gesture (`EdgeSwipeOutcome::Pending`) only when `can_pop` is `true`, `viewport_width`
    /// is finite and positive, and `x` lies within the leading edge band (`[0, edge_width]` in LTR,
    /// `[viewport_width - edge_width, viewport_width]` in RTL).
    pub fn pointer_down(
        &mut self,
        pointer_id: u32,
        x: f32,
        y: f32,
        viewport_width: f32,
        timestamp_us: u64,
        can_pop: bool,
    ) -> EdgeSwipeOutcome {
        if !can_pop
            || self.phase != EdgeSwipePhase::Idle
            || !x.is_finite()
            || !y.is_finite()
            || !viewport_width.is_finite()
            || viewport_width <= 0.0
        {
            return EdgeSwipeOutcome::Ignored;
        }
        let edge = self.config.edge_width.max(0.0).min(viewport_width);
        let in_edge_band = if self.config.rtl {
            x >= viewport_width - edge && x <= viewport_width
        } else {
            x >= 0.0 && x <= edge
        };
        if !in_edge_band {
            return EdgeSwipeOutcome::Ignored;
        }
        self.phase = EdgeSwipePhase::Pending;
        self.pointer_id = pointer_id;
        self.start_x = x;
        self.start_y = y;
        self.last_x = x;
        self.last_timestamp_us = timestamp_us;
        self.viewport_width = viewport_width;
        self.progress = 0.0;
        self.velocity_dp_s = 0.0;
        EdgeSwipeOutcome::Pending
    }

    /// Handles a `PointerMove` event for `pointer_id`.
    pub fn pointer_move(
        &mut self,
        pointer_id: u32,
        x: f32,
        y: f32,
        timestamp_us: u64,
    ) -> EdgeSwipeOutcome {
        if self.phase == EdgeSwipePhase::Idle
            || pointer_id != self.pointer_id
            || !x.is_finite()
            || !y.is_finite()
        {
            return EdgeSwipeOutcome::Ignored;
        }

        let dx_toward_pop = if self.config.rtl {
            self.start_x - x
        } else {
            x - self.start_x
        };
        let abs_dx = (x - self.start_x).abs();
        let abs_dy = (y - self.start_y).abs();
        let slop = self.config.drag_slop.max(0.0);

        if self.phase == EdgeSwipePhase::Pending {
            if abs_dx < slop && abs_dy < slop {
                self.update_velocity(x, timestamp_us);
                return EdgeSwipeOutcome::Pending;
            }
            // Abort when vertical scroll dominates or user drags away from the pop direction.
            if abs_dy > abs_dx || dx_toward_pop <= 0.0 {
                self.reset();
                return EdgeSwipeOutcome::Ignored;
            }
            self.phase = EdgeSwipePhase::Dragging;
        }

        self.update_velocity(x, timestamp_us);
        self.progress = if self.viewport_width > 0.0 {
            clamp_unit(dx_toward_pop / self.viewport_width)
        } else {
            0.0
        };
        EdgeSwipeOutcome::Updated(self.visual())
    }

    /// Handles a `PointerUp` event for `pointer_id`, deciding between [`EdgeSwipeOutcome::Committed`]
    /// and [`EdgeSwipeOutcome::Cancelled`] (or [`EdgeSwipeOutcome::Ignored`] if never locked).
    pub fn pointer_up(
        &mut self,
        pointer_id: u32,
        x: f32,
        _y: f32,
        timestamp_us: u64,
    ) -> EdgeSwipeOutcome {
        if self.phase == EdgeSwipePhase::Idle || pointer_id != self.pointer_id {
            return EdgeSwipeOutcome::Ignored;
        }
        if self.phase == EdgeSwipePhase::Pending {
            self.reset();
            return EdgeSwipeOutcome::Ignored;
        }

        if x.is_finite() {
            let dx_toward_pop = if self.config.rtl {
                self.start_x - x
            } else {
                x - self.start_x
            };
            self.update_velocity(x, timestamp_us);
            if self.viewport_width > 0.0 {
                self.progress = clamp_unit(dx_toward_pop / self.viewport_width);
            }
        }

        let progress_threshold = clamp_unit(self.config.commit_progress);
        let velocity_threshold = self.config.commit_velocity.max(0.0);
        // Require positive progress to avoid committing an accidental zero-distance flick.
        let commit = self.progress > 0.0
            && (self.progress >= progress_threshold
                || (velocity_threshold > 0.0 && self.velocity_dp_s >= velocity_threshold));
        self.release = (self.progress, self.velocity_dp_s);
        self.reset();
        if commit {
            EdgeSwipeOutcome::Committed
        } else {
            EdgeSwipeOutcome::Cancelled
        }
    }

    /// Cancels an active gesture (e.g. OS interruption or pointer loss).
    pub fn pointer_cancel(&mut self, pointer_id: u32) -> EdgeSwipeOutcome {
        if self.phase == EdgeSwipePhase::Idle || pointer_id != self.pointer_id {
            return EdgeSwipeOutcome::Ignored;
        }
        let was_dragging = self.phase == EdgeSwipePhase::Dragging;
        self.reset();
        if was_dragging {
            EdgeSwipeOutcome::Cancelled
        } else {
            EdgeSwipeOutcome::Ignored
        }
    }

    /// Applies an external predictive-back progress update (`0.0..=1.0`, e.g. from Android 14+
    /// `OnBackAnimationCallback.onBackProgressed`) using the same visual math.
    pub fn set_external_progress(
        &mut self,
        progress: f32,
        viewport_width: f32,
        can_pop: bool,
    ) -> EdgeSwipeOutcome {
        if !can_pop || !progress.is_finite() {
            if self.phase != EdgeSwipePhase::Idle {
                self.reset();
                return EdgeSwipeOutcome::Cancelled;
            }
            return EdgeSwipeOutcome::Ignored;
        }
        self.viewport_width = if viewport_width.is_finite() && viewport_width > 0.0 {
            viewport_width
        } else {
            self.viewport_width
        };
        self.phase = EdgeSwipePhase::Dragging;
        self.progress = clamp_unit(progress);
        self.velocity_dp_s = 0.0;
        EdgeSwipeOutcome::Updated(self.visual())
    }

    #[inline]
    fn update_velocity(&mut self, x: f32, timestamp_us: u64) {
        let dt_us = timestamp_us.saturating_sub(self.last_timestamp_us);
        if dt_us > 0 {
            let step_dx = if self.config.rtl {
                self.last_x - x
            } else {
                x - self.last_x
            };
            let inst = step_dx * (1_000_000.0 / dt_us as f32);
            if inst.is_finite() {
                self.velocity_dp_s = if self.velocity_dp_s == 0.0 {
                    inst
                } else {
                    self.velocity_dp_s * 0.4 + inst * 0.6
                };
            }
        }
        self.last_x = x;
        self.last_timestamp_us = timestamp_us;
    }
}

#[inline]
fn clamp_unit(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else if v >= 1.0 {
        1.0
    } else {
        v
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragAxis {
    SheetDown,
    DrawerLeading { rtl: bool },
}

/// Zero-allocation drag recognizer for `RoutePresentation::Sheet` (downward vertical drag) and
/// `RoutePresentation::Drawer` (horizontal drag toward the leading edge in LTR/RTL).
#[derive(Clone, Copy, Default)]
pub(crate) struct PresentationDrag {
    axis: Option<DragAxis>,
    pub(crate) dragging: bool,
    pointer_id: u32,
    start_x: f32,
    start_y: f32,
    last_pos: f32,
    last_ts_us: u64,
    span: f32,
    pub(crate) velocity_dp_s: f32,
    pub(crate) release: (f32, f32),
}

impl PresentationDrag {
    pub(crate) fn reset(&mut self) {
        self.axis = None;
        self.dragging = false;
        self.velocity_dp_s = 0.0;
    }

    pub(crate) fn is_armed(&self) -> bool { self.axis.is_some() }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn down(&mut self, axis: DragAxis, pointer_id: u32, x: f32, y: f32, span: f32, ts_us: u64, allowed: bool) -> EdgeSwipeOutcome {
        self.reset();
        if !allowed || !span.is_finite() || span <= 0.0 { return EdgeSwipeOutcome::Ignored; }
        self.axis = Some(axis);
        self.pointer_id = pointer_id;
        self.start_x = x;
        self.start_y = y;
        self.last_pos = if matches!(axis, DragAxis::SheetDown) { y } else { x };
        self.last_ts_us = ts_us;
        self.span = span;
        EdgeSwipeOutcome::Pending
    }

    fn delta_along(&self, x: f32, y: f32) -> (f32, f32) {
        match self.axis {
            Some(DragAxis::SheetDown) => (y - self.start_y, (x - self.start_x).abs()),
            Some(DragAxis::DrawerLeading { rtl: false }) => (self.start_x - x, (y - self.start_y).abs()),
            Some(DragAxis::DrawerLeading { rtl: true }) => (x - self.start_x, (y - self.start_y).abs()),
            None => (0.0, 0.0),
        }
    }

    fn step_velocity(&mut self, pos: f32, ts_us: u64) {
        let sign = if matches!(self.axis, Some(DragAxis::DrawerLeading { rtl: false })) { -1.0 } else { 1.0 };
        if ts_us > self.last_ts_us {
            let dt = (ts_us - self.last_ts_us) as f32 / 1_000_000.0;
            if dt > 0.0 {
                self.velocity_dp_s = 0.6 * (sign * (pos - self.last_pos) / dt) + 0.4 * self.velocity_dp_s;
            }
        }
        self.last_pos = pos;
        self.last_ts_us = ts_us;
    }

    pub(crate) fn move_ptr(&mut self, cfg: EdgeSwipeConfig, pointer_id: u32, x: f32, y: f32, ts_us: u64) -> EdgeSwipeOutcome {
        let Some(axis) = self.axis.filter(|_| self.pointer_id == pointer_id) else {
            return EdgeSwipeOutcome::Ignored;
        };
        let (primary, cross) = self.delta_along(x, y);
        let pos = if matches!(axis, DragAxis::SheetDown) { y } else { x };
        if !self.dragging {
            if primary <= -cfg.drag_slop || (cross > cfg.drag_slop && cross > primary.abs()) {
                self.reset();
                return EdgeSwipeOutcome::Ignored;
            }
            if primary < cfg.drag_slop { return EdgeSwipeOutcome::Pending; }
            self.dragging = true;
            self.last_pos = pos;
            self.last_ts_us = ts_us;
        } else {
            self.step_velocity(pos, ts_us);
        }
        let p = clamp_unit(primary / self.span);
        EdgeSwipeOutcome::Updated(EdgeSwipeVisual {
            progress: p,
            active_translate_x: 0.0,
            underlay_translate_x: 0.0,
            scrim_alpha: (1.0 - p) * clamp_unit(cfg.scrim_max_alpha),
        })
    }

    pub(crate) fn up(&mut self, cfg: EdgeSwipeConfig, pointer_id: u32, x: f32, y: f32, ts_us: u64) -> EdgeSwipeOutcome {
        let Some(axis) = self.axis.filter(|_| self.pointer_id == pointer_id) else {
            return EdgeSwipeOutcome::Ignored;
        };
        if !self.dragging {
            self.reset();
            return EdgeSwipeOutcome::Ignored;
        }
        let pos = if matches!(axis, DragAxis::SheetDown) { y } else { x };
        self.step_velocity(pos, ts_us);
        let p = clamp_unit(self.delta_along(x, y).0 / self.span);
        let speed = self.velocity_dp_s;
        self.release = (p, speed);
        self.reset();
        if p >= cfg.commit_progress
            || (cfg.commit_velocity > 0.0 && p > 0.0 && speed >= cfg.commit_velocity)
        {
            EdgeSwipeOutcome::Committed
        } else {
            EdgeSwipeOutcome::Cancelled
        }
    }

    pub(crate) fn cancel(&mut self, pointer_id: u32) -> EdgeSwipeOutcome {
        if self.axis.is_none() || self.pointer_id != pointer_id { return EdgeSwipeOutcome::Ignored; }
        let was_dragging = self.dragging;
        self.reset();
        if was_dragging { EdgeSwipeOutcome::Cancelled } else { EdgeSwipeOutcome::Ignored }
    }
}
