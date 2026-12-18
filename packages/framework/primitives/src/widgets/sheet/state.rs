//! Pure, zero-allocation headless state machine ([`SheetState`]) for edge-anchored sheets with
//! multi-detent sizing, closed-form spring physics, rubber-band overscroll, velocity projection,
//! axis-locked scroll handoff, and `prefers-reduced-motion` cross-fade support.

use nativeview_physics::{RubberBandSpec, SpringSpec, SpringState};
use nativeview_tables::LayoutDirection;

use super::edge::{SheetDetent, SheetEdge, MIN_SHEET_EXTENT_PX};

const EPS: f32 = 1e-4;
/// Maximum number of inline detents stored without heap allocation.
pub const MAX_SHEET_DETENTS: usize = 8;
/// Default touch slop (logical px) before locking drag vs inner-scroll axis.
pub const DEFAULT_AXIS_LOCK_SLOP_PX: f32 = 6.0;
/// Default flick velocity threshold (logical px/s) along the dismiss axis.
pub const DEFAULT_FLICK_VELOCITY_PX_S: f32 = 600.0;
/// Default projection time (seconds) for velocity-assisted snap/dismiss decisions.
pub const DEFAULT_PROJECTION_TIME_S: f32 = 0.16;
/// Default dismissal progress threshold below which releasing a drag dismisses the sheet.
pub const DEFAULT_DISMISS_PROGRESS_THRESHOLD: f32 = 0.5;
/// Reduced-motion cross-fade duration in seconds.
pub const REDUCED_MOTION_FADE_S: f32 = 0.12;

/// Lifecycle phase of a [`SheetState`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SheetLifecycleState {
    /// Fully closed and unmounted (`progress == 0.0`).
    #[default]
    Closed = 0,
    /// Springing open toward `progress == 1.0`.
    Opening = 1,
    /// Resting open at the active detent (`progress == 1.0`).
    Open = 2,
    /// Actively scrubbed by a pointer/touch drag gesture.
    Dragging = 3,
    /// Springing closed toward `progress == 0.0`.
    Closing = 4,
}

impl SheetLifecycleState {
    /// Canonical lowercase phase token (`"closed"`, `"opening"`, `"open"`, `"dragging"`, `"closing"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Opening => "opening",
            Self::Open => "open",
            Self::Dragging => "dragging",
            Self::Closing => "closing",
        }
    }
}

/// Axis lock decision resolved after the pointer moves past [`DEFAULT_AXIS_LOCK_SLOP_PX`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AxisLock {
    #[default]
    Undecided = 0,
    SheetAxis = 1,
    CrossAxis = 2,
}

/// Outcome of routing a drag update through [`SheetState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragHandoff {
    /// The sheet absorbed part or all of the drag gesture (plus any overflow passed to inner scroll).
    SheetMoved {
        /// Current normalized extent fraction (`extent_px / viewport_extent`).
        height_fraction: f32,
        /// Current normalized open progress (`0.0..=1.0`, scrubbed 1:1 with presenter effects).
        progress: f32,
        /// Drag delta consumed by moving/resizing the sheet along its edge axis.
        consumed_delta: f32,
        /// Remaining delta forwarded to inner content scrolling.
        remaining_scroll_delta: f32,
    },
    /// The drag gesture was handed off entirely to inner content scrolling.
    InnerScroll {
        /// Scroll delta along the sheet's edge axis forwarded to inner content.
        delta: f32,
    },
}

/// Resolution returned by [`SheetState::end_drag`] / keyboard detent navigation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SheetSnapOutcome {
    /// Sheet settled (or began springing) toward a configured detent.
    Snapped {
        /// Index into [`SheetState::detents`].
        index: usize,
        /// Target [`SheetDetent`].
        detent: SheetDetent,
        /// Resolved viewport fraction of the target detent.
        fraction: f32,
    },
    /// Sheet was dismissed (either immediately or via closing spring).
    Dismissed,
}

/// Default crisp, low-overshoot spring tuned for edge-anchored sheets (`~360 ms`, `bounce = 0.04`).
#[inline]
pub fn default_sheet_spring() -> SpringSpec {
    SpringSpec::from_duration_bounce(0.36, 0.04)
}

/// Configuration for [`SheetState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetConfig {
    /// Anchored logical edge (`Bottom`, `Top`, `Leading`, `Trailing`).
    pub edge: SheetEdge,
    /// Whether dragging/flicking past the lowest detent or close requests can dismiss the sheet.
    pub dismissible: bool,
    /// Spring parameters used for open, close, and detent snap animations.
    pub spring: SpringSpec,
    /// Rubber-band resistance when dragging past the open limit (or below min when non-dismissible).
    pub rubber_band: RubberBandSpec,
    /// Velocity threshold (logical px/s) along the dismiss axis that triggers a flick snap/dismiss.
    pub flick_velocity_threshold: f32,
    /// Progress threshold below which releasing below the lowest detent dismisses.
    pub dismiss_progress_threshold: f32,
    /// Velocity projection horizon (seconds) used when predicting release landing position.
    pub projection_time_s: f32,
}

