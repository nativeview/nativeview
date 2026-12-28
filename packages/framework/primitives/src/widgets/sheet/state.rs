//! Pure, zero-allocation headless state machine ([`SheetState`]) for edge-anchored sheets with
//! multi-detent sizing, closed-form spring physics, rubber-band overscroll, velocity projection,
//! axis-locked scroll handoff, and `prefers-reduced-motion` cross-fade support.

use nativeview_physics::{RubberBandSpec, SpringSpec, SpringState};

use super::dock::SheetCloseKind;
pub(super) use super::drag::AxisLock;
pub use super::drag::{DragHandoff, SheetSnapOutcome};
use super::edge::{MIN_SHEET_EXTENT_PX, SheetDetent, SheetEdge};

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
    /// Floating edge inset in logical px (`0.0` for flush sheets). Increases edge-dismiss travel
    /// to `extent_px + extra_extent_px + edge_inset_px` so a floating drawer clears the viewport cleanly.
    pub edge_inset_px: f32,
    /// Extra visual extent in logical px added outside the detent height (e.g. Safari under-toolbar
    /// extension). Included in edge-dismiss slide and drag travel so `progress == 0.0` clears 100%.
    pub extra_extent_px: f32,
    /// Optional upper bound in logical px applied to resolved detent extents (e.g. remaining
    /// clearance below the status bar while a soft keyboard lifts a floating drawer).
    pub max_extent_cap_px: Option<f32>,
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
            edge_inset_px: 0.0,
            extra_extent_px: 0.0,
            max_extent_cap_px: None,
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
    pub(super) detent_len: u8,
    pub(super) active_index: usize,
    /// Semantic detent chosen by caller/user; preserved across intermediate viewport collisions.
    pub(super) selected_detent: SheetDetent,
    pub(super) viewport_extent: f32,
    pub(super) content_extent: Option<f32>,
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
    /// `true` once a valid live viewport extent (`> 1.0` px) has been supplied.
    pub(super) viewport_measured: bool,
    /// `true` when the sheet was docked (so a subsequent reopen morphs from the dock).
    pub(super) docked: bool,
}

impl SheetState {
    /// Creates a new sheet state for `edge`, `detents` (sorted ascending by resolved extent),
    /// `initial_detent`, and `viewport_extent` along the sheet's edge axis.
    /// When `viewport_extent <= 1.0` or non-finite, marks the viewport unmeasured so CSS sizing
    /// uses responsive percentages until live container measurement arrives, while retaining an
    /// `800.0` logical px fallback for drag/flick travel math.
    pub fn new(
        edge: SheetEdge,
        detents: &[SheetDetent],
        initial_detent: usize,
        viewport_extent: f32,
    ) -> Self {
        let viewport_measured = viewport_extent.is_finite() && viewport_extent > 1.0;
        let vp = if viewport_measured {
            viewport_extent
        } else {
            800.0
        };
        let mut this = Self {
            config: SheetConfig {
                edge,
                ..SheetConfig::default()
            },
            detents: [SheetDetent::Half; MAX_SHEET_DETENTS],
            detent_len: 0,
            active_index: 0,
            selected_detent: SheetDetent::Half,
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
            viewport_measured,
            docked: false,
        };
        this.set_detents_sorted(detents);
        let idx = initial_detent.min(this.detent_count().saturating_sub(1));
        this.set_active_index(idx);
        let target_px = this.detent_px(idx);
        this.extent_px = target_px;
        this.extent_spring = SpringState::settled(target_px);
        this
    }

