//! Type-erased gesture callbacks ([`Handlers`]) and the typed views of a [`GestureEvent`]
//! ([`GestureEventType`]) the builder's callbacks receive.

use std::rc::Rc;

use nativeview_abi::{NvGesturePhase, NvGestureTouchPhase};

use crate::engine::GestureStateManager;
use crate::events::{
    CustomEvent, GestureEvent, LongPressEvent, PanEvent, PinchEvent, RotateEvent,
    StateChangeEvent, SwipeEvent, TapEvent, TouchSnapshot,
};

/// A typed view of a [`GestureEvent`]: the argument of a [`Gesture`](super::Gesture)'s
/// callbacks (`TapEvent` for taps, `PanEvent` for pans, [`GestureEvent`] itself for
/// compositions).
pub trait GestureEventType: 'static {
    /// `ev` as `Self` (`None` when it is another recognizer's event).
    fn from_event(ev: &GestureEvent) -> Option<&Self>;
}

impl GestureEventType for GestureEvent {
    fn from_event(ev: &GestureEvent) -> Option<&Self> {
        Some(ev)
    }
}

macro_rules! event_types {
    ($($variant:ident => $ty:ty),*) => {$(
        impl GestureEventType for $ty {
            fn from_event(ev: &GestureEvent) -> Option<&Self> {
                match ev {
                    GestureEvent::$variant(e) => Some(e),
                    _ => None,
                }
            }
        }
    )*};
}

event_types!(Tap => TapEvent, LongPress => LongPressEvent, Pan => PanEvent, Swipe => SwipeEvent,
    Pinch => PinchEvent, Rotate => RotateEvent, StateChange => StateChangeEvent,
    Custom => CustomEvent);

pub(crate) type EventFn = Rc<dyn Fn(&GestureEvent, &GestureStateManager)>;
pub(crate) type FinalizeFn = Rc<dyn Fn(bool)>;
pub(crate) type TouchFn = Rc<dyn Fn(&TouchSnapshot, &GestureStateManager)>;

/// The lifecycle callbacks, by the phase of the event that fires them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hook {
    /// `Began`.
    Begin = 0,
    /// `Active`.
    Start = 1,
    /// `Update`.
    Update = 2,
    /// `End`.
    End = 3,
    /// `Cancelled`.
    Cancel = 4,
    /// Every event.
    Any = 5,
}

const HOOKS: usize = 6;

/// The callbacks registered on one gesture (a recognizer or a composition, whose callbacks every
/// recognizer under it inherits).
#[derive(Clone, Default)]
pub(crate) struct Handlers {
    events: [Vec<EventFn>; HOOKS],
    finalize: Vec<FinalizeFn>,
    /// By touch phase `Down`, `Move`, `Up`, `Cancel`.
    touches: [Vec<TouchFn>; 4],
}

impl Handlers {
    pub(crate) fn on_event(&mut self, hook: Hook, f: EventFn) {
        self.events[hook as usize].push(f);
    }

    pub(crate) fn on_finalize(&mut self, f: FinalizeFn) {
        self.finalize.push(f);
    }

    pub(crate) fn on_touches(&mut self, phase: NvGestureTouchPhase, f: TouchFn) {
        if let Some(i) = touch_index(phase) {
            self.touches[i].push(f);
        }
    }

    /// Appends `other`'s callbacks (a composition's, inherited by its recognizers).
    pub(crate) fn extend(&mut self, other: &Handlers) {
        for (a, b) in self.events.iter_mut().zip(&other.events) {
            a.extend(b.iter().cloned());
        }
        self.finalize.extend(other.finalize.iter().cloned());
        for (a, b) in self.touches.iter_mut().zip(&other.touches) {
            a.extend(b.iter().cloned());
        }
    }

    /// Runs the callbacks `ev` fires, in lifecycle order: the contact change, the transition,
    /// then `on_finalize` when the recognizer left `Began` / `Active`.
    pub(crate) fn fire(&self, ev: &GestureEvent, manager: &GestureStateManager) {
        if let GestureEvent::StateChange(s) = ev
            && let Some(i) = touch_index(s.touch)
        {
            for f in &self.touches[i] {
                f(&s.touches, manager);
            }
        }
        let phase = ev.common().phase;
        let hook = match phase {
            NvGesturePhase::Began => Some(Hook::Begin),
            NvGesturePhase::Active => Some(Hook::Start),
            // A manual recognizer's touch sample is no gesture update.
            NvGesturePhase::Update if !matches!(ev, GestureEvent::StateChange(_)) => {
                Some(Hook::Update)
            }
            NvGesturePhase::End => Some(Hook::End),
            NvGesturePhase::Cancelled => Some(Hook::Cancel),
            _ => None,
        };
        if let Some(hook) = hook {
            for f in &self.events[hook as usize] {
                f(ev, manager);
            }
        }
        for f in &self.events[Hook::Any as usize] {
            f(ev, manager);
        }
        if let Some(success) = terminal(phase) {
            self.finalize_with(success);
        }
    }

    /// Runs `on_finalize(success)`.
    pub(crate) fn finalize_with(&self, success: bool) {
        for f in &self.finalize {
            f(success);
        }
    }
}

/// `Some(success)` for the phases that leave `Began` / `Active`.
pub(crate) const fn terminal(phase: NvGesturePhase) -> Option<bool> {
    match phase {
        NvGesturePhase::End => Some(true),
        NvGesturePhase::Failed | NvGesturePhase::Cancelled => Some(false),
        _ => None,
    }
}

const _: () = {
    assert!(NvGestureTouchPhase::None as usize == 0);
    assert!(NvGestureTouchPhase::Down as usize == 1);
    assert!(NvGestureTouchPhase::Move as usize == 2);
    assert!(NvGestureTouchPhase::Up as usize == 3);
    assert!(NvGestureTouchPhase::Cancel as usize == 4);
};

const fn touch_index(phase: NvGestureTouchPhase) -> Option<usize> {
    (phase as usize).checked_sub(1)
}
