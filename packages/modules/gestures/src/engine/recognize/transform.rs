//! Pinch and rotation over `PinchTransformRecognizer` (2..=10 contacts; a joining or leaving
//! 3rd+ contact re-anchors without a jump) and over OS trackpad `Magnify` / `Rotate` streams.
//! A pinch activates on the scale slop only, a rotation on the angle slop only.

use nativeview_abi::NvTrackpadPhase;
use nativeview_engine::ext::gesture::{
    GestureState, PinchConfig as CoreConfig, PinchPhase, PinchSample, PinchTransformRecognizer,
    PointerSample, TrackpadGestureKind, TrackpadSample,
};
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};
use nativeview_tables::tables::TouchAction;

use super::{Step, StepCx};
use crate::config::{PinchConfig, RotateConfig};
use crate::events::{GestureCommon, GestureEvent, PinchEvent, RotateEvent};

#[derive(Debug, Clone, Copy)]
pub(crate) struct TransformRec {
    rotate: bool,
    allow_trackpad: bool,
    rec: PinchTransformRecognizer,
    /// Driven by a trackpad stream (no contacts).
    trackpad: bool,
    /// Cumulative scale (pinch) or rotation (rotate).
    value: f32,
    emitted: f32,
    focal: [f32; 2],
    velocity: VelocityTracker,
}

impl TransformRec {
    fn new(rotate: bool, allow_trackpad: bool, core: CoreConfig) -> Self {
        Self {
            rotate,
            allow_trackpad,
            rec: PinchTransformRecognizer::new(core),
            trackpad: false,
            value: if rotate { 0.0 } else { 1.0 },
            emitted: if rotate { 0.0 } else { 1.0 },
            focal: [0.0; 2],
            velocity: VelocityTracker::new(VelocityTrackerConfig::DRAG),
        }
    }

    pub(crate) fn pinch(c: PinchConfig) -> Self {
        let core = CoreConfig {
            min_span_dp: c.min_span_dp,
            scale_slop: c.scale_slop,
            rotation_slop_rad: f32::INFINITY,
            pan_slop_dp: f32::INFINITY,
        };
        Self::new(false, c.allow_trackpad, core)
    }

    pub(crate) fn rotate(c: RotateConfig) -> Self {
        let core = CoreConfig {
            min_span_dp: c.min_span_dp,
            scale_slop: f32::INFINITY,
            rotation_slop_rad: c.rotation_slop_rad,
            pan_slop_dp: f32::INFINITY,
        };
        Self::new(true, c.allow_trackpad, core)
    }

    pub(crate) fn accepts_trackpad(&self, rotate: bool) -> bool {
        self.allow_trackpad && self.rotate == rotate && self.rec.pointer_count() == 0
    }

    /// Drops contact `key` (the host took it).
    pub(crate) fn forget(&mut self, key: nativeview_engine::tracker::PointerKey) {
        let _ = self.rec.pointer_cancel(key);
    }

    /// Back to `Undetermined`; tracked contacts stay (they are still down) but recognition
    /// restarts from where they are now (no cumulative scale / rotation, not active).
    pub(crate) fn reset(&mut self) {
        let mut keep = self.rec;
        keep.rearm();
        *self = Self {
            rec: keep,
            ..Self::new(self.rotate, self.allow_trackpad, CoreConfig::new())
        };
    }

    fn start_values(&mut self, cx: &StepCx<'_>) {
        self.value = if self.rotate { 0.0 } else { 1.0 };
        self.emitted = self.value;
        self.velocity.start(cx.ms());
    }

    /// Takes the cumulative value of an active core sample.
    fn take(&mut self, s: &PinchSample, ms: u64) {
        let value = if self.rotate { s.rotation_rad } else { s.scale };
        self.velocity.record_at(value - self.value, ms);
        self.value = value;
        self.focal = s.focal_point;
    }

    pub(crate) fn down(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        if self.trackpad {
            return Step::None;
        }
        let u = self.rec.pointer_down(s.key, [s.x, s.y], TouchAction::AUTO);
        self.focal = u.sample.focal_point;
        if cx.rc.state == GestureState::Undetermined && u.phase == PinchPhase::Armed {
            self.start_values(cx);
            Step::Begin
        } else {
            Step::None
        }
    }

    pub(crate) fn moved(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        if self.trackpad {
            return Step::None;
        }
        let u = self.rec.pointer_move(s.key, [s.x, s.y]);
        if u.phase != PinchPhase::Active || !cx.live() {
            return Step::None;
        }
        self.take(&u.sample, cx.ms());
        if cx.rc.state == GestureState::Began {
            Step::Activate
        } else {
            Step::Update
        }
    }

    pub(crate) fn up(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        if self.trackpad {
            return Step::None;
        }
        let u = self.rec.pointer_up(s.key);
        match (cx.rc.state, u.phase) {
            (GestureState::Active, PinchPhase::Ended) => Step::End,
            (GestureState::Began, _) if self.rec.pointer_count() < 2 => Step::Fail,
            _ => Step::None,
        }
    }

    pub(crate) fn trackpad(&mut self, cx: &mut StepCx<'_>, t: &TrackpadSample) -> Step {
        if (t.kind == TrackpadGestureKind::Rotate) != self.rotate {
            return Step::None;
        }
        if cx.rc.state == GestureState::Undetermined {
            self.trackpad = true;
            self.start_values(cx);
        }
        self.focal = [t.x, t.y];
        let before = self.value;
        if self.rotate {
            self.value += t.delta;
        } else {
            self.value = (self.value * t.delta).max(1e-4);
        }
        self.velocity.record_at(self.value - before, cx.ms());
        match (cx.rc.state, t.phase) {
            (GestureState::Undetermined, NvTrackpadPhase::Began) => Step::Begin,
            (_, NvTrackpadPhase::Cancelled) => Step::Cancel,
            (GestureState::Active, NvTrackpadPhase::Ended) => Step::End,
            (_, NvTrackpadPhase::Ended) => Step::Fail,
            (GestureState::Active, _) => Step::Update,
            _ => Step::Activate,
        }
    }

    pub(crate) fn event(&mut self, mut common: GestureCommon) -> GestureEvent {
        [common.x, common.y] = self.focal;
        let ms = common.timestamp.0 / 1_000;
        // The delta since the previous *event* (samples may be coalesced between events).
        let delta = if self.rotate {
            self.value - self.emitted
        } else {
            self.value / self.emitted.max(1e-4)
        };
        self.emitted = self.value;
        let velocity = self.velocity.velocity_at(ms);
        if self.rotate {
            GestureEvent::Rotate(RotateEvent {
                common,
                rotation_rad: self.value,
                rotation_delta_rad: delta,
                velocity_rad_s: velocity,
            })
        } else {
            GestureEvent::Pinch(PinchEvent {
                common,
                scale: self.value,
                scale_delta: delta,
                velocity,
            })
        }
    }
}