    #[inline]
    pub(super) fn set_active_index(&mut self, index: usize) {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.active_index = idx;
        self.selected_detent = self.detents[idx];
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
    /// Configures extra visual extent added outside the detent height (e.g. Safari under-toolbar).
    #[inline]
    pub fn with_extra_extent_px(mut self, extra_px: f32) -> Self {
        self.set_extra_extent_px(extra_px);
        self
    }
    /// Updates extra visual extent added outside the detent height, sanitized finite `>= 0.0`.
    #[inline]
    pub fn set_extra_extent_px(&mut self, extra_px: f32) {
        self.config.extra_extent_px = if extra_px.is_finite() && extra_px > 0.0 {
            extra_px
        } else {
            0.0
        };
    }
    /// Returns the configured extra visual extent in logical px (`0.0` when none).
    #[inline]
    pub const fn extra_extent_px(&self) -> f32 {
        self.config.extra_extent_px
    }
    /// Configures an optional upper bound in logical px on resolved detent extents.
    #[inline]
    pub fn with_max_extent_cap_px(mut self, cap: Option<f32>) -> Self {
        self.set_max_extent_cap_px(cap);
        self
    }
    /// Updates the optional upper bound in logical px on resolved detent extents, keeping
    /// `extent_px` and its spring synchronized when not actively dragging.
    #[inline]
    pub fn set_max_extent_cap_px(&mut self, cap: Option<f32>) {
        let next = cap
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.max(MIN_SHEET_EXTENT_PX));
        let same = match (self.config.max_extent_cap_px, next) {
            (None, None) => true,
            (Some(a), Some(b)) => (a - b).abs() <= EPS,
            _ => false,
        };
        if same {
            return;
        }
        self.config.max_extent_cap_px = next;
        self.sync_extent_to_active();
    }
    /// Returns the configured upper bound in logical px on resolved detent extents, if any.
    #[inline]
    pub const fn max_extent_cap_px(&self) -> Option<f32> {
        self.config.max_extent_cap_px
    }
    #[inline]
    pub(super) fn edge_total_slide_travel_px(&self) -> f32 {
        self.edge_slide_travel_px() + self.config.extra_extent_px
    }
    #[inline]
    pub(super) fn edge_total_drag_travel_px(&self) -> f32 {
        self.edge_drag_travel_px() + self.config.extra_extent_px
    }

    fn sync_extent_to_active(&mut self) {
        if self.dragging {
            return;
        }
        let target_px = self.detent_px(self.active_index);
        if self.reduced_motion
            || self.lifecycle == SheetLifecycleState::Closed
            || (self.lifecycle == SheetLifecycleState::Open
                && self.extent_spring.is_settled(&self.config.spring))
        {
            self.extent_px = target_px;
            self.extent_spring = SpringState::settled(target_px);
        } else {
            self.extent_spring.target = target_px;
        }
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
    /// an active drag or animation. Preserves `selected_detent` across every resize and
    /// intermediate deduplication collision (`800 -> 600 -> 400`). Allocation-free.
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
        let (target_detent, prev_px, was_measured) = (
            self.selected_detent,
            self.detent_px(self.active_index),
            self.viewport_measured,
        );
        let vp_changed = if viewport_extent.is_finite() && viewport_extent > 1.0 {
            let prev = self.viewport_extent;
            self.viewport_extent = viewport_extent;
            self.viewport_measured = true;
            !was_measured || (prev - viewport_extent).abs() > 0.5
        } else {
            false
        };
        let changed = self.set_detents_sorted(detents);
        if changed || vp_changed || (!self.dragging && self.lifecycle == SheetLifecycleState::Open)
        {
            let count = self.detent_count();
            if let Some(pos) = self.detents[..count]
                .iter()
                .position(|&d| d == target_detent)
            {
                self.active_index = pos;
            } else if count > 0 {
                let still_configured = detents.contains(&target_detent);
                // When the selected detent is still configured (only deduplicated at the new
                // viewport), resolve it against the NEW viewport first so `[Px(300), Half, Px(390)]`
                // at 600px maps `Half` to 300px rather than nearest old-viewport 390px.
                let ref_px = if still_configured && self.viewport_measured {
                    target_detent.resolve_px(self.viewport_extent, self.content_extent)
                } else {
                    prev_px
                };
                let (mut best_i, mut best_d) = (0usize, f32::INFINITY);
                for i in 0..count {
                    let d = (self.detent_px(i) - ref_px).abs();
                    if d + 1e-4 < best_d {
                        best_d = d;
                        best_i = i;
                    }
                }
                self.active_index = best_i;
                if !still_configured {
                    self.selected_detent = self.detents[best_i];
                }
            }
            self.sync_extent_to_active();
        }
    }
}
