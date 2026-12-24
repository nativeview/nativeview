//! The hold → drag → release state machine ([`TouchScrubber`]) behind every press-drag-release
//! surface: context-menu rows and accessories today, pickers and palettes tomorrow.
//!
//! One contact presents a surface (a long press, a held secondary button) and keeps holding;
//! dragging highlights the target under it and releasing activates that target. The machine owns
//! every decision (contact lock, deliberate-movement threshold, highlight and haptic edges,
//! activation, reset); callers feed samples with a freshly hit-tested target and apply the
//! returned [`ScrubStep`].
//!
//! Native-widget hosts reach it through `EventFlags::SCRUB` pointer samples
//! (`LaidOutScene::resolve_scrub_pointer`); Rust surfaces with targets outside
//! the scene (DOM elements, painted menu rows) hold their own `TouchScrubber<T>`.

use super::PointerKey;

/// Travel (logical px) from where a contact opened a surface before it may highlight or activate
/// anything: whatever appears under a still finger stays untouched. Decided here alone; hosts
/// never need it.
pub const SCRUB_SLOP_PX: f32 = 10.0;

/// Haptic feedback a [`ScrubStep`] asks the platform to perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrubHaptic {
    /// The contact entered a target: selection tick.
    Selection,
    /// The release activated a target: light impact.
    Impact,
}

impl ScrubHaptic {
    /// Pulse length (ms) where a bare vibration motor is all the platform offers (browsers).
    #[must_use]
    pub const fn vibration_ms(self) -> u16 {
        match self {
            Self::Selection => 5,
            Self::Impact => 8,
        }
    }
}

/// What one sample changed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the step carries the highlight, haptic and activation to apply"]
pub struct ScrubStep<T> {
    /// Remove this target's highlight.
    pub left: Option<T>,
    /// Highlight this target.
    pub entered: Option<T>,
    /// Activate this target (the contact was released on it).
    pub activated: Option<T>,
    /// Haptic feedback to perform.
    pub haptic: Option<ScrubHaptic>,
}

impl<T> ScrubStep<T> {
    /// Nothing changed.
    pub const NONE: Self = Self { left: None, entered: None, activated: None, haptic: None };
}

/// The contact that presented the surface and still holds it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Contact {
    key: PointerKey,
    /// Where it was when the surface was presented, in the caller's sample space.
    origin: [f32; 2],
    /// It moved deliberately ([`SCRUB_SLOP_PX`]) since then.
    engaged: bool,
}

/// Hold → drag → release state machine over targets of type `T` (see the module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct TouchScrubber<T> {
    contact: Option<Contact>,
    target: Option<T>,
}

impl<T> Default for TouchScrubber<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> TouchScrubber<T> {
    /// An idle scrubber.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { contact: None, target: None }
    }

    /// The contact being tracked (`None` when idle).
    #[inline]
    pub fn contact(&self) -> Option<PointerKey> {
        self.contact.map(|c| c.key)
    }

    /// Whether `key` is the contact being tracked.
    #[inline]
    pub fn owns(&self, key: PointerKey) -> bool {
        self.contact() == Some(key)
    }

    /// The highlighted target.
    #[inline]
    pub const fn target(&self) -> Option<&T> {
        self.target.as_ref()
    }

    /// Whether the contact moved past [`SCRUB_SLOP_PX`] since the surface was presented.
    #[inline]
    pub fn is_engaged(&self) -> bool {
        self.contact.is_some_and(|c| c.engaged)
    }

    /// Tracks `key`, resting at `at` when the surface was presented. Another contact going down
    /// while one is tracked (a second finger) ends the scrub instead.
    pub fn begin(&mut self, key: PointerKey, at: [f32; 2]) -> ScrubStep<T> {
        let second = self.contact.is_some_and(|c| c.key != key);
        let step = self.reset();
        if !second {
            self.contact = Some(Contact { key, origin: at, engaged: false });
        }
        step
    }

    /// Cancels `key` without activation (other contacts are ignored).
    pub fn cancel(&mut self, key: PointerKey) -> ScrubStep<T> {
        if self.owns(key) { self.reset() } else { ScrubStep::NONE }
    }

    /// Ends the scrub without activation: the surface was dismissed, the app was interrupted.
    pub fn reset(&mut self) -> ScrubStep<T> {
        self.contact = None;
        ScrubStep { left: self.target.take(), ..ScrubStep::NONE }
    }

    /// Drops the highlighted target when `gone` says so (removed or disabled mid-drag). The
    /// contact stays tracked and may move on to another target.
    pub fn drop_target_if(&mut self, gone: impl FnOnce(&T) -> bool) -> ScrubStep<T> {
        if self.target.as_ref().is_some_and(gone) {
            ScrubStep { left: self.target.take(), ..ScrubStep::NONE }
        } else {
            ScrubStep::NONE
        }
    }
}

