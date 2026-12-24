//! Pure, zero-allocation headless state machine ([`SheetState`]) for edge-anchored sheets with
//! multi-detent sizing, closed-form spring physics, rubber-band overscroll, velocity projection,
//! axis-locked scroll handoff, and `prefers-reduced-motion` cross-fade support.

use nativeview_physics::{RubberBandSpec, SpringSpec, SpringState};
use nativeview_tables::LayoutDirection;

use super::dock::SheetCloseKind;
use super::edge::{sort_dedup_detents, SheetDetent, SheetEdge, MIN_SHEET_EXTENT_PX};

pub(super) const EPS: f32 = 1e-4;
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
/// Progress threshold above which releasing an upward drag from the dock snaps the sheet open.
pub const DEFAULT_DOCK_OPEN_PROGRESS_THRESHOLD: f32 = 0.25;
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
pub(super) enum AxisLock {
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
    /// Sheet was minimized/docked into its configured dock target rectangle.
    Docked,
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
    /// Whether dragging/flicking past the lowest detent docks the sheet into its dock target
    /// rectangle instead of dismissing off-screen.
    pub dockable: bool,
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
            dockable: false,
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
    pub(super) config: SheetConfig,
    pub(super) detents: [SheetDetent; MAX_SHEET_DETENTS],
    detent_len: u8,
    pub(super) active_index: usize,
    pub(super) viewport_extent: f32,
    content_extent: Option<f32>,
    /// Current rendered sheet extent in logical px along the edge axis.
    pub(super) extent_px: f32,
    /// Signed dismiss-axis slide offset in logical px (`0` = resting at active extent,
    /// `> 0` = sliding off-screen toward dismiss, `< 0` = rubber-banded overscroll past open limit).
    pub(super) slide_offset_px: f32,
    /// Normalized open progress in `0.0..=1.0` (`0` = closed, `1` = fully open).
    pub(super) progress: f32,
    /// Spring driving `progress` (`0.0 <-> 1.0`).
    pub(super) progress_spring: SpringState,
    /// Spring driving `extent_px` between detents.
    pub(super) extent_spring: SpringState,
    /// Spring driving `slide_offset_px` back to `0.0` (e.g. from rubber-band overscroll).
    pub(super) overscroll_spring: SpringState,
    /// Whether the target logical state is open.
    pub(super) open: bool,
    /// Current lifecycle phase.
    pub(super) lifecycle: SheetLifecycleState,
    /// Whether `prefers-reduced-motion` is active.
    pub(super) reduced_motion: bool,
    /// Whether a pointer drag is currently active.
    pub(super) dragging: bool,
    /// Whether a body pointer-down has paused springs while waiting for axis-lock slop.
    pub(super) pending_drag: bool,
    /// Drag start extent (px) for drift-free drag tracking.
    pub(super) drag_start_extent_px: f32,
    /// Drag start progress for drift-free drag tracking.
    pub(super) drag_start_progress: f32,
    /// Drag start slide offset (px) for jump-free mid-flight / overscroll catch.
    pub(super) drag_start_slide_offset_px: f32,
    /// Measured dock extent along the edge axis (`0.0` when unknown), enabling exact 1:1 drag travel.
    pub(super) dock_extent_px: f32,
    /// Whether drag started on an explicit handle (bypasses axis-lock & scroll deferral).
    pub(super) drag_from_handle: bool,
    /// Current drag axis lock.
    pub(super) axis_lock: AxisLock,
    /// Whether the active open/close transition slides along the edge or morphs to/from dock.
    pub(super) transition_kind: SheetCloseKind,
    /// `true` when the sheet was docked (so a subsequent reopen morphs from the dock).
    pub(super) docked: bool,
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
            pending_drag: false,
            drag_start_extent_px: vp * 0.5,
            drag_start_progress: 1.0,
            drag_start_slide_offset_px: 0.0,
            dock_extent_px: 0.0,
            drag_from_handle: false,
            axis_lock: AxisLock::Undecided,
            transition_kind: SheetCloseKind::Edge,
            docked: false,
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
        self.pending_drag = false;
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
        if self.dragging || self.pending_drag {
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
        let kind = if self.docked { SheetCloseKind::Dock } else { SheetCloseKind::Edge };
        self.open_at_with_kind(index, animate, kind);
    }

    pub(super) fn open_at_with_kind(&mut self, index: usize, animate: bool, kind: SheetCloseKind) {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.active_index = idx;
        let target_px = self.detent_px(idx);
        self.open = true;
        self.docked = false;
        self.transition_kind = kind;
        self.dragging = false;
        self.pending_drag = false;
        self.axis_lock = AxisLock::Undecided;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        self.extent_px = target_px;
        self.extent_spring = SpringState::settled(target_px);
        if animate {
            let start = self.progress.clamp(0.0, 1.0);
            self.progress_spring = SpringState::with_velocity(start, self.progress_spring.velocity, 1.0);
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
        self.finish_collapse(false, SheetCloseKind::Edge, animate, release_velocity_px_s);
    }

    pub(super) fn finish_collapse(
        &mut self,
        docked: bool,
        kind: SheetCloseKind,
        animate: bool,
        release_velocity_px_s: f32,
    ) {
        self.open = false;
        self.docked = docked;
        self.transition_kind = kind;
        self.dragging = false;
        self.pending_drag = false;
        self.axis_lock = AxisLock::Undecided;
        self.slide_offset_px = 0.0;
        self.overscroll_spring = SpringState::settled(0.0);
        if animate && self.progress > EPS {
            let denom = if kind == SheetCloseKind::Dock {
                self.dock_travel_px()
            } else {
                self.extent_px.max(MIN_SHEET_EXTENT_PX)
            };
            let vel_progress = if release_velocity_px_s.is_finite() {
                -(release_velocity_px_s / denom).clamp(-15.0, 15.0)
            } else {
                0.0
            };
            self.progress_spring = SpringState::with_velocity(self.progress, vel_progress, 0.0);
            self.lifecycle = SheetLifecycleState::Closing;
        } else {
            self.progress = 0.0;
            self.progress_spring = SpringState::settled(0.0);
            self.lifecycle = SheetLifecycleState::Closed;
        }
    }

    fn set_detents_sorted(&mut self, detents: &[SheetDetent]) -> bool {
        let prev_len = self.detent_len;
        let prev = self.detents;
        let (buf, write) = sort_dedup_detents::<MAX_SHEET_DETENTS>(
            detents,
            self.viewport_extent,
            self.content_extent,
        );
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