impl Default for SheetConfig {
    fn default() -> Self {
        Self {
            edge: SheetEdge::Bottom,
            dismissible: true,
            spring: default_sheet_spring(),
            rubber_band: RubberBandSpec::APPLE,
            flick_velocity_threshold: DEFAULT_FLICK_VELOCITY_PX_S,
            dismiss_progress_threshold: DEFAULT_DISMISS_PROGRESS_THRESHOLD,
            projection_time_s: DEFAULT_PROJECTION_TIME_S,
        }
    }
}

/// Zero-allocation headless state machine for an edge-anchored sheet.
///
/// Tracks detents, interactive edge-axis drag with rubber-banding & velocity projection,
/// axis-locked inner-scroll handoff, closed-form spring animations (`progress` and `extent_px`),
/// and `prefers-reduced-motion` cross-fade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetState {
    config: SheetConfig,
    detents: [SheetDetent; MAX_SHEET_DETENTS],
    detent_len: u8,
    active_index: usize,
    viewport_extent: f32,
    content_extent: Option<f32>,
    /// Current rendered sheet extent in logical px along the edge axis.
    extent_px: f32,
    /// Signed dismiss-axis slide offset in logical px (`0` = resting at active extent,
    /// `> 0` = sliding off-screen toward dismiss, `< 0` = rubber-banded overscroll past open limit).
    slide_offset_px: f32,
    /// Normalized open progress in `0.0..=1.0` (`0` = closed, `1` = fully open).
    progress: f32,
    /// Spring driving `progress` (`0.0 <-> 1.0`).
    progress_spring: SpringState,
    /// Spring driving `extent_px` between detents.
    extent_spring: SpringState,
    /// Spring driving `slide_offset_px` back to `0.0` (e.g. from rubber-band overscroll).
    overscroll_spring: SpringState,
    /// Whether the target logical state is open.
    open: bool,
    /// Current lifecycle phase.
    lifecycle: SheetLifecycleState,
    /// Whether `prefers-reduced-motion` is active.
    reduced_motion: bool,
    /// Whether a pointer drag is currently active.
    dragging: bool,
    /// Drag start extent (px) for drift-free drag tracking.
    drag_start_extent_px: f32,
    /// Drag start progress for drift-free drag tracking.
    drag_start_progress: f32,
    /// Whether drag started on an explicit handle (bypasses axis-lock & scroll deferral).
    drag_from_handle: bool,
    /// Current drag axis lock.
    axis_lock: AxisLock,
}

impl SheetState {
    /// Creates a new sheet state for `edge`, `detents` (sorted ascending by resolved extent),
    /// `initial_detent`, and `viewport_extent` along the sheet's edge axis.
    pub fn new(
        edge: SheetEdge,
        detents: &[SheetDetent],
        initial_detent: usize,
        viewport_extent: f32,
    ) -> Self {
        let vp = sanitize_viewport(viewport_extent);
        let mut this = Self {
            config: SheetConfig { edge, ..SheetConfig::default() },
            detents: [SheetDetent::Half; MAX_SHEET_DETENTS],
            detent_len: 0,
            active_index: 0,
            viewport_extent: vp,
            content_extent: None,
            extent_px: vp * 0.5,
            slide_offset_px: 0.0,
            progress: 0.0,
            progress_spring: SpringState::settled(0.0),
            extent_spring: SpringState::settled(vp * 0.5),
            overscroll_spring: SpringState::settled(0.0),
            open: false,
            lifecycle: SheetLifecycleState::Closed,
            reduced_motion: false,
            dragging: false,
            drag_start_extent_px: vp * 0.5,
            drag_start_progress: 1.0,
            drag_from_handle: false,
            axis_lock: AxisLock::Undecided,
        };
        this.set_detents_sorted(detents);
        let idx = initial_detent.min(this.detent_count().saturating_sub(1));
        this.active_index = idx;
        let target_px = this.detent_px(idx);
        this.extent_px = target_px;
        this.extent_spring = SpringState::settled(target_px);
        this
    }

