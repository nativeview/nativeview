//! [`TwoFingerTapRecognizer`]: two contacts down together and lifted quickly without moving
//! (zoom out on a map, undo).

use nativeview_abi::TimestampMs;
use nativeview_engine::ext::gesture::{GestureState, PointerSample};
use nativeview_engine::tracker::PointerKey;

use super::{CustomGesturePayload, GestureAction, GestureRecognizer, RecognizerCx};
use crate::config::{CustomConfig, PointerFilter, PointerKinds};
use crate::handle::RecognizerKindId;

/// Recognizes exactly two contacts that both go down, stay within the slop and all lift within
/// `max_duration_ms` of the first down (a deadline: a longer hold fails it at once, unblocking
/// the gestures that wait for it).
///
/// Parameters ([`TwoFingerTapRecognizer::config`]): `[max_duration_ms, max_distance_dp, 0, 0]`
/// (`0` = 300 ms / the OS slop). It completes on the last release with
/// `[focal x, focal y, duration_ms as float]` (the focal point of the two downs).
#[derive(Debug, Clone, Copy, Default)]
pub struct TwoFingerTapRecognizer {
    contacts: [Option<(PointerKey, [f32; 2])>; 2],
    lifted: u8,
    start_ms: TimestampMs,
}

impl TwoFingerTapRecognizer {
    /// The kind id (`nv.gestures.two_finger_tap`).
    pub const KIND: RecognizerKindId = RecognizerKindId::of("nv.gestures.two_finger_tap");
    /// Default longest tap (ms).
    pub const DEFAULT_MAX_DURATION_MS: u32 = 300;

    /// A touch / pen leaf (`0` = defaults).
    pub fn config(max_duration_ms: u32, max_distance_dp: f32) -> CustomConfig {
        CustomConfig {
            kind_id: Self::KIND,
            params: [max_duration_ms, max_distance_dp.to_bits(), 0, 0],
            pointers: PointerFilter {
                kinds: PointerKinds::TOUCH.union(PointerKinds::PEN),
                ..PointerFilter::DEFAULT
            },
        }
    }

    fn max_ms(cx: &RecognizerCx) -> u32 {
        match cx.params[0] {
            0 => Self::DEFAULT_MAX_DURATION_MS,
            ms => ms,
        }
    }

    fn index(&self, key: PointerKey) -> Option<usize> {
        self.contacts
            .iter()
            .position(|c| c.is_some_and(|(k, _)| k == key))
    }
}

impl GestureRecognizer for TwoFingerTapRecognizer {
    fn kind_id(&self) -> RecognizerKindId {
        Self::KIND
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    fn on_pointer_down(&mut self, cx: &mut RecognizerCx, s: &PointerSample) -> GestureAction {
        match self.contacts {
            [None, _] => {
                *self = Self {
                    contacts: [Some((s.key, [s.x, s.y])), None],
                    lifted: 0,
                    start_ms: TimestampMs(s.timestamp.0 / 1_000),
                };
                cx.set_deadline(Self::max_ms(cx));
                GestureAction::Begin
            }
            // The second contact must land before the first lifts.
            [Some(_), None] if self.lifted == 0 => {
                self.contacts[1] = Some((s.key, [s.x, s.y]));
                GestureAction::None
            }
            _ => GestureAction::Fail,
        }
    }

    fn on_pointer_move(&mut self, cx: &mut RecognizerCx, s: &PointerSample) -> GestureAction {
        let Some((_, [x, y])) = self.index(s.key).and_then(|i| self.contacts[i]) else {
            return GestureAction::None;
        };
        let d = cx.param_f32(1);
        let max = if d.is_finite() && d > 0.0 {
            d
        } else {
            cx.slop(s.key.kind)
        };
        if (s.x - x).hypot(s.y - y) > max {
            GestureAction::Fail
        } else {
            GestureAction::None
        }
    }

    fn on_pointer_up(&mut self, cx: &mut RecognizerCx, s: &PointerSample) -> GestureAction {
        if self.index(s.key).is_none() {
            return GestureAction::None;
        }
        self.lifted += 1;
        let [Some((_, a)), Some((_, b))] = self.contacts else {
            return GestureAction::Fail;
        };
        if self.lifted < 2 {
            return GestureAction::None;
        }
        let elapsed = (s.timestamp.0 / 1_000).saturating_sub(self.start_ms.raw());
        if elapsed > u64::from(Self::max_ms(cx)) {
            return GestureAction::Fail;
        }
        GestureAction::End(CustomGesturePayload::from_f32([
            (a[0] + b[0]) * 0.5,
            (a[1] + b[1]) * 0.5,
            elapsed as f32,
        ]))
    }

    fn on_pointer_cancel(&mut self, _cx: &mut RecognizerCx, key: PointerKey) -> GestureAction {
        if self.index(key).is_some() {
            GestureAction::Cancel
        } else {
            GestureAction::None
        }
    }

    fn on_deadline(&mut self, cx: &mut RecognizerCx, _now_ms: u64) -> GestureAction {
        if cx.state == GestureState::Began {
            GestureAction::Fail
        } else {
            GestureAction::None
        }
    }
}
