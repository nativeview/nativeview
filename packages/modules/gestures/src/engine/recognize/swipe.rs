//! Swipe / fling: decided on release from the dominant release velocity, the travel along it
//! and the duration.

use nativeview_engine::ext::gesture::{GestureState, PointerSample};
use nativeview_engine::tracker::PointerType;
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};

use super::{Step, StepCx};
use crate::config::{SwipeConfig, SwipeDirection};
use crate::events::{GestureCommon, SwipeEvent};

#[derive(Debug, Clone, Copy)]
pub(crate) struct SwipeRec {
    pub(crate) cfg: SwipeConfig,
    start: [f32; 2],
    last: [f32; 2],
    start_ms: u64,
    velocity: [VelocityTracker; 2],
    direction: SwipeDirection,
    release: [f32; 2],
    kind: PointerType,
    /// Most contacts down at once.
    max_count: u8,
}

impl SwipeRec {
    pub(crate) fn new(cfg: SwipeConfig) -> Self {
        Self {
            cfg,
            start: [0.0; 2],
            last: [0.0; 2],
            start_ms: 0,
            velocity: [VelocityTracker::new(VelocityTrackerConfig::DRAG); 2],
            direction: SwipeDirection::empty(),
            release: [0.0; 2],
            kind: PointerType::Touch,
            max_count: 0,
        }
    }

    fn track(&mut self, at: [f32; 2], ms: u64) {
        self.velocity[0].record_at(at[0] - self.last[0], ms);
        self.velocity[1].record_at(at[1] - self.last[1], ms);
        self.last = at;
    }

    /// Moves the anchors by the centroid jump of a joining or leaving contact (no travel).
    fn reanchor(&mut self, c: [f32; 2]) {
        let shift = [c[0] - self.last[0], c[1] - self.last[1]];
        self.start = [self.start[0] + shift[0], self.start[1] + shift[1]];
        self.last = c;
    }

    pub(crate) fn down(&mut self, cx: &mut StepCx<'_>) -> Step {
        let Some(c) = cx.centroid() else {
            return Step::None;
        };
        self.max_count = self.max_count.max(cx.count());
        match cx.rc.state {
            GestureState::Undetermined => {
                *self = Self {
                    start: c,
                    last: c,
                    start_ms: cx.ms(),
                    kind: cx.kind(),
                    max_count: cx.count(),
                    ..Self::new(self.cfg)
                };
                for v in &mut self.velocity {
                    v.start(cx.ms());
                }
                if self.cfg.max_duration_ms.raw() > 0 {
                    cx.rc.set_deadline(self.cfg.max_duration_ms.raw());
                }
                Step::Begin
            }
            GestureState::Began if cx.count() > self.cfg.pointers.max_pointers => Step::Fail,
            _ => {
                self.reanchor(c);
                Step::None
            }
        }
    }

    fn too_long(&self, cx: &StepCx<'_>) -> bool {
        self.cfg.max_duration_ms.raw() > 0
            && cx.ms().saturating_sub(self.start_ms) > u64::from(self.cfg.max_duration_ms.raw())
    }

    pub(crate) fn moved(&mut self, cx: &mut StepCx<'_>) -> Step {
        if cx.rc.state != GestureState::Began {
            return Step::None;
        }
        if let Some(c) = cx.centroid() {
            self.track(c, cx.ms());
        }
        if self.too_long(cx) {
            Step::Fail
        } else {
            Step::None
        }
    }

    pub(crate) fn up(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        if cx.rc.state != GestureState::Began {
            return Step::None;
        }
        if let Some(c) = cx.centroid() {
            // A staggered multi-finger release: the centroid jump is no velocity.
            self.reanchor(c);
            return Step::None;
        }
        self.track([s.x, s.y], cx.ms());
        let v = [
            self.velocity[0].velocity_at(cx.ms()),
            self.velocity[1].velocity_at(cx.ms()),
        ];
        let d = [self.last[0] - self.start[0], self.last[1] - self.start[1]];
        let horizontal = v[0].abs() >= v[1].abs();
        let (speed, travel, dir) = if horizontal {
            (
                v[0],
                d[0],
                if v[0] < 0.0 {
                    SwipeDirection::LEFT
                } else {
                    SwipeDirection::RIGHT
                },
            )
        } else {
            (
                v[1],
                d[1],
                if v[1] < 0.0 {
                    SwipeDirection::UP
                } else {
                    SwipeDirection::DOWN
                },
            )
        };
        self.release = v;
        let min_v = if self.cfg.min_velocity_dp_s > 0.0 {
            self.cfg.min_velocity_dp_s
        } else {
            SwipeConfig::DEFAULT_MIN_VELOCITY_DP_S.max(cx.rc.settings.min_fling_dp_s)
        };
        let min_d = cx.distance_or_slop(self.cfg.min_distance_dp, self.kind);
        // Travel must point the same way as the velocity.
        let ok = self.cfg.directions.contains(dir)
            && self.max_count >= self.cfg.pointers.min_pointers
            && speed.abs() >= min_v
            && travel * speed.signum() >= min_d
            && !self.too_long(cx);
        if ok {
            self.direction = dir;
            Step::Finish
        } else {
            Step::Fail
        }
    }

    /// `max_duration_ms` passed before the release.
    pub(crate) fn deadline(&mut self, cx: &mut StepCx<'_>) -> Step {
        if cx.rc.state == GestureState::Began {
            Step::Fail
        } else {
            Step::None
        }
    }

    pub(crate) fn event(&self, mut common: GestureCommon) -> SwipeEvent {
        [common.x, common.y] = self.last;
        SwipeEvent {
            common,
            direction: self.direction,
            velocity_x: self.release[0],
            velocity_y: self.release[1],
        }
    }
}
