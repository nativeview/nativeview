//! Long press: the contacts stay within the slop until the hold time passes (a frame-clock
//! deadline); it stays active until every contact lifts.

use nativeview_engine::ext::gesture::{GestureState, PointerSample};
use nativeview_engine::tracker::PointerType;

use super::{Step, StepCx};
use crate::config::LongPressConfig;
use crate::events::{GestureCommon, LongPressEvent};

#[derive(Debug, Clone, Copy)]
pub(crate) struct LongPressRec {
    pub(crate) cfg: LongPressConfig,
    start_ms: u64,
    pointer_type: PointerType,
}

impl LongPressRec {
    pub(crate) fn new(cfg: LongPressConfig) -> Self {
        Self {
            cfg,
            start_ms: 0,
            pointer_type: PointerType::Touch,
        }
    }

    pub(crate) fn down(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        match cx.rc.state {
            GestureState::Undetermined => {
                *self = Self {
                    start_ms: cx.ms(),
                    pointer_type: s.key.kind,
                    ..Self::new(self.cfg)
                };
                cx.rc.set_deadline(match self.cfg.min_duration_ms.raw() {
                    0 => cx.rc.settings.long_press_ms.0,
                    ms => ms,
                });
                Step::Begin
            }
            GestureState::Began if cx.count() > self.cfg.pointers.max_pointers => Step::Fail,
            _ => Step::None,
        }
    }

    pub(crate) fn moved(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        let limit = cx.distance_or_slop(self.cfg.max_distance_dp, s.key.kind);
        if cx.rc.state == GestureState::Began && cx.travel(s) > limit {
            Step::Fail
        } else {
            Step::None
        }
    }

    pub(crate) fn up(&mut self, cx: &mut StepCx<'_>) -> Step {
        match (cx.rc.state, cx.count()) {
            (GestureState::Active, 0) => Step::End,
            (GestureState::Began, 0) => Step::Fail,
            _ => Step::None,
        }
    }

    pub(crate) fn deadline(&mut self, cx: &mut StepCx<'_>) -> Step {
        match cx.rc.state {
            GestureState::Began if cx.count() >= self.cfg.pointers.min_pointers => Step::Activate,
            GestureState::Began => Step::Fail,
            _ => Step::None,
        }
    }

    pub(crate) fn event(&self, common: GestureCommon) -> LongPressEvent {
        let duration = (common.timestamp.0 / 1_000).saturating_sub(self.start_ms);
        LongPressEvent {
            common,
            duration_ms: nativeview_abi::DurationMs(duration.min(u64::from(u32::MAX)) as u32),
            pointer_type: self.pointer_type,
        }
    }
}
