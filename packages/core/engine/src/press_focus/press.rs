//! The press that moves the focus, among the samples of all contacts.

use nativeview_abi::runtime::{MAX_ACTIVE_POINTERS, NvGestureSettings, PointerOutcomeFlags};
use nativeview_abi::{InteractionEvent, TimestampUs};

use crate::tracker::PointerType;

/// One sample of a pointer, as the OS reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusPressSample {
    /// `PointerDown`, `PointerMove`, `PointerUp` or `PointerCancel`. Nothing else matters here.
    pub event: InteractionEvent,
    /// The contact.
    pub id: u32,
    /// Its device.
    pub kind: PointerType,
    /// W3C `button` of a `PointerDown` or `PointerUp`.
    pub button: u8,
    /// Position in logical points.
    pub at: [f32; 2],
    /// When it happened.
    pub timestamp: TimestampUs,
}

/// A finger that can still turn out to be a press.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    id: u32,
    at: [f32; 2],
    since: TimestampUs,
    /// Whether the app captured the contact when it went down (`None`: it has not answered yet).
    is_captured: Option<bool>,
}

/// Finds the press that moves the focus.
///
/// - A mouse presses on the way down, with its primary button.
/// - A finger or a pen presses when it lifts, as in a browser: scrolling a page does not end an edit. It was the only contact,
///   stayed within the slop, lifted before the time of a long press, and no gesture took it.
///
/// The host asks twice for each sample. [`before`](Self::before) comes before the app hears of it, so that what the app
/// focuses in answer to the release of a finger keeps the focus. [`after`](Self::after) comes with the answer of the core to
/// the sample. Samples that go to a native control and not to the core count too, with an empty answer.
#[derive(Debug, Clone, Default)]
pub struct FocusPress {
    down: [u32; MAX_ACTIVE_POINTERS],
    count: usize,
    candidate: Option<Candidate>,
}

impl FocusPress {
    /// Whether `sample` ends the press of a finger or pen that moves the focus.
    pub fn before(&mut self, sample: &FocusPressSample, settings: &NvGestureSettings) -> bool {
        if sample.kind == PointerType::Mouse {
            return false;
        }
        match sample.event {
            InteractionEvent::PointerDown => {
                self.lift(sample.id); // its release was lost
                let is_alone = self.count == 0;
                if let Some(slot) = self.down.get_mut(self.count) {
                    *slot = sample.id;
                    self.count += 1;
                }
                self.candidate = is_alone.then_some(Candidate {
                    id: sample.id,
                    at: sample.at,
                    since: sample.timestamp,
                    is_captured: None,
                });
                false
            }
            InteractionEvent::PointerMove => {
                if self.candidate.is_some_and(|c| c.id == sample.id && !c.is_near(sample.at, settings)) {
                    self.candidate = None;
                }
                false
            }
            InteractionEvent::PointerUp => {
                self.lift(sample.id);
                let hold = u64::from(settings.long_press_ms.0) * 1_000;
                self.candidate.take_if(|c| c.id == sample.id).is_some_and(|c| {
                    c.is_near(sample.at, settings) && sample.timestamp.0.saturating_sub(c.since.0) < hold
                })
            }
            InteractionEvent::PointerCancel => {
                self.lift(sample.id);
                self.candidate = None;
                false
            }
            _ => false,
        }
    }

    /// Whether `sample`, which the core answered with `outcome`, is the press of a mouse that moves the focus.
    pub fn after(&mut self, sample: &FocusPressSample, outcome: PointerOutcomeFlags) -> bool {
        let is_taken = outcome.intersects(PointerOutcomeFlags::CONSUMED | PointerOutcomeFlags::MODAL_BARRIER);
        if sample.kind == PointerType::Mouse {
            return sample.event == InteractionEvent::PointerDown && sample.button == 0 && !is_taken;
        }
        let is_captured = outcome.contains(PointerOutcomeFlags::CLAIMED);
        if let Some(c) = &mut self.candidate {
            // What captures every contact that goes down still gets presses. What captures one later started a gesture.
            let was_captured = *c.is_captured.get_or_insert(is_captured);
            if is_taken || (is_captured && !was_captured) {
                self.candidate = None;
            }
        }
        false
    }

    /// Forgets all contacts: the OS took them away, or the surface is gone.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn lift(&mut self, id: u32) {
        if let Some(at) = self.down[..self.count].iter().position(|&down| down == id) {
            self.count -= 1;
            self.down.swap(at, self.count);
        }
    }
}

impl Candidate {
    fn is_near(&self, at: [f32; 2], settings: &NvGestureSettings) -> bool {
        let (dx, dy) = (at[0] - self.at[0], at[1] - self.at[1]);
        dx * dx + dy * dy <= settings.touch_slop_dp * settings.touch_slop_dp
    }
}
