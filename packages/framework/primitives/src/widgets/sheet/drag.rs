//! Interactive drag scrubbing, axis-locked inner-scroll handoff, velocity projection,
//! spring stepping, and RTL-aware keyboard detent navigation for [`SheetState`].

use nativeview_physics::SpringState;
use nativeview_tables::LayoutDirection;

use super::dock::SheetCloseKind;
use super::edge::{MIN_SHEET_EXTENT_PX, SheetDetent};
use super::state::{
    DEFAULT_AXIS_LOCK_SLOP_PX, DEFAULT_DOCK_OPEN_PROGRESS_THRESHOLD, EPS, SheetLifecycleState,
    SheetState,
};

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

impl SheetState {
    /// Begins an interactive drag gesture. Set `from_handle = true` when dragging from an explicit
    /// grab handle or header so inner scroll and cross-axis lock do not defer the drag.
    ///
    /// Interruptible mid-flight: calling `begin_drag` while the sheet is `Opening` or `Closing`
    /// catches it at its exact live `progress`, `extent_px`, and `slide_offset_px` without jumping.
    pub fn begin_drag(&mut self, from_handle: bool) {
        if !self.is_mounted() {
            return;
        }
        self.progress = self.progress.clamp(0.0, 1.0);
        self.progress_spring = SpringState::settled(self.progress);
        self.extent_spring = SpringState::settled(self.extent_px);
        self.overscroll_spring = SpringState::settled(self.slide_offset_px);
        self.drag_start_extent_px = self.extent_px;
        self.drag_start_progress = self.progress;
        self.drag_start_slide_offset_px = self.slide_offset_px;
        self.drag_from_handle = from_handle;
        if from_handle {
            if !self.open {
                self.open = true;
                self.docked = false;
            }
            self.dragging = true;
            self.pending_drag = false;
            self.lifecycle = SheetLifecycleState::Dragging;
            self.axis_lock = AxisLock::SheetAxis;
        } else {
            self.dragging = false;
            self.pending_drag = true;
            self.axis_lock = AxisLock::Undecided;
        }
    }

    /// Cancels a pending body drag that ended without crossing axis-lock slop (e.g. tapping an
    /// `Opening` or `Closing` sheet body), resuming any interrupted spring toward `self.open`.
    /// Returns `true` when animation stepping must resume.
    pub fn cancel_pending_drag(&mut self) -> bool {
        if !self.pending_drag {
            return false;
        }
        self.pending_drag = false;
        self.axis_lock = AxisLock::Undecided;
        if self.dragging {
            return false;
        }
        if self.open {
            let target_px = self.detent_px(self.active_index);
            if self.progress < 1.0 - EPS
                || (self.extent_px - target_px).abs() > 0.5
                || self.slide_offset_px.abs() > 0.5
            {
                self.progress_spring = SpringState::with_velocity(self.progress, 0.0, 1.0);
                self.extent_spring = SpringState::with_velocity(self.extent_px, 0.0, target_px);
                self.overscroll_spring = SpringState::with_velocity(self.slide_offset_px, 0.0, 0.0);
                self.lifecycle = if self.progress < 1.0 - EPS {
                    SheetLifecycleState::Opening
                } else {
                    SheetLifecycleState::Open
                };
                return true;
            }
            self.reconcile_settled_lifecycle();
            false
        } else if self.progress > EPS {
            self.progress_spring = SpringState::with_velocity(self.progress, 0.0, 0.0);
            self.overscroll_spring = SpringState::settled(0.0);
            self.lifecycle = SheetLifecycleState::Closing;
            true
        } else {
            self.reconcile_settled_lifecycle();
            false
        }
    }