impl<T: Clone + PartialEq> TouchScrubber<T> {
    /// `key` is at `at` over `hit` (hit-tested against live geometry). Feed it again with the
    /// same position when targets moved or appeared under a still contact.
    pub fn motion(&mut self, key: PointerKey, at: [f32; 2], hit: Option<T>) -> ScrubStep<T> {
        if !self.engage(key, at) || hit == self.target {
            return ScrubStep::NONE;
        }
        let haptic = hit.is_some().then_some(ScrubHaptic::Selection);
        let left = core::mem::replace(&mut self.target, hit.clone());
        ScrubStep { left, entered: hit, activated: None, haptic }
    }

    /// `key` was released at `at` over `hit`: activates `hit` once the contact moved
    /// deliberately, and ends the scrub either way.
    pub fn release(&mut self, key: PointerKey, at: [f32; 2], hit: Option<T>) -> ScrubStep<T> {
        if !self.owns(key) {
            return ScrubStep::NONE;
        }
        let activated = if self.engage(key, at) { hit } else { None };
        let haptic = activated.is_some().then_some(ScrubHaptic::Impact);
        ScrubStep { activated, haptic, ..self.reset() }
    }

    /// Whether `key` is tracked and has moved deliberately, counting `at`.
    fn engage(&mut self, key: PointerKey, at: [f32; 2]) -> bool {
        let Some(c) = self.contact.as_mut().filter(|c| c.key == key) else {
            return false;
        };
        let (dx, dy) = (at[0] - c.origin[0], at[1] - c.origin[1]);
        c.engaged |= dx * dx + dy * dy >= SCRUB_SLOP_PX * SCRUB_SLOP_PX;
        c.engaged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::PointerType;

    const FINGER: PointerKey = PointerKey::new(PointerType::Touch, 7);
    const OTHER: PointerKey = PointerKey::new(PointerType::Touch, 8);
    const ORIGIN: [f32; 2] = [100.0, 100.0];
    const FAR: [f32; 2] = [100.0, 160.0];

    fn begun() -> TouchScrubber<u32> {
        let mut s = TouchScrubber::new();
        assert_eq!(s.begin(FINGER, ORIGIN), ScrubStep::NONE);
        s
    }

    fn entered(left: Option<u32>, t: u32) -> ScrubStep<u32> {
        ScrubStep { left, entered: Some(t), activated: None, haptic: Some(ScrubHaptic::Selection) }
    }

    fn left(t: u32) -> ScrubStep<u32> {
        ScrubStep { left: Some(t), ..ScrubStep::NONE }
    }

    #[test]
    fn enters_switches_leaves_and_activates_once() {
        let mut s = begun();
        assert_eq!(s.motion(FINGER, FAR, Some(1)), entered(None, 1));
        // Staying on the target repeats neither highlight nor haptic.
        assert_eq!(s.motion(FINGER, [101.0, 161.0], Some(1)), ScrubStep::NONE);
        assert_eq!(s.motion(FINGER, [140.0, 160.0], Some(2)), entered(Some(1), 2));
        assert_eq!(s.motion(FINGER, [200.0, 160.0], None), left(2));
        assert_eq!(s.motion(FINGER, [140.0, 160.0], Some(2)), entered(None, 2));
        assert_eq!(
            s.release(FINGER, [140.0, 160.0], Some(2)),
            ScrubStep { left: Some(2), entered: None, activated: Some(2), haptic: Some(ScrubHaptic::Impact) }
        );
        assert_eq!(s, TouchScrubber::new());
        assert_eq!(s.release(FINGER, FAR, Some(2)), ScrubStep::NONE, "a contact activates once");
    }

    #[test]
    fn a_still_contact_neither_highlights_nor_activates() {
        let mut s = begun();
        let jitter = SCRUB_SLOP_PX - 0.5;
        assert_eq!(s.motion(FINGER, [100.0 + jitter, 100.0], Some(1)), ScrubStep::NONE);
        assert!(!s.is_engaged());
        assert_eq!(s.release(FINGER, [100.0, 100.0 + jitter], Some(1)), ScrubStep::NONE);
    }

    #[test]
    fn the_threshold_is_inclusive_and_stays_crossed_back_at_the_origin() {
        let mut s = begun();
        assert_eq!(s.motion(FINGER, [100.0 + SCRUB_SLOP_PX, 100.0], None), ScrubStep::NONE);
        assert!(s.is_engaged());
        assert_eq!(s.motion(FINGER, ORIGIN, Some(3)), entered(None, 3));
        assert_eq!(s.release(FINGER, ORIGIN, Some(3)).activated, Some(3));
    }

    #[test]
    fn a_fast_flick_activates_without_an_intermediate_move() {
        let mut s = begun();
        let step = s.release(FINGER, FAR, Some(4));
        assert_eq!((step.activated, step.haptic), (Some(4), Some(ScrubHaptic::Impact)));
    }

    #[test]
    fn releasing_on_nothing_or_on_a_target_that_moved_away_activates_nothing() {
        let mut s = begun();
        let _ = s.motion(FINGER, FAR, Some(1));
        assert_eq!(s.release(FINGER, FAR, None), left(1));
    }

    #[test]
    fn the_release_activates_what_is_live_under_it() {
        let mut s = begun();
        let _ = s.motion(FINGER, FAR, Some(1));
        let step = s.release(FINGER, FAR, Some(2));
        assert_eq!((step.left, step.activated), (Some(1), Some(2)));
    }

    #[test]
    fn a_target_arriving_under_an_engaged_still_contact_is_entered() {
        let mut s = begun();
        assert_eq!(s.motion(FINGER, FAR, None), ScrubStep::NONE);
        assert_eq!(s.motion(FINGER, FAR, Some(5)), entered(None, 5));
    }

    #[test]
    fn a_second_contact_ends_the_scrub_for_good() {
        let mut s = begun();
        let _ = s.motion(FINGER, FAR, Some(1));
        assert_eq!(s.begin(OTHER, FAR), left(1));
        assert_eq!(s.contact(), None);
        assert_eq!(s.motion(FINGER, FAR, Some(1)), ScrubStep::NONE);
        assert_eq!(s.release(FINGER, FAR, Some(1)), ScrubStep::NONE);
        assert_eq!(s.release(OTHER, FAR, Some(1)), ScrubStep::NONE);
    }

    #[test]
    fn foreign_contacts_never_steer_or_end_the_scrub() {
        let mut s = begun();
        let _ = s.motion(FINGER, FAR, Some(1));
        assert_eq!(s.motion(OTHER, FAR, Some(2)), ScrubStep::NONE);
        assert_eq!(s.release(OTHER, FAR, Some(2)), ScrubStep::NONE);
        assert_eq!(s.cancel(OTHER), ScrubStep::NONE);
        assert_eq!(s.target(), Some(&1));
    }

    #[test]
    fn cancel_and_reset_clear_the_highlight_without_activation() {
        for end in [|s: &mut TouchScrubber<u32>| s.cancel(FINGER), |s: &mut TouchScrubber<u32>| s.reset()] {
            let mut s = begun();
            let _ = s.motion(FINGER, FAR, Some(1));
            assert_eq!(end(&mut s), left(1));
            assert_eq!(s.release(FINGER, FAR, Some(1)), ScrubStep::NONE);
        }
    }

    #[test]
    fn a_removed_target_loses_its_highlight_and_the_drag_goes_on() {
        let mut s = begun();
        let _ = s.motion(FINGER, FAR, Some(1));
        assert_eq!(s.drop_target_if(|&t| t == 9), ScrubStep::NONE);
        assert_eq!(s.drop_target_if(|&t| t == 1), left(1));
        assert_eq!(s.motion(FINGER, FAR, Some(2)), entered(None, 2));
    }

    #[test]
    fn beginning_the_same_contact_again_restarts_the_threshold() {
        let mut s = begun();
        let _ = s.motion(FINGER, FAR, Some(1));
        assert_eq!(s.begin(FINGER, FAR), left(1));
        assert_eq!(s.release(FINGER, FAR, Some(1)), ScrubStep::NONE);
    }
}
