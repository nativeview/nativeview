//! Pan: the centroid of the tracked contacts. Contacts joining or leaving re-anchor the centroid
//! so the translation never jumps. Activation follows React Native Gesture Handler: fail offsets
//! first, then active offsets / the minimum distance, a long-press hold, or an explicit command.

use nativeview_abi::TimestampUs;
use nativeview_engine::ext::gesture::{GestureState, PointerSample};
use nativeview_engine::tracker::PointerType;
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};

use super::{Step, StepCx};
use crate::config::PanConfig;
use crate::events::{GestureCommon, PanEvent};

#[derive(Debug, Clone, Copy)]
pub(crate) struct PanRec {
    pub(crate) cfg: PanConfig,
    anchor: [f32; 2],
    translation: [f32; 2],
    emitted: [f32; 2],
    velocity: [VelocityTracker; 2],
    held: bool,
    kind: PointerType,
    last_ms: u64,
}

impl PanRec {
    pub(crate) fn new(cfg: PanConfig) -> Self {
        Self {
            cfg,
            anchor: [0.0; 2],
            translation: [0.0; 2],
            emitted: [0.0; 2],
            velocity: [VelocityTracker::new(VelocityTrackerConfig::DRAG); 2],
            held: false,
            kind: PointerType::Touch,
            last_ms: 0,
        }
    }

    fn reanchor(&mut self, cx: &StepCx<'_>) {
        if let Some(c) = cx.centroid() {
            self.anchor = c;
        }
    }

    /// A fresh pan anchored at `centroid` (a first down, or an app `Begin` command).
    pub(crate) fn restart(
        &mut self,
        centroid: Option<[f32; 2]>,
        kind: PointerType,
        ts: TimestampUs,
    ) {
        let ms = ts.0 / 1_000;
        *self = Self {
            anchor: centroid.unwrap_or_default(),
            kind,
            last_ms: ms,
            ..Self::new(self.cfg)
        };
        for v in &mut self.velocity {
            v.start(ms);
        }
    }

    /// The hold passed and enough contacts are down.
    fn hold_activates(&self, cx: &StepCx<'_>) -> bool {
        self.held
            && cx.rc.state == GestureState::Began
            && !self.cfg.manual_activation
            && cx.count() >= self.cfg.pointers.min_pointers
    }

    pub(crate) fn down(&mut self, cx: &mut StepCx<'_>) -> Step {
        match cx.rc.state {
            GestureState::Undetermined => {
                self.restart(cx.centroid(), cx.kind(), cx.ts);
                if let Some(ms) = self.cfg.activate_after_long_press_ms {
                    cx.rc.set_deadline(ms.raw());
                }
                Step::Begin
            }
            GestureState::Began if cx.count() > self.cfg.pointers.max_pointers => Step::Fail,
            _ => {
                self.reanchor(cx);
                // A contact joining after the hold may complete `min_pointers`.
                if self.hold_activates(cx) {
                    Step::Activate
                } else {
                    Step::None
                }
            }
        }
    }

    /// The centroid moved to `c`.
    fn track(&mut self, c: [f32; 2], ms: u64) {
        let d = [c[0] - self.anchor[0], c[1] - self.anchor[1]];
        self.anchor = c;
        self.translation[0] += d[0];
        self.translation[1] += d[1];
        self.last_ms = ms;
        self.velocity[0].record_at(d[0], ms);
        self.velocity[1].record_at(d[1], ms);
    }

    pub(crate) fn moved(&mut self, cx: &mut StepCx<'_>) -> Step {
        if !cx.live() {
            return Step::None;
        }
        let Some(c) = cx.centroid() else {
            return Step::None;
        };
        self.track(c, cx.ms());
        if cx.rc.state == GestureState::Active {
            return Step::Update;
        }
        let [tx, ty] = self.translation;
        let fails = |r: Option<crate::OffsetRange>, v: f32| r.is_some_and(|r| r.exceeded_by(v));
        if fails(self.cfg.fail_offset_x, tx) || fails(self.cfg.fail_offset_y, ty) {
            return Step::Fail;
        }
        let distance = tx.hypot(ty);
        let slop = cx.rc.slop(self.kind);
        if self.cfg.activate_after_long_press_ms.is_some() {
            // Moving before the hold fails; after it the pan is already active.
            return if !self.held && distance > slop {
                Step::Fail
            } else {
                Step::None
            };
        }
        if self.cfg.manual_activation || cx.count() < self.cfg.pointers.min_pointers {
            return Step::None;
        }
        let actives = (self.cfg.active_offset_x, self.cfg.active_offset_y);
        let by_offset = fails(actives.0, tx) || fails(actives.1, ty);
        let min = match (self.cfg.min_distance_dp, actives) {
            (d, _) if d > 0.0 => Some(d),
            (_, (None, None)) => Some(slop),
            _ => None,
        };
        if by_offset || min.is_some_and(|m| distance >= m) {
            Step::Activate
        } else {
            Step::None
        }
    }

    pub(crate) fn up(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        let n = cx.count();
        match cx.rc.state {
            GestureState::Active if n < self.cfg.pointers.min_pointers => {
                // A release away from the last move is the last movement (the centroid before the
                // lift); a release in place adds no zero sample that would damp the velocity.
                let rest = cx.centroid().unwrap_or_default();
                let k = f32::from(n);
                let before = [
                    (rest[0] * k + s.x) / (k + 1.0),
                    (rest[1] * k + s.y) / (k + 1.0),
                ];
                if before != self.anchor {
                    self.track(before, cx.ms());
                }
                Step::End
            }
            GestureState::Began if n == 0 => Step::Fail,
            _ => {
                self.reanchor(cx);
                Step::None
            }
        }
    }

    pub(crate) fn deadline(&mut self, cx: &mut StepCx<'_>) -> Step {
        self.held = true;
        if self.hold_activates(cx) {
            Step::Activate
        } else {
            Step::None
        }
    }

    pub(crate) fn event(&mut self, mut common: GestureCommon) -> PanEvent {
        if common.pointer_count > 0 {
            [common.x, common.y] = self.anchor;
        }
        let ms = (common.timestamp.0 / 1_000).max(self.last_ms);
        let [tx, ty] = self.translation;
        let delta = [tx - self.emitted[0], ty - self.emitted[1]];
        self.emitted = self.translation;
        PanEvent {
            common,
            translation_x: tx,
            translation_y: ty,
            delta_x: delta[0],
            delta_y: delta[1],
            velocity_x: self.velocity[0].velocity_at(ms),
            velocity_y: self.velocity[1].velocity_at(ms),
        }
    }
}
