//! [`ContentTransition`]: how a text animates when its content changes.

use nativeview_physics::EasingCurve;

use super::diff::SlotAlignment;
use crate::choreography::{StaggerFrom, StaggerSpec};
use crate::spring::SpringSpec;

/// Which way changed digits roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NumericDirection {
    /// Up when the number grows, down when it shrinks (from the values passed with
    /// `TransitionText::value`, else from the digits, see [`super::counts_up`]).
    #[default]
    Auto,
    /// New digits always come from below.
    Up,
    /// New digits always come from above.
    Down,
}

/// What a content change animates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ContentTransitionKind {
    /// No animation: the new content replaces the old at once.
    Identity,
    /// The old content fades out while the new content fades in, as a whole.
    Opacity,
    /// Each changed character fades from the old to the new glyph in place; unchanged characters
    /// stay.
    Interpolate,
    /// Each changed digit rolls vertically (the old glyph leaves, the new one arrives from the
    /// other side) with a stagger; unchanged characters stay and characters that appear or
    /// disappear fade.
    #[default]
    Numeric,
}

/// How a text animates when its content changes (SwiftUI `.contentTransition`).
///
/// Timing is a spring ([`SpringSpec::snappy`] by default) or a duration with an easing curve;
/// changed characters start one after the other, [`Self::stagger`] apart (from the right by
/// default, so the units move first). Under `prefers-reduced-motion` nothing moves: changed
/// characters cross-fade in place.
///
/// ```rust
/// use nativeview_motion::content::{ContentTransition, ContentTransitionKind, NumericDirection};
/// use nativeview_motion::SpringSpec;
///
/// let rolling = ContentTransition::numeric().spring(SpringSpec::bouncy()).stagger_ms(40);
/// assert_eq!(rolling.kind, ContentTransitionKind::Numeric);
/// let countdown = ContentTransition::numeric().direction(NumericDirection::Down);
/// assert_eq!(countdown.direction, NumericDirection::Down);
/// let fade = ContentTransition::opacity().duration_ms(200);
/// assert_eq!(fade.char_duration_ms(), 200);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentTransition {
    /// What animates.
    pub kind: ContentTransitionKind,
    /// Roll direction of [`ContentTransitionKind::Numeric`].
    pub direction: NumericDirection,
    /// Spring timing (`None`: [`Self::duration`] with [`Self::easing`]).
    pub spring: Option<SpringSpec>,
    /// Duration (ms) when no spring is set.
    pub duration: u32,
    /// Easing curve when no spring is set.
    pub easing: EasingCurve,
    /// Delay between successive changed characters.
    pub stagger: StaggerSpec,
}

/// Default delay between successive changed characters (ms).
pub const DEFAULT_CONTENT_STAGGER_MS: u32 = 35;
/// Default duration of a curve-timed content transition (ms).
pub const DEFAULT_CONTENT_DURATION_MS: u32 = 320;

impl Default for ContentTransition {
    fn default() -> Self {
        Self::numeric()
    }
}

impl ContentTransition {
    const fn with_kind(kind: ContentTransitionKind) -> Self {
        Self {
            kind,
            direction: NumericDirection::Auto,
            spring: Some(SpringSpec::snappy()),
            duration: DEFAULT_CONTENT_DURATION_MS,
            easing: EasingCurve::EaseOut,
            stagger: StaggerSpec::new(DEFAULT_CONTENT_STAGGER_MS).from(StaggerFrom::Last),
        }
    }

    /// Changed digits roll ([`ContentTransitionKind::Numeric`]).
    pub const fn numeric() -> Self {
        Self::with_kind(ContentTransitionKind::Numeric)
    }

    /// Changed characters fade in place ([`ContentTransitionKind::Interpolate`]).
    pub const fn interpolate() -> Self {
        Self::with_kind(ContentTransitionKind::Interpolate)
    }

    /// The whole content cross-fades ([`ContentTransitionKind::Opacity`]).
    pub const fn opacity() -> Self {
        Self::with_kind(ContentTransitionKind::Opacity)
    }

    /// No animation ([`ContentTransitionKind::Identity`]).
    pub const fn identity() -> Self {
        Self::with_kind(ContentTransitionKind::Identity)
    }

    /// Sets the roll direction.
    #[must_use]
    pub const fn direction(mut self, direction: NumericDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Animates with `spring`.
    #[must_use]
    pub const fn spring(mut self, spring: SpringSpec) -> Self {
        self.spring = Some(spring);
        self
    }

    /// Animates for `ms` with the easing curve instead of a spring.
    #[must_use]
    pub const fn duration_ms(mut self, ms: u32) -> Self {
        self.spring = None;
        self.duration = ms;
        self
    }

    /// Sets the easing curve (implies a duration-timed transition).
    #[must_use]
    pub const fn easing(mut self, easing: EasingCurve) -> Self {
        self.spring = None;
        self.easing = easing;
        self
    }

    /// Delay between successive changed characters (`0`: all at once).
    #[must_use]
    pub const fn stagger_ms(mut self, ms: u32) -> Self {
        self.stagger.delay_ms = nativeview_abi::DurationMs(ms);
        self
    }

    /// Sets the full stagger (step, leading delay, which character starts first).
    #[must_use]
    pub const fn stagger(mut self, stagger: StaggerSpec) -> Self {
        self.stagger = stagger;
        self
    }

    /// The duration of one character's animation (ms): the spring's settle time or the duration.
    pub fn char_duration_ms(&self) -> u32 {
        match self.spring {
            Some(s) => (s.settle_duration_s() * 1000.0).round() as u32,
            None => self.duration,
        }
    }

    /// How content changes are aligned into character slots.
    pub const fn alignment(&self) -> SlotAlignment {
        match self.kind {
            ContentTransitionKind::Identity | ContentTransitionKind::Opacity => SlotAlignment::Whole,
            ContentTransitionKind::Interpolate => SlotAlignment::Glyphs,
            ContentTransitionKind::Numeric => SlotAlignment::Numeric,
        }
    }
}
