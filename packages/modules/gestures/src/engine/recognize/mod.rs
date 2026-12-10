//! The built-in recognizers. Each turns samples into a [`Step`] (the transition it wants); the
//! engine applies steps through the shared state machine, composition and arbitration, so a
//! recognizer never decides alone whether it may activate.

mod long_press;
mod pan;
mod swipe;
mod tap;
mod transform;

use nativeview_abi::{NvGesturePhase, NvGestureTouchPhase, TimestampUs};
use nativeview_engine::ext::gesture::{GestureState, PointerSample, TrackpadSample};
use nativeview_engine::tracker::PointerType;

use super::pointers::{PointerTable, count};
use crate::CustomConfig;
use crate::custom::{CustomGesturePayload, CustomRef, RecognizerCx};
use crate::events::{CustomEvent, GestureCommon, GestureEvent, StateChangeEvent, TouchSnapshot};
use crate::handle::GestureHandle;
use crate::recognizer::Recognizer;

pub(crate) use long_press::LongPressRec;
pub(crate) use pan::PanRec;
pub(crate) use swipe::SwipeRec;
pub(crate) use tap::TapRec;
pub(crate) use transform::TransformRec;

/// The transition a recognizer wants after a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    None,
    /// `Undetermined → Began`.
    Begin,
    /// `Began → Active` (arbitrated).
    Activate,
    /// The active gesture moved.
    Update,
    /// `Active → End`.
    End,
    /// A discrete gesture completed: activate (arbitrated) and end at once.
    Finish,
    /// `Began → Failed`.
    Fail,
    /// `Began | Active → Cancelled`.
    Cancel,
    /// A manual recognizer's touch sample (reported in `Began` and `Active`).
    Touch,
}

/// What a recognizer sees during one sample.
pub(crate) struct StepCx<'a> {
    /// Settings, viewport, the instance's state before the step, deadline requests.
    pub(crate) rc: RecognizerCx,
    /// The contacts the instance tracks after the sample (a released contact is gone).
    pub(crate) ptrs: u16,
    pub(crate) pointers: &'a PointerTable,
    pub(crate) ts: TimestampUs,
}

impl StepCx<'_> {
    #[inline]
    pub(crate) fn ms(&self) -> u64 {
        self.ts.0 / 1_000
    }

    #[inline]
    pub(crate) fn count(&self) -> u8 {
        count(self.ptrs)
    }

    #[inline]
    pub(crate) fn centroid(&self) -> Option<[f32; 2]> {
        self.pointers.centroid(self.ptrs)
    }

    /// `configured` when positive, else the OS slop of `kind`.
    #[inline]
    pub(crate) fn distance_or_slop(&self, configured: f32, kind: PointerType) -> f32 {
        if configured > 0.0 {
            configured
        } else {
            self.rc.slop(kind)
        }
    }

    /// Travel of contact `s` from its down point.
    pub(crate) fn travel(&self, s: &PointerSample) -> f32 {
        self.pointers
            .index_of(s.key)
            .and_then(|i| self.pointers.get(i))
            .map_or(0.0, |c| (s.x - c.down[0]).hypot(s.y - c.down[1]))
    }

    #[inline]
    pub(crate) fn live(&self) -> bool {
        self.rc.state.is_live()
    }

    /// The device of the first tracked contact.
    #[inline]
    pub(crate) fn kind(&self) -> PointerType {
        self.pointers.kind_of(self.ptrs)
    }
}

/// A custom leaf's recognizer object and last payload.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CustomRec {
    pub(crate) cfg: CustomConfig,
    pub(crate) object: Option<CustomRef>,
    pub(crate) payload: CustomGesturePayload,
}

/// Per-kind recognizer state (fixed size, `Copy`).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Rec {
    Tap(TapRec),
    LongPress(LongPressRec),
    Pan(PanRec),
    Swipe(SwipeRec),
    Transform(TransformRec),
    Manual,
    Custom(CustomRec),
}

/// What a recognizer claims from the host when it activates (not when it completes at once).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Claim {
    /// Its contacts (`pointercancel` to the app).
    Pointers,
    /// Its contacts and their long-press menus.
    PointersAndMenu,
    /// Its contacts and every host scroll.
    PointersAndScroll,
}

impl Rec {
    pub(crate) fn new(r: Recognizer) -> Self {
        match r {
            Recognizer::Tap(c) => Self::Tap(TapRec::new(c)),
            Recognizer::LongPress(c) => Self::LongPress(LongPressRec::new(c)),
            Recognizer::Pan(c) => Self::Pan(PanRec::new(c)),
            Recognizer::Swipe(c) => Self::Swipe(SwipeRec::new(c)),
            Recognizer::Pinch(c) => Self::Transform(TransformRec::pinch(c)),
            Recognizer::Rotate(c) => Self::Transform(TransformRec::rotate(c)),
            Recognizer::Manual(_) => Self::Manual,
            Recognizer::Custom(cfg) => Self::Custom(CustomRec {
                cfg,
                object: None,
                payload: CustomGesturePayload::default(),
            }),
        }
    }

