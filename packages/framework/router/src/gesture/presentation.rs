//! Zero-allocation drag recognizer for `RoutePresentation::Sheet` and `RoutePresentation::Drawer`.

use super::{clamp_unit, EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipeVisual};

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

    pub(crate) fn is_armed(&self) -> bool {
        self.axis.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn down(
        &mut self,
        axis: DragAxis,
        pointer_id: u32,
        x: f32,
        y: f32,
        span: f32,
        ts_us: u64,
        allowed: bool,
    ) -> EdgeSwipeOutcome {
        if self.axis.is_some()
            || !allowed
            || !x.is_finite()
            || !y.is_finite()
            || !span.is_finite()
            || span <= 0.0
        {
            return EdgeSwipeOutcome::Ignored;
        }
        self.axis = Some(axis);
        self.dragging = false;
        self.pointer_id = pointer_id;
        self.start_x = x;
        self.start_y = y;
        self.last_pos = if matches!(axis, DragAxis::SheetDown) {
            y
        } else {
            x
        };
        self.last_ts_us = ts_us;
        self.span = span;
        self.velocity_dp_s = 0.0;
        EdgeSwipeOutcome::Pending
    }

    fn delta_along(&self, x: f32, y: f32) -> (f32, f32) {
        match self.axis {
            Some(DragAxis::SheetDown) => (y - self.start_y, (x - self.start_x).abs()),
            Some(DragAxis::DrawerLeading { rtl: false }) => {
                (self.start_x - x, (y - self.start_y).abs())
            }
            Some(DragAxis::DrawerLeading { rtl: true }) => {
                (x - self.start_x, (y - self.start_y).abs())
            }
            None => (0.0, 0.0),
        }
    }

    fn step_velocity(&mut self, pos: f32, ts_us: u64) {
        if !pos.is_finite() {
            return;
        }
        let sign = if matches!(self.axis, Some(DragAxis::DrawerLeading { rtl: false })) {
            -1.0
        } else {
            1.0
        };
        if ts_us > self.last_ts_us {
            let dt = (ts_us - self.last_ts_us) as f32 / 1_000_000.0;
            if dt > 0.0 {
                let inst = sign * (pos - self.last_pos) / dt;
                if inst.is_finite() {
                    self.velocity_dp_s = 0.6 * inst + 0.4 * self.velocity_dp_s;
                }
            }
        }
        self.last_pos = pos;
        self.last_ts_us = ts_us;
    }

    pub(crate) fn move_ptr(
        &mut self,
        cfg: EdgeSwipeConfig,
        pointer_id: u32,
        x: f32,
        y: f32,
        ts_us: u64,
    ) -> EdgeSwipeOutcome {
        if !x.is_finite() || !y.is_finite() {
            return EdgeSwipeOutcome::Ignored;
        }
        let Some(axis) = self.axis.filter(|_| self.pointer_id == pointer_id) else {
            return EdgeSwipeOutcome::Ignored;
        };
        let (primary, cross) = self.delta_along(x, y);
        let pos = if matches!(axis, DragAxis::SheetDown) {
            y
        } else {
            x
        };
        if !self.dragging {
            if primary <= -cfg.drag_slop || (cross > cfg.drag_slop && cross > primary.abs()) {
                self.reset();
                return EdgeSwipeOutcome::Ignored;
            }
            if primary < cfg.drag_slop {
                return EdgeSwipeOutcome::Pending;
            }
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

    pub(crate) fn up(
        &mut self,
        cfg: EdgeSwipeConfig,
        pointer_id: u32,
        x: f32,
        y: f32,
        ts_us: u64,
    ) -> EdgeSwipeOutcome {
        let Some(axis) = self.axis.filter(|_| self.pointer_id == pointer_id) else {
            return EdgeSwipeOutcome::Ignored;
        };
        if !self.dragging {
            self.reset();
            return EdgeSwipeOutcome::Ignored;
        }
        let p = if x.is_finite() && y.is_finite() {
            let pos = if matches!(axis, DragAxis::SheetDown) {
                y
            } else {
                x
            };
            self.step_velocity(pos, ts_us);
            clamp_unit(self.delta_along(x, y).0 / self.span)
        } else {
            let delta = match axis {
                DragAxis::SheetDown => self.last_pos - self.start_y,
                DragAxis::DrawerLeading { rtl: false } => self.start_x - self.last_pos,
                DragAxis::DrawerLeading { rtl: true } => self.last_pos - self.start_x,
            };
            clamp_unit(delta / self.span)
        };
        let speed = if self.velocity_dp_s.is_finite() {
            self.velocity_dp_s
        } else {
            0.0
        };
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
        if self.axis.is_none() || self.pointer_id != pointer_id {
            return EdgeSwipeOutcome::Ignored;
        }
        let was_dragging = self.dragging;
        self.reset();
        if was_dragging {
            EdgeSwipeOutcome::Cancelled
        } else {
            EdgeSwipeOutcome::Ignored
        }
    }
}
