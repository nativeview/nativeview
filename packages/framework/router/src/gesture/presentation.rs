//! Zero-allocation drag recognizer for `RoutePresentation::Sheet` and `RoutePresentation::Drawer`.

use super::{DragVelocity, EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipeVisual, clamp_unit};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragAxis {
    SheetDown,
    Horizontal,
    DrawerLeading { rtl: bool },
}

/// Zero-allocation drag recognizer for `RoutePresentation::Sheet` (downward vertical drag) and
/// `RoutePresentation::Drawer` (horizontal drag toward the leading edge in LTR/RTL).
#[derive(Clone, Copy, Default)]
pub(crate) struct PresentationDrag {
    axis: Option<DragAxis>,
    pub(crate) dragging: bool,
    pub(super) pointer_id: u32,
    pub(super) start_x: f32,
    start_y: f32,
    velocity: DragVelocity,
    pub(super) span: f32,
    pub(crate) release: (f32, f32),
}

impl PresentationDrag {
    pub(crate) fn reset(&mut self) {
        self.axis = None;
        self.dragging = false;
        self.velocity = DragVelocity::default();
    }

    pub(crate) fn is_armed(&self) -> bool {
        self.axis.is_some()
    }

    /// Whether the followed contact drags already (`None` without one).
    pub(crate) fn contact_drags(&self) -> Option<bool> {
        self.is_armed().then_some(self.dragging)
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
        if (self.is_armed() && self.pointer_id != pointer_id)
            || pointer_id == nativeview_abi::NV_POINTER_ID_ALL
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
        let pos = if matches!(axis, DragAxis::SheetDown) {
            y
        } else {
            x
        };
        self.velocity = DragVelocity::new(pos, ts_us);
        self.span = span;
        EdgeSwipeOutcome::Pending
    }

    fn delta_along(&self, x: f32, y: f32) -> (f32, f32) {
        match self.axis {
            Some(DragAxis::Horizontal) => (x - self.start_x, (y - self.start_y).abs()),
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

    pub(crate) fn velocity_dp_s(&self) -> f32 {
        self.velocity.speed
    }

    fn axis_position(&self, x: f32, y: f32) -> (f32, bool) {
        let flipped = matches!(self.axis, Some(DragAxis::DrawerLeading { rtl: false }));
        let pos = if self.axis == Some(DragAxis::SheetDown) { y } else { x };
        (pos, flipped)
    }

    pub(crate) fn update_velocity(&mut self, x: f32, y: f32, ts_us: u64) {
        let (pos, flipped) = self.axis_position(x, y);
        self.velocity.sample(pos, ts_us, flipped);
    }

    pub(super) fn lift(&mut self, x: f32, y: f32, ts_us: u64) {
        let (pos, flipped) = self.axis_position(x, y);
        self.velocity.lift(pos, ts_us, flipped);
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
        self.update_velocity(x, y, ts_us);
        if !self.dragging {
            let primary = if axis == DragAxis::Horizontal {
                primary.abs()
            } else {
                primary
            };
            if primary < -cfg.drag_slop || (cross > cfg.drag_slop && cross > primary.abs()) {
                self.reset();
                return EdgeSwipeOutcome::Ignored;
            }
            if primary <= cfg.drag_slop {
                return EdgeSwipeOutcome::Pending;
            }
            self.dragging = true;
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
            self.lift(x, y, ts_us);
            clamp_unit(self.delta_along(x, y).0 / self.span)
        } else {
            let delta = match axis {
                DragAxis::SheetDown => self.velocity.latest - self.start_y,
                DragAxis::DrawerLeading { rtl: false } => self.start_x - self.velocity.latest,
                DragAxis::Horizontal | DragAxis::DrawerLeading { rtl: true } => {
                    self.velocity.latest - self.start_x
                }
            };
            clamp_unit(delta / self.span)
        };
        let speed = self.velocity.speed;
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
}