    pub(crate) fn claim(&self) -> Claim {
        match self {
            Self::LongPress(_) => Claim::PointersAndMenu,
            Self::Transform(_) => Claim::PointersAndScroll,
            _ => Claim::Pointers,
        }
    }

    pub(crate) fn down(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        match self {
            Self::Tap(r) => r.down(cx, s),
            Self::LongPress(r) => r.down(cx, s),
            Self::Pan(r) => r.down(cx),
            Self::Swipe(r) => r.down(cx),
            Self::Transform(r) => r.down(cx, s),
            Self::Manual if cx.rc.state == GestureState::Undetermined => Step::Begin,
            Self::Manual => Step::Touch,
            Self::Custom(_) => Step::None,
        }
    }

    pub(crate) fn moved(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        match self {
            Self::Tap(r) => r.moved(cx, s),
            Self::LongPress(r) => r.moved(cx, s),
            Self::Pan(r) => r.moved(cx),
            Self::Swipe(r) => r.moved(cx),
            Self::Transform(r) => r.moved(cx, s),
            Self::Manual if cx.live() => Step::Touch,
            Self::Manual | Self::Custom(_) => Step::None,
        }
    }

    pub(crate) fn up(&mut self, cx: &mut StepCx<'_>, s: &PointerSample) -> Step {
        match self {
            Self::Tap(r) => r.up(cx, s),
            Self::LongPress(r) => r.up(cx),
            Self::Pan(r) => r.up(cx, s),
            Self::Swipe(r) => r.up(cx, s),
            Self::Transform(r) => r.up(cx, s),
            Self::Manual => match (cx.rc.state, cx.count()) {
                (GestureState::Began, 0) => Step::Fail,
                (GestureState::Active, 0) => Step::End,
                (s, _) if s.is_live() => Step::Touch,
                _ => Step::None,
            },
            Self::Custom(_) => Step::None,
        }
    }

    pub(crate) fn trackpad(&mut self, cx: &mut StepCx<'_>, t: &TrackpadSample) -> Step {
        match self {
            Self::Transform(r) => r.trackpad(cx, t),
            _ => Step::None,
        }
    }

    pub(crate) fn deadline(&mut self, cx: &mut StepCx<'_>) -> Step {
        match self {
            Self::Tap(r) => r.deadline(cx),
            Self::LongPress(r) => r.deadline(cx),
            Self::Pan(r) => r.deadline(cx),
            Self::Swipe(r) => r.deadline(cx),
            _ => Step::None,
        }
    }

    /// A contact went down on a node outside this instance's node.
    pub(crate) fn foreign_down(&self, state: GestureState) -> Step {
        match self {
            Self::Tap(r) if state == GestureState::Began && r.awaiting() => Step::Fail,
            _ => Step::None,
        }
    }

    /// Whether the recognizer takes trackpad samples of this stream.
    pub(crate) fn accepts_trackpad(&self, rotate: bool) -> bool {
        match self {
            Self::Transform(r) => r.accepts_trackpad(rotate),
            Self::Custom(_) => true,
            _ => false,
        }
    }

    /// The state machine reset to `Undetermined`.
    pub(crate) fn reset(&mut self) {
        match self {
            Self::Tap(r) => *r = TapRec::new(r.cfg),
            Self::LongPress(r) => *r = LongPressRec::new(r.cfg),
            Self::Pan(r) => *r = PanRec::new(r.cfg),
            Self::Swipe(r) => *r = SwipeRec::new(r.cfg),
            Self::Transform(r) => r.reset(),
            Self::Manual => {}
            Self::Custom(c) => c.payload = CustomGesturePayload::default(),
        }
    }

    /// The event reporting `to` (shared fields filled by the engine; the recognizer may refine
    /// the focal point).
    pub(crate) fn event(
        &mut self,
        common: GestureCommon,
        from: GestureState,
        handle: GestureHandle,
    ) -> GestureEvent {
        match self {
            Self::Tap(r) => GestureEvent::Tap(r.event(common)),
            Self::LongPress(r) => GestureEvent::LongPress(r.event(common)),
            Self::Pan(r) => GestureEvent::Pan(r.event(common)),
            Self::Swipe(r) => GestureEvent::Swipe(r.event(common)),
            Self::Transform(r) => r.event(common),
            Self::Manual => {
                // A touch sample reports the unchanged state: `from == to`.
                let (from, to) = match common.phase {
                    NvGesturePhase::Update => (from.phase(), from.phase()),
                    to => (from.phase(), to),
                };
                // The engine fills in the contact change and the contacts.
                GestureEvent::StateChange(StateChangeEvent {
                    common,
                    from,
                    to,
                    handle,
                    touch: NvGestureTouchPhase::None,
                    touches: TouchSnapshot::default(),
                })
            }
            Self::Custom(c) => GestureEvent::Custom(CustomEvent {
                common,
                payload: c.payload,
            }),
        }
    }
}
