//! Tap / multi tap: every contact lifts within the slop and the time limit (a deadline, so a
//! held contact fails the tap and unblocks the gestures waiting for it); a multi tap waits up to
//! `max_delay_ms` for each next tap of the same device and button within `max_spacing_dp` of the
//! first.

use nativeview_engine::ext::gesture::{GestureState, PointerSample};
use nativeview_engine::tracker::PointerType;

use super::{Step, StepCx};
use crate::config::TapConfig;
use crate::events::{GestureCommon, TapEvent};

#[derive(Debug, Clone, Copy)]
pub(crate) struct TapRec {
    pub(crate) cfg: TapConfig,
    taps: u32,
    first: [f32; 2],
    pos: [f32; 2],
    down_ms: u64,
    awaiting: bool,
    max_count: u8,
    pointer_type: PointerType,
    button: u8,
}

impl TapRec {
    pub(crate) fn new(cfg: TapConfig) -> Self {
        Self {
            cfg,
            taps: 0,
            first: [0.0; 2],
            pos: [0.0; 2],
            down_ms: 0,
            awaiting: false,
            max_count: 0,
            pointer_type: PointerType::Touch,
            button: 0,
        }
    }

    /// Between two taps of a multi tap.
    #[inline]
    pub(crate) fn awaiting(&self) -> bool {
        self.awaiting
    }

    /// Longest press of one tap (ms).
    fn max_ms(&self) -> u32 {
        match self.cfg.max_duration_ms.raw() {
            0 => TapConfig::DEFAULT_MAX_DURATION_MS,
            ms => ms,
        }
    }

    pub(crate) fn down(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        match cx.rc.state {
            GestureState::Undetermined => {
                *self = Self {
                    first: [s.x, s.y],
                    pos: [s.x, s.y],
                    down_ms: cx.ms(),
                    max_count: cx.count(),
                    pointer_type: s.key.kind,
                    button: s.button,
                    ..Self::new(self.cfg)
                };
                cx.rc.set_deadline(self.max_ms());
                Step::Begin
            }
            GestureState::Began if self.awaiting => {
                let spacing = if self.cfg.max_spacing_dp > 0.0 {
                    self.cfg.max_spacing_dp
                } else {
                    TapConfig::DEFAULT_SPACING_DP
                };
                let far = (s.x - self.first[0]).hypot(s.y - self.first[1]) > spacing;
                if far || (s.key.kind, s.button) != (self.pointer_type, self.button) {
                    return Step::Fail;
                }
                self.awaiting = false;
                self.down_ms = cx.ms();
                self.max_count = cx.count();
                self.pos = [s.x, s.y];
                cx.rc.set_deadline(self.max_ms());
                Step::None
            }
            GestureState::Began => {
                self.max_count = self.max_count.max(cx.count());
                if self.max_count > self.cfg.pointers.max_pointers {
                    Step::Fail
                } else {
                    Step::None
                }
            }
            _ => Step::None,
        }
    }

    pub(crate) fn moved(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        let limit = cx.distance_or_slop(self.cfg.max_distance_dp, s.key.kind);
        if cx.rc.state == GestureState::Began && !self.awaiting && cx.travel(s) > limit {
            Step::Fail
        } else {
            Step::None
        }
    }

    pub(crate) fn up(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        if cx.rc.state != GestureState::Began || self.awaiting || cx.count() > 0 {
            return Step::None;
        }
        if cx.ms().saturating_sub(self.down_ms) > u64::from(self.max_ms())
            || self.max_count < self.cfg.pointers.min_pointers
        {
            return Step::Fail;
        }
        self.taps += 1;
        self.pos = [s.x, s.y];
        if self.taps >= u32::from(self.cfg.count) {
            cx.rc.cancel_deadline();
            return Step::Finish;
        }
        self.awaiting = true;
        cx.rc.set_deadline(match self.cfg.max_delay_ms.raw() {
            0 => cx.rc.settings.double_tap_ms.0,
            ms => ms,
        });
        Step::None
    }

    /// The press lasted too long, or the next tap did not come.
    pub(crate) fn deadline(&mut self, cx: &mut StepCx<'_>) -> Step {
        if cx.rc.state == GestureState::Began {
            Step::Fail
        } else {
            Step::None
        }
    }

    pub(crate) fn event(&self, mut common: GestureCommon) -> TapEvent {
        [common.x, common.y] = self.pos;
        TapEvent {
            common,
            tap_count: self.taps,
            pointer_type: self.pointer_type,
            button: self.button,
        }
    }
}