    /// Configures whether dragging/close-requests can dismiss the sheet.
    #[inline]
    pub fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.config.dismissible = dismissible;
        self
    }

    /// Configures the spring physics used for open/close/snap animations.
    #[inline]
    pub fn with_spring(mut self, spring: SpringSpec) -> Self {
        self.config.spring = spring;
        self
    }

    /// Configures the flick velocity threshold in logical px/s.
    #[inline]
    pub fn with_flick_threshold(mut self, px_per_sec: f32) -> Self {
        if px_per_sec.is_finite() && px_per_sec > 0.0 {
            self.config.flick_velocity_threshold = px_per_sec;
        }
        self
    }

    /// Configures reduced-motion mode (`true` disables slide/scale motion and uses opacity fade).
    #[inline]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        self
    }

    /// Sets the initial open state immediately (settled at `progress = 1.0` if `open`, else `0.0`).
    /// Ideal for SSR and initial mount when `open` starts `true`.
    #[inline]
    pub fn with_open_immediate(mut self, open: bool) -> Self {
        self.open = open;
        self.dragging = false;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        if open {
            self.progress = 1.0;
            self.progress_spring = SpringState::settled(1.0);
            let px = self.detent_px(self.active_index);
            self.extent_px = px;
            self.extent_spring = SpringState::settled(px);
            self.lifecycle = SheetLifecycleState::Open;
        } else {
            self.progress = 0.0;
            self.progress_spring = SpringState::settled(0.0);
            self.lifecycle = SheetLifecycleState::Closed;
        }
        self
    }

    /// Updates the configured [`SheetEdge`].
    #[inline]
    pub fn set_edge(&mut self, edge: SheetEdge) {
        self.config.edge = edge;
    }

    /// Returns the configured logical [`SheetEdge`].
    #[inline]
    pub const fn edge(&self) -> SheetEdge {
        self.config.edge
    }

    /// Returns the active [`SheetConfig`].
    #[inline]
    pub const fn config(&self) -> &SheetConfig {
        &self.config
    }

    /// Updates `reduced_motion`.
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Returns whether reduced motion is active.
    #[inline]
    pub const fn is_reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Updates the measured intrinsic content extent (used by [`SheetDetent::FitContent`]).
    #[inline]
    pub fn set_content_extent(&mut self, extent_px: Option<f32>) {
        let next = extent_px.filter(|v| v.is_finite() && *v > 0.0);
        if self.content_extent == next {
            return;
        }
        self.content_extent = next;
        if !self.dragging && self.active_detent().is_fit_content() {
            let px = self.detent_px(self.active_index);
            self.extent_px = px;
            self.extent_spring = SpringState::settled(px);
        }
    }

    /// Synchronizes edge, detents, viewport extent, dismissible flag, and spring without resetting
    /// an active drag or animation. Allocation-free.
    pub fn sync_config(
        &mut self,
        edge: SheetEdge,
        detents: &[SheetDetent],
        viewport_extent: f32,
        dismissible: bool,
        spring: Option<SpringSpec>,
    ) {
        self.config.edge = edge;
        self.config.dismissible = dismissible;
        if let Some(sp) = spring {
            self.config.spring = sp;
        }
        if viewport_extent.is_finite() && viewport_extent > 1.0 {
            self.viewport_extent = viewport_extent;
        }
        let changed = self.set_detents_sorted(detents);
        if changed || (!self.dragging && self.lifecycle == SheetLifecycleState::Open) {
            self.active_index = self.active_index.min(self.detent_count().saturating_sub(1));
            let target_px = self.detent_px(self.active_index);
            if !self.dragging {
                self.extent_px = target_px;
                self.extent_spring = SpringState::settled(target_px);
            }
        }
    }

    /// Returns `true` when the sheet's logical open state is open.
    #[inline]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Returns `true` when the sheet should remain mounted in the scene tree (either open or still
    /// animating closed).
    #[inline]
    pub const fn is_mounted(&self) -> bool {
        self.open || !matches!(self.lifecycle, SheetLifecycleState::Closed)
    }

    /// Returns `true` while a pointer drag gesture is actively scrubbing this sheet.
    #[inline]
    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Returns `true` while any spring animation is still active and needs another frame tick.
    #[inline]
    pub fn is_animating(&self) -> bool {
        if self.dragging {
            return false;
        }
        !self.progress_spring.is_settled(&self.config.spring)
            || !self.extent_spring.is_settled(&self.config.spring)
            || !self.overscroll_spring.is_settled(&self.config.spring)
            || matches!(
                self.lifecycle,
                SheetLifecycleState::Opening | SheetLifecycleState::Closing
            )
    }

    /// Current lifecycle phase.
    #[inline]
    pub const fn lifecycle(&self) -> SheetLifecycleState {
        self.lifecycle
    }

    /// Normalized open progress in `0.0..=1.0` (`0.0` = closed, `1.0` = fully open).
    #[inline]
    pub fn progress(&self) -> f32 {
        self.progress.clamp(0.0, 1.0)
    }

    /// Current opacity (`0.0..=1.0`): under `reduced_motion` cross-fades with `progress`, under
    /// full motion stays `1.0` while visible (or fades gently near `0`).
    #[inline]
    pub fn opacity(&self) -> f32 {
        if self.reduced_motion {
            self.progress.clamp(0.0, 1.0)
        } else if self.lifecycle == SheetLifecycleState::Closed {
            0.0
        } else {
            1.0
        }
    }

    /// Active sorted detents slice.
    #[inline]
    pub fn detents(&self) -> &[SheetDetent] {
        &self.detents[..self.detent_len as usize]
    }

    /// Number of configured detents (`>= 1`).
    #[inline]
    pub const fn detent_count(&self) -> usize {
        self.detent_len as usize
    }

    /// Index of the active detent.
    #[inline]
    pub const fn active_index(&self) -> usize {
        self.active_index
    }

    /// Currently active [`SheetDetent`].
    #[inline]
    pub fn active_detent(&self) -> SheetDetent {
        self.detents[self.active_index.min(self.detent_count().saturating_sub(1))]
    }

    /// Whether the single configured detent uses [`SheetDetent::FitContent`].
    #[inline]
    pub fn is_fit_content_only(&self) -> bool {
        self.detent_count() == 1 && self.detents[0].is_fit_content()
    }

    /// Resolved logical px extent of detent `index`.
    #[inline]
    pub fn detent_px(&self, index: usize) -> f32 {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.detents[idx].resolve_px(self.viewport_extent, self.content_extent)
    }

    /// Minimum detent extent in px.
    #[inline]
    pub fn min_extent_px(&self) -> f32 {
        self.detent_px(0)
    }

    /// Maximum detent extent in px.
    #[inline]
    pub fn max_extent_px(&self) -> f32 {
        self.detent_px(self.detent_count().saturating_sub(1))
    }

    /// Minimum detent viewport fraction (`0.05..=1.0`).
    #[inline]
    pub fn min_fraction(&self) -> f32 {
        (self.min_extent_px() / self.viewport_extent).clamp(0.05, 1.0)
    }

    /// Maximum detent viewport fraction (`0.05..=1.0`).
    #[inline]
    pub fn max_fraction(&self) -> f32 {
        (self.max_extent_px() / self.viewport_extent).clamp(0.05, 1.0)
    }

    /// Current rendered sheet extent in logical px along the edge axis (`0.0` when closed).
    #[inline]
    pub fn extent_px(&self) -> f32 {
        if self.is_mounted() {
            self.extent_px.max(MIN_SHEET_EXTENT_PX.min(self.viewport_extent))
        } else {
            0.0
        }
    }

    /// Current sheet extent as a fraction of viewport extent along the edge axis.
    #[inline]
    pub fn extent_fraction(&self) -> f32 {
        (self.extent_px / self.viewport_extent).clamp(0.0, 1.0)
    }

    /// Current viewport extent in logical px along the edge axis.
    #[inline]
    pub const fn viewport_extent(&self) -> f32 {
        self.viewport_extent
    }

    /// Whether the sheet is dismissible.
    #[inline]
    pub const fn is_dismissible(&self) -> bool {
        self.config.dismissible
    }

    /// Current signed slide offset in logical px along the dismiss axis.
    ///
    /// - Under `reduced_motion`, always returns `0.0` (no sliding motion).
    /// - Under full motion, equals `(1.0 - progress) * extent_px + rubber_band_offset`.
    #[inline]
    pub fn slide_offset_px(&self) -> f32 {
        if self.reduced_motion {
            return 0.0;
        }
        let base_slide = (1.0 - self.progress.clamp(0.0, 1.0)) * self.extent_px;
        base_slide + self.slide_offset_px
    }

    /// Physical `(translate_x, translate_y)` in logical px for the sheet panel's `Transform2D`.
    #[inline]
    pub fn translate_xy(&self, direction: LayoutDirection) -> (f32, f32) {
        self.config
            .edge
            .dismiss_offset_to_xy(direction, self.slide_offset_px())
    }

    /// Opens the sheet at detent `index`, springing from `progress = 0.0 -> 1.0` when `animate` is
    /// `true` or settling immediately at `1.0` when `animate` is `false`.
    pub fn open_at(&mut self, index: usize, animate: bool) {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.active_index = idx;
        let target_px = self.detent_px(idx);
        self.open = true;
        self.dragging = false;
        self.axis_lock = AxisLock::Undecided;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        self.extent_px = target_px;
        self.extent_spring = SpringState::settled(target_px);
        if animate {
            let start = self.progress.clamp(0.0, 1.0);
            self.progress_spring = SpringState::with_velocity(start, 1.0, self.progress_spring.velocity);
            self.lifecycle = SheetLifecycleState::Opening;
        } else {
            self.progress = 1.0;
            self.progress_spring = SpringState::settled(1.0);
            self.lifecycle = SheetLifecycleState::Open;
        }
    }

    /// Closes the sheet, springing from current progress to `0.0` when `animate` is `true` or
    /// settling immediately to [`SheetLifecycleState::Closed`] when `animate` is `false`.
    pub fn close(&mut self, animate: bool, release_velocity_px_s: f32) {
        self.open = false;
        self.dragging = false;
        self.axis_lock = AxisLock::Undecided;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        if animate && self.progress > EPS {
            let ext = self.extent_px.max(MIN_SHEET_EXTENT_PX);
            let vel_progress = if release_velocity_px_s.is_finite() {
                -(release_velocity_px_s / ext).clamp(-15.0, 15.0)
            } else {
                0.0
            };
            self.progress_spring = SpringState::with_velocity(self.progress, 0.0, vel_progress);
            self.lifecycle = SheetLifecycleState::Closing;
        } else {
            self.progress = 0.0;
            self.progress_spring = SpringState::settled(0.0);
            self.lifecycle = SheetLifecycleState::Closed;
        }
    }

    /// Begins an interactive drag gesture. Set `from_handle = true` when dragging from an explicit
    /// grab handle or header so inner scroll and cross-axis lock do not defer the drag.
    pub fn begin_drag(&mut self, from_handle: bool) {
        if !self.open {
            return;
        }
        self.drag_start_extent_px = self.extent_px;
        self.drag_start_progress = self.progress.clamp(0.0, 1.0);
        self.drag_from_handle = from_handle;
        self.axis_lock = if from_handle {
            AxisLock::SheetAxis
        } else {
            AxisLock::Undecided
        };
    }

    /// Drift-free 2D pointer drag update computed from `(total_dx, total_dy)` since drag start.
    ///
    /// - For body drags (`!from_handle`), applies axis-lock once movement exceeds
    ///   [`DEFAULT_AXIS_LOCK_SLOP_PX`] so vertical inner scrolling inside a `Leading`/`Trailing`
    ///   sheet is never swallowed.
    /// - For vertical sheets, respects `inner_scroll_offset` (e.g. `scroll_top` for `Bottom`) so
    ///   dismissing starts only once the inner scroll container reaches its edge.
    /// - Pulling past the maximum open detent (or below min when `!dismissible`) applies
    ///   [`RubberBandSpec`] asymptotic resistance.
    pub fn update_drag_2d(
        &mut self,
        direction: LayoutDirection,
        total_dx: f32,
        total_dy: f32,
        inner_scroll_offset: f32,
    ) -> DragHandoff {
        if !self.open || !total_dx.is_finite() || !total_dy.is_finite() {
            return DragHandoff::InnerScroll { delta: 0.0 };
        }
        let scroll_off = if inner_scroll_offset.is_finite() {
            inner_scroll_offset.max(0.0)
        } else {
            0.0
        };

        // Axis lock for body drags: yield to cross-axis scrolling if gesture moves predominantly
        // perpendicular to the sheet's edge axis.
        if !self.drag_from_handle {
            match self.axis_lock {
                AxisLock::CrossAxis => {
                    let cross = if self.config.edge.is_vertical() {
                        total_dx
                    } else {
                        total_dy
                    };
                    return DragHandoff::InnerScroll { delta: cross };
                }
                AxisLock::Undecided => {
                    let along_abs = if self.config.edge.is_vertical() {
                        total_dy.abs()
                    } else {
                        total_dx.abs()
                    };
                    let cross_abs = if self.config.edge.is_vertical() {
                        total_dx.abs()
                    } else {
                        total_dy.abs()
                    };
                    if along_abs < DEFAULT_AXIS_LOCK_SLOP_PX && cross_abs < DEFAULT_AXIS_LOCK_SLOP_PX {
                        return DragHandoff::InnerScroll { delta: 0.0 };
                    }
                    if cross_abs > along_abs * 1.15 {
                        self.axis_lock = AxisLock::CrossAxis;
                        return DragHandoff::InnerScroll { delta: cross_abs };
                    }
                    self.axis_lock = AxisLock::SheetAxis;
                }
                AxisLock::SheetAxis => {}
            }
        }

        // Project 2D displacement onto dismiss axis (+ = toward dismiss edge, - = expand inward).
        let total_dismiss = self.config.edge.project_dismiss(direction, total_dx, total_dy);
        self.apply_drag_dismiss_offset(total_dismiss, scroll_off)
    }

    /// Drift-free 1D drag update directly along the dismiss axis (`+` = toward dismiss edge,
    /// `-` = toward expanding inward).
    pub fn update_drag_axis(&mut self, total_dismiss_px: f32, inner_scroll_offset: f32) -> DragHandoff {
        if !self.open || !total_dismiss_px.is_finite() {
            return DragHandoff::InnerScroll { delta: 0.0 };
        }
        let scroll_off = if inner_scroll_offset.is_finite() {
            inner_scroll_offset.max(0.0)
        } else {
            0.0
        };
        self.apply_drag_dismiss_offset(total_dismiss_px, scroll_off)
    }

    fn apply_drag_dismiss_offset(&mut self, total_dismiss: f32, scroll_off: f32) -> DragHandoff {
        let min_px = self.min_extent_px();
        let max_px = self.max_extent_px();

        // Scroll handoff: if dragging toward dismiss while inner content is still scrolled away
        // from the boundary, let inner scroll consume up to `scroll_off` first.
        if total_dismiss > 0.0 && scroll_off > 0.5 {
            if scroll_off >= total_dismiss {
                if self.dragging {
                    self.extent_px = self.drag_start_extent_px.clamp(min_px, max_px);
                    self.progress = self.drag_start_progress;
                    self.slide_offset_px = 0.0;
                }
                return DragHandoff::InnerScroll { delta: total_dismiss };
            }
        }
        let effective_dismiss = if total_dismiss > 0.0 {
            (total_dismiss - scroll_off).max(0.0)
        } else {
            total_dismiss
        };

        // If dragging inward (expanding) and already at max detent from body drag, yield to inner
        // scroll if we have not started dragging the sheet yet.
        if !self.drag_from_handle
            && !self.dragging
            && effective_dismiss < 0.0
            && self.drag_start_extent_px >= max_px - EPS
            && self.drag_start_progress >= 1.0 - EPS
        {
            return DragHandoff::InnerScroll { delta: effective_dismiss };
        }

        self.dragging = true;
        self.lifecycle = SheetLifecycleState::Dragging;

        // Raw target extent starting from `drag_start_extent_px`.
        let start_virtual =
            self.drag_start_extent_px - (1.0 - self.drag_start_progress) * min_px;
        let raw_virtual = start_virtual - effective_dismiss;

        if raw_virtual > max_px {
            // Dragged past the maximum open detent -> clamp extent at max_px and apply rubber-band!
            self.extent_px = max_px;
            self.progress = 1.0;
            let overscroll = raw_virtual - max_px;
            let damped = self
                .config
                .rubber_band
                .forward(overscroll, self.viewport_extent);
            // Negative slide_offset_px moves slightly further inward against resistance.
            self.slide_offset_px = -damped;
        } else if raw_virtual >= min_px {
            // Moving cleanly between configured detents!
            self.extent_px = raw_virtual;
            self.progress = 1.0;
            self.slide_offset_px = 0.0;
        } else {
            // Dragged below the lowest detent toward dismissal.
            let below = min_px - raw_virtual;
            self.extent_px = min_px;
            if self.config.dismissible {
                self.progress = (1.0 - below / min_px.max(1.0)).clamp(0.0, 1.0);
                self.slide_offset_px = 0.0;
            } else {
                // Non-dismissible: resist with rubber-band instead of dismissing.
                self.progress = 1.0;
                let damped = self.config.rubber_band.forward(below, min_px);
                self.slide_offset_px = damped;
            }
        }

        DragHandoff::SheetMoved {
            height_fraction: self.extent_fraction(),
            progress: self.progress,
            consumed_delta: effective_dismiss,
            remaining_scroll_delta: if total_dismiss > 0.0 { scroll_off } else { 0.0 },
        }
    }

    /// Finishes an active drag with 2D physical release velocity `(vx, vy)` in logical px/s.
    pub fn end_drag_2d(
        &mut self,
        direction: LayoutDirection,
        vx: f32,
        vy: f32,
        animate: bool,
    ) -> SheetSnapOutcome {
        let v_dismiss = self.config.edge.project_dismiss(direction, vx, vy);
        self.end_drag(v_dismiss, animate)
    }

    /// Finishes an active drag with release velocity along the dismiss axis (`+` = toward dismiss,
    /// `-` = toward expanding inward). Uses velocity projection and flick thresholds to snap to a
    /// detent or dismiss, launching closed-form springs with exact release velocity.
    pub fn end_drag(&mut self, dismiss_velocity_px_s: f32, animate: bool) -> SheetSnapOutcome {
        self.dragging = false;
        self.axis_lock = AxisLock::Undecided;
        let v = if dismiss_velocity_px_s.is_finite() {
            dismiss_velocity_px_s
        } else {
            0.0
        };
        let min_px = self.min_extent_px();

        // Project current virtual extent with finger velocity (`v > 0` shrinks / dismisses).
        let current_virtual = self.extent_px - (1.0 - self.progress) * min_px - self.slide_offset_px;
        let projected_virtual = current_virtual - v * self.config.projection_time_s;

        // 1. Fast flick toward dismissal.
        if v >= self.config.flick_velocity_threshold {
            let lower = (0..self.detent_count())
                .rev()
                .find(|&i| self.detent_px(i) < self.extent_px - 2.0);
            let fast_dismiss = self.config.dismissible
                && (lower.is_none()
                    || (v >= self.config.flick_velocity_threshold * 2.2
                        && self.extent_px <= self.detent_px(1.min(self.detent_count() - 1)) + 2.0));
            if fast_dismiss {
                self.close(animate, v);
                return SheetSnapOutcome::Dismissed;
            }
            if let Some(idx) = lower {
                return self.snap_to_animated(idx, -v, animate);
            }
            return self.snap_to_animated(0, -v, animate);
        }

        // 2. Fast flick inward (expand to next higher detent).
        if v <= -self.config.flick_velocity_threshold {
            let higher = (0..self.detent_count())
                .find(|&i| self.detent_px(i) > self.extent_px + 2.0)
                .unwrap_or(self.detent_count().saturating_sub(1));
            return self.snap_to_animated(higher, -v, animate);
        }

        // 3. Position + velocity projection below dismiss threshold.
        let dismiss_cutoff = min_px * (1.0 - self.config.dismiss_progress_threshold.clamp(0.1, 0.9));
        if self.config.dismissible
            && (self.progress < self.config.dismiss_progress_threshold
                || projected_virtual < dismiss_cutoff)
        {
            self.close(animate, v);
            return SheetSnapOutcome::Dismissed;
        }

        // 4. Nearest detent to projected virtual extent.
        let target_idx = self.nearest_detent_for_px(projected_virtual.max(min_px));
        self.snap_to_animated(target_idx, -v, animate)
    }

    /// Advances all active closed-form springs by `dt_s` seconds. Returns `true` if still
    /// animating and another frame is needed. Allocation-free.
    pub fn step(&mut self, dt_s: f32) -> bool {
        if self.dragging || !dt_s.is_finite() || dt_s <= 0.0 {
            return self.is_animating();
        }
        let dt = dt_s.min(0.1);

        if self.reduced_motion {
            // Simple linear cross-fade over REDUCED_MOTION_FADE_S (zero slide/bounce).
            let target = if self.open { 1.0 } else { 0.0 };
            let step = dt / REDUCED_MOTION_FADE_S;
            if (target - self.progress).abs() <= step {
                self.progress = target;
                self.progress_spring = SpringState::settled(target);
            } else if target > self.progress {
                self.progress = (self.progress + step).min(1.0);
                self.progress_spring.value = self.progress;
            } else {
                self.progress = (self.progress - step).max(0.0);
                self.progress_spring.value = self.progress;
            }
            let target_px = self.detent_px(self.active_index);
            self.extent_px = target_px;
            self.extent_spring = SpringState::settled(target_px);
            self.slide_offset_px = 0.0;
            self.overscroll_spring = SpringState::settled(0.0);
            let done = (target - self.progress).abs() <= EPS;
            if done {
                self.reconcile_settled_lifecycle();
            }
            return !done;
        }

        let spec = self.config.spring;
        let p_settled = self.progress_spring.step(&spec, dt);
        self.progress = self.progress_spring.value.clamp(0.0, 1.0);

        let e_settled = self.extent_spring.step(&spec, dt);
        self.extent_px = self.extent_spring.value.max(MIN_SHEET_EXTENT_PX.min(self.viewport_extent));

        let o_settled = self.overscroll_spring.step(&spec, dt);
        self.slide_offset_px = self.overscroll_spring.value;

        let all_settled = p_settled && e_settled && o_settled;
        if all_settled {
            self.reconcile_settled_lifecycle();
        }
        !all_settled
    }

    fn reconcile_settled_lifecycle(&mut self) {
        if self.open {
            self.progress = 1.0;
            self.slide_offset_px = 0.0;
            self.lifecycle = SheetLifecycleState::Open;
        } else {
            self.progress = 0.0;
            self.slide_offset_px = 0.0;
            self.lifecycle = SheetLifecycleState::Closed;
        }
    }

    fn snap_to_animated(&mut self, index: usize, extent_vel_px_s: f32, animate: bool) -> SheetSnapOutcome {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.active_index = idx;
        let detent = self.detents[idx];
        let target_px = self.detent_px(idx);
        let frac = (target_px / self.viewport_extent).clamp(0.05, 1.0);
        if animate {
            let ext = self.extent_px.max(MIN_SHEET_EXTENT_PX);
            let prog_vel = (extent_vel_px_s / ext).clamp(-15.0, 15.0);
            self.progress_spring = SpringState::with_velocity(self.progress, 1.0, prog_vel);
            self.extent_spring = SpringState::with_velocity(self.extent_px, target_px, extent_vel_px_s);
            self.overscroll_spring = SpringState::with_velocity(self.slide_offset_px, 0.0, -extent_vel_px_s);
            self.lifecycle = if self.progress < 1.0 - EPS {
                SheetLifecycleState::Opening
            } else {
                SheetLifecycleState::Open
            };
        } else {
            self.extent_px = target_px;
            self.extent_spring = SpringState::settled(target_px);
            self.progress = 1.0;
            self.progress_spring = SpringState::settled(1.0);
            self.slide_offset_px = 0.0;
            self.overscroll_spring = SpringState::settled(0.0);
            self.lifecycle = SheetLifecycleState::Open;
        }
        SheetSnapOutcome::Snapped {
            index: idx,
            detent,
            fraction: frac,
        }
    }

    /// Snaps directly to detent `index`.
    pub fn snap_to(&mut self, index: usize, animate: bool) -> SheetSnapOutcome {
        self.snap_to_animated(index, 0.0, animate)
    }

    /// Expands by one detent step.
    pub fn snap_next(&mut self, animate: bool) -> SheetSnapOutcome {
        let next = (self.active_index + 1).min(self.detent_count().saturating_sub(1));
        self.snap_to(next, animate)
    }

    /// Collapses by one detent step, or dismisses if already at the lowest detent and dismissible.
    pub fn snap_prev(&mut self, animate: bool) -> SheetSnapOutcome {
        if self.active_index > 0 {
            self.snap_to(self.active_index - 1, animate)
        } else if self.config.dismissible {
            self.close(animate, 0.0);
            SheetSnapOutcome::Dismissed
        } else {
            self.snap_to(0, animate)
        }
    }

    /// Assistive-technology `SetNumericValue` on the slider handle (`percent` in `0..=100`).
    pub fn set_value_percent(&mut self, percent: f64, animate: bool) -> Option<SheetSnapOutcome> {
        if !self.open || !percent.is_finite() {
            return None;
        }
        let target_px = (percent as f32 / 100.0) * self.viewport_extent;
        let idx = self.nearest_detent_for_px(target_px);
        Some(self.snap_to(idx, animate))
    }

    /// Accessible keyboard handler for the drag handle respecting edge axis and RTL direction.
    /// Note: `Escape` / `GoBack` are NOT handled here (`[INV:close-request-single-path]`).
    pub fn handle_key(
        &mut self,
        key: &str,
        direction: LayoutDirection,
        animate: bool,
    ) -> Option<SheetSnapOutcome> {
        if !self.open {
            return None;
        }
        use nativeview_tables::tables::Side;
        let side = self.config.edge.resolve(direction);
        match (side, key) {
            (Side::Bottom, "ArrowUp") | (Side::Top, "ArrowDown") => Some(self.snap_next(animate)),
            (Side::Bottom, "ArrowDown") | (Side::Top, "ArrowUp") => Some(self.snap_prev(animate)),
            (Side::Left, "ArrowRight") | (Side::Right, "ArrowLeft") => {
                Some(self.snap_next(animate))
            }
            (Side::Left, "ArrowLeft") | (Side::Right, "ArrowRight") => {
                Some(self.snap_prev(animate))
            }
            (_, "Home") => Some(self.snap_to(0, animate)),
            (_, "End") => Some(self.snap_to(self.detent_count().saturating_sub(1), animate)),
            _ => None,
        }
    }

    fn nearest_detent_for_px(&self, target_px: f32) -> usize {
        let count = self.detent_count();
        let mut best = 0;
        let mut best_dist = (self.detent_px(0) - target_px).abs();
        for i in 1..count {
            let d = (self.detent_px(i) - target_px).abs();
            if d < best_dist {
                best = i;
                best_dist = d;
            }
        }
        best
    }

    fn set_detents_sorted(&mut self, detents: &[SheetDetent]) -> bool {
        let prev_len = self.detent_len;
        let prev = self.detents;

        let mut buf = [SheetDetent::Half; MAX_SHEET_DETENTS];
        let mut len = 0usize;
        if detents.is_empty() {
            buf[0] = SheetDetent::Half;
            len = 1;
        } else {
            for &d in detents.iter().take(MAX_SHEET_DETENTS) {
                buf[len] = d;
                len += 1;
            }
        }
        // Insertion sort (tiny inline array, zero allocations) ascending by resolved px.
        let vp = self.viewport_extent;
        let ce = self.content_extent;
        for i in 1..len {
            let key = buf[i];
            let key_px = key.resolve_px(vp, ce);
            let mut j = i;
            while j > 0 && buf[j - 1].resolve_px(vp, ce) > key_px {
                buf[j] = buf[j - 1];
                j -= 1;
            }
            buf[j] = key;
        }
        // Dedup nearly-identical detents in place.
        let mut write = 1usize;
        for read in 1..len {
            let prev_px = buf[write - 1].resolve_px(vp, ce);
            let cur_px = buf[read].resolve_px(vp, ce);
            if (cur_px - prev_px).abs() > 0.5 || buf[write - 1].is_fit_content() != buf[read].is_fit_content() {
                buf[write] = buf[read];
                write += 1;
            }
        }

        self.detents = buf;
        self.detent_len = write as u8;
        prev_len != self.detent_len
            || prev[..write].iter().zip(&self.detents[..write]).any(|(a, b)| a != b)
    }
}

#[inline]
fn sanitize_viewport(vp: f32) -> f32 {
    if vp.is_finite() && vp > 1.0 { vp } else { 800.0 }
}