    /// Drift-free 2D pointer drag update computed from `(total_dx, total_dy)` since drag start.
    ///
    /// - For body drags (`!from_handle`), applies axis-lock once movement exceeds
    ///   [`DEFAULT_AXIS_LOCK_SLOP_PX`] so vertical inner scrolling inside a `Leading`/`Trailing`
    ///   sheet is never swallowed.
    /// - For vertical sheets, respects `inner_scroll_offset` (e.g. `scroll_top` for `Bottom`) so
    ///   dismissing starts only once the inner scroll container reaches its edge.
    /// - Pulling past the maximum open detent (or below min when `!dismissible`) applies
    ///   [`nativeview_physics::RubberBandSpec`] asymptotic resistance.
    pub fn update_drag_2d(
        &mut self,
        direction: LayoutDirection,
        total_dx: f32,
        total_dy: f32,
        inner_scroll_offset: f32,
    ) -> DragHandoff {
        if (!self.open && !self.pending_drag) || !total_dx.is_finite() || !total_dy.is_finite() {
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
                    if along_abs < DEFAULT_AXIS_LOCK_SLOP_PX
                        && cross_abs < DEFAULT_AXIS_LOCK_SLOP_PX
                    {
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
        let total_dismiss = self
            .config
            .edge
            .project_dismiss(direction, total_dx, total_dy);
        self.apply_drag_dismiss_offset(total_dismiss, scroll_off)
    }

    /// Drift-free 1D drag update directly along the dismiss axis (`+` = toward dismiss edge,
    /// `-` = toward expanding inward).
    pub fn update_drag_axis(
        &mut self,
        total_dismiss_px: f32,
        inner_scroll_offset: f32,
    ) -> DragHandoff {
        if (!self.open && !self.pending_drag) || !total_dismiss_px.is_finite() {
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
        let raw_min = self.min_extent_px();
        let raw_max = self.max_extent_px();
        let (min_px, max_px) = (raw_min.min(raw_max), raw_min.max(raw_max));

        // Scroll handoff: if dragging toward dismiss while inner content is still scrolled away
        // from the boundary, let inner scroll consume up to `scroll_off` first.
        if total_dismiss > 0.0 && scroll_off > 0.5 && scroll_off >= total_dismiss {
            if self.dragging {
                self.extent_px = self.drag_start_extent_px.clamp(min_px, max_px);
                self.progress = self.drag_start_progress;
                self.slide_offset_px = 0.0;
            }
            return DragHandoff::InnerScroll {
                delta: total_dismiss,
            };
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
            return DragHandoff::InnerScroll {
                delta: effective_dismiss,
            };
        }

        if !self.open {
            self.open = true;
            self.docked = false;
        }
        self.dragging = true;
        self.pending_drag = false;
        self.lifecycle = SheetLifecycleState::Dragging;

        let is_dock_path = self.transition_kind == SheetCloseKind::Dock || self.config.dockable;
        let travel = if is_dock_path {
            self.dock_travel_px()
        } else {
            self.edge_total_drag_travel_px()
        };
        let remaining_scroll_delta = if total_dismiss > 0.0 { scroll_off } else { 0.0 };
        let raw_virtual = if !is_dock_path && self.drag_start_progress < 1.0 - EPS {
            let start_travel = self.drag_start_extent_px.max(MIN_SHEET_EXTENT_PX)
                + self.config.extra_extent_px
                + self.config.edge_inset_px;
            let slide = (1.0 - self.drag_start_progress) * start_travel
                + self.drag_start_slide_offset_px
                + effective_dismiss;
            if slide > 0.0 {
                self.extent_px = self.drag_start_extent_px;
                self.progress = (1.0 - slide / start_travel).clamp(0.0, 1.0);
                self.slide_offset_px = 0.0;
                return DragHandoff::SheetMoved {
                    height_fraction: self.extent_fraction(),
                    progress: self.progress,
                    consumed_delta: effective_dismiss,
                    remaining_scroll_delta,
                };
            }
            self.drag_start_extent_px - slide
        } else {
            let anchor_px = if self.drag_start_progress < 1.0 - EPS {
                min_px
            } else {
                self.drag_start_extent_px
            };
            anchor_px
                - (1.0 - self.drag_start_progress) * travel
                - self.drag_start_slide_offset_px
                - effective_dismiss
        };

        if raw_virtual > max_px {
            self.extent_px = max_px;
            self.progress = 1.0;
            let overscroll = raw_virtual - max_px;
            let damped = self
                .config
                .rubber_band
                .forward(overscroll, self.viewport_extent);
            self.slide_offset_px = -damped;
        } else if raw_virtual >= min_px {
            self.extent_px = raw_virtual;
            self.progress = 1.0;
            self.slide_offset_px = 0.0;
        } else {
            let below = min_px - raw_virtual;
            self.extent_px = min_px;
            if self.config.dismissible || self.config.dockable {
                if self.config.dockable {
                    self.transition_kind = SheetCloseKind::Dock;
                }
                self.progress = (1.0 - below / travel).clamp(0.0, 1.0);
                self.slide_offset_px = 0.0;
            } else {
                self.progress = 1.0;
                let damped = self.config.rubber_band.forward(below, min_px);
                self.slide_offset_px = damped;
            }
        }

        DragHandoff::SheetMoved {
            height_fraction: self.extent_fraction(),
            progress: self.progress,
            consumed_delta: effective_dismiss,
            remaining_scroll_delta,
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
        self.pending_drag = false;
        self.axis_lock = AxisLock::Undecided;
        let v = if dismiss_velocity_px_s.is_finite() {
            dismiss_velocity_px_s
        } else {
            0.0
        };
        let min_px = self.min_extent_px();
        let is_dock_path = self.transition_kind == SheetCloseKind::Dock || self.config.dockable;
        let travel = if is_dock_path {
            self.dock_travel_px()
        } else {
            self.edge_total_drag_travel_px()
        };
        let slide_travel = if !is_dock_path && self.progress < 1.0 - EPS {
            self.edge_total_slide_travel_px()
        } else {
            travel
        };
        let current_virtual =
            self.extent_px - (1.0 - self.progress) * slide_travel - self.slide_offset_px;
        let projected_virtual = current_virtual - v * self.config.projection_time_s;

        let can_collapse = self.config.dismissible || self.config.dockable;
        // 1. Fast flick toward dismissal / dock.
        if v >= self.config.flick_velocity_threshold {
            let lower = (0..self.detent_count())
                .rev()
                .find(|&i| self.detent_px(i) < self.extent_px - 2.0);
            let fast_dismiss = can_collapse
                && (self.progress < 1.0 - EPS
                    || lower.is_none()
                    || (v >= self.config.flick_velocity_threshold * 2.2
                        && self.extent_px <= self.detent_px(1.min(self.detent_count() - 1)) + 2.0));
            if fast_dismiss {
                if self.config.dockable {
                    self.dock(animate, v);
                    return SheetSnapOutcome::Docked;
                }
                self.close(animate, v);
                return SheetSnapOutcome::Dismissed;
            }
            if let Some(idx) = lower {
                return self.snap_to_animated(idx, -v, animate);
            }
            return self.snap_to_animated(0, -v, animate);
        }

        // 2. Fast flick inward (open from dock, or expand to next higher detent).
        if v <= -self.config.flick_velocity_threshold {
            if self.progress < 1.0 - EPS {
                let target = if v <= -self.config.flick_velocity_threshold * 2.2 {
                    self.detent_count().saturating_sub(1)
                } else {
                    self.active_index
                };
                return self.snap_to_animated(target, -v, animate);
            }
            let higher = (0..self.detent_count())
                .find(|&i| self.detent_px(i) > self.extent_px + 2.0)
                .unwrap_or(self.detent_count().saturating_sub(1));
            return self.snap_to_animated(higher, -v, animate);
        }

        // 3. Dragging up from docked/low state: commit open once past dock-open threshold or
        //    velocity projection crosses it, otherwise spring smoothly back into the docked lip.
        if self.drag_start_progress < 0.5 && self.config.dockable {
            let projected_progress =
                (self.progress - (v * self.config.projection_time_s) / travel).clamp(0.0, 2.0);
            let should_open = if v > 0.0 {
                projected_progress >= DEFAULT_DOCK_OPEN_PROGRESS_THRESHOLD
            } else {
                self.progress >= DEFAULT_DOCK_OPEN_PROGRESS_THRESHOLD
                    || projected_progress >= DEFAULT_DOCK_OPEN_PROGRESS_THRESHOLD
            };
            if should_open {
                let target_idx = if projected_virtual > min_px + 2.0 {
                    self.nearest_detent_for_px(projected_virtual)
                } else {
                    self.active_index
                };
                return self.snap_to_animated(target_idx, -v, animate);
            }
            self.dock(animate, v);
            return SheetSnapOutcome::Docked;
        }

        // 4. Position + velocity projection below dismiss/dock threshold.
        let dismiss_cutoff =
            min_px - travel * (1.0 - self.config.dismiss_progress_threshold.clamp(0.1, 0.9));
        if can_collapse
            && (self.progress < self.config.dismiss_progress_threshold
                || projected_virtual < dismiss_cutoff)
        {
            if self.config.dockable {
                self.dock(animate, v);
                return SheetSnapOutcome::Docked;
            }
            self.close(animate, v);
            return SheetSnapOutcome::Dismissed;
        }

        // 5. Nearest detent to projected virtual extent.
        let target_idx = self.nearest_detent_for_px(projected_virtual.max(min_px));
        self.snap_to_animated(target_idx, -v, animate)
    }
}
