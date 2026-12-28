//! Closed-form spring stepping, detent snapping, and RTL-aware keyboard navigation for
//! [`SheetState`].

use nativeview_physics::SpringState;
use nativeview_tables::LayoutDirection;

use super::dock::SheetCloseKind;
use super::drag::SheetSnapOutcome;
use super::edge::MIN_SHEET_EXTENT_PX;
use super::state::{EPS, REDUCED_MOTION_FADE_S, SheetLifecycleState, SheetState};

impl SheetState {
    /// Advances all active closed-form springs by `dt_s` seconds. Returns `true` if still
    /// animating and another frame is needed. Allocation-free.
    pub fn step(&mut self, dt_s: f32) -> bool {
        if self.dragging || self.pending_drag || !dt_s.is_finite() || dt_s <= 0.0 {
            return self.is_animating();
        }
        let dt = dt_s.min(0.1);

        if self.reduced_motion {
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
        self.extent_px = self
            .extent_spring
            .value
            .max(MIN_SHEET_EXTENT_PX.min(self.viewport_extent));

        let o_settled = self.overscroll_spring.step(&spec, dt);
        self.slide_offset_px = self.overscroll_spring.value;

        let all_settled = p_settled && e_settled && o_settled;
        if all_settled {
            self.reconcile_settled_lifecycle();
        }
        !all_settled
    }

    pub(super) fn reconcile_settled_lifecycle(&mut self) {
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

    pub(super) fn snap_to_animated(
        &mut self,
        index: usize,
        extent_vel_px_s: f32,
        animate: bool,
    ) -> SheetSnapOutcome {
        let idx = index.min(self.detent_count().saturating_sub(1));
        self.open = true;
        self.docked = false;
        self.pending_drag = false;
        self.set_active_index(idx);
        let detent = self.detents[idx];
        let target_px = self.detent_px(idx);
        let frac = if self.viewport_extent > 1.0 {
            (target_px / self.viewport_extent).clamp(0.05, 1.0)
        } else {
            detent.fraction()
        };
        if animate {
            let denom = if self.transition_kind == SheetCloseKind::Dock {
                self.dock_travel_px()
            } else {
                self.edge_total_slide_travel_px()
            };
            let prog_vel = (extent_vel_px_s / denom).clamp(-15.0, 15.0);
            self.progress_spring = SpringState::with_velocity(self.progress, prog_vel, 1.0);
            self.extent_spring =
                SpringState::with_velocity(self.extent_px, extent_vel_px_s, target_px);
            self.overscroll_spring =
                SpringState::with_velocity(self.slide_offset_px, -extent_vel_px_s, 0.0);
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
        } else if self.config.dockable {
            self.dock(animate, 0.0);
            SheetSnapOutcome::Docked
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

    pub(super) fn nearest_detent_for_px(&self, target_px: f32) -> usize {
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
}
