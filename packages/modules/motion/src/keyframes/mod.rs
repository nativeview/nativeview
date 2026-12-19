//! Declarative CSS-style `@keyframes` animations (`nv.res.animations`): [`AnimationSpec`],
//! [`KeyframeStep`], timing enums, the built-in Tailwind presets (`spin`, `pulse`, `bounce`,
//! `ping`), the flat [`Animations`] resource with its zero-copy [`AnimationsView`], and the
//! allocation-free CSS timing model ([`AnimationTiming`]) every backend evaluates.

mod eval;
mod resource;
mod timing;

use std::sync::Arc;

use nativeview_abi::{ColorRgba, DurationMs, Key64};
use nativeview_physics::EasingCurve;

pub use eval::evaluate_animation;
pub(crate) use eval::{bits_of, channels_of};
pub use resource::{AnimationSpecView, Animations, AnimationsIter, AnimationsView};
pub use timing::AnimationTiming;

/// How many times one animation cycle repeats (`animation-iteration-count`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IterationCount {
    /// A finite, possibly fractional, number of cycles (`>= 0`).
    Finite(f32),
    /// Repeats forever (`infinite`).
    Infinite,
}

impl IterationCount {
    /// The count as `f32` (`f32::INFINITY` for [`Self::Infinite`]; negative or NaN become `0`).
    #[inline]
    pub fn as_f32(self) -> f32 {
        match self {
            Self::Infinite => f32::INFINITY,
            Self::Finite(n) if n.is_finite() && n > 0.0 => n,
            Self::Finite(n) if n == f32::INFINITY => f32::INFINITY,
            Self::Finite(_) => 0.0,
        }
    }

    #[inline]
    pub(crate) fn from_f32(n: f32) -> Self {
        if n.is_infinite() { Self::Infinite } else { Self::Finite(n) }
    }
}

/// Which way successive cycles play (`animation-direction`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AnimationDirection {
    /// Every cycle plays `0% -> 100%`.
    #[default]
    Normal = 0,
    /// Every cycle plays `100% -> 0%`.
    Reverse = 1,
    /// Even cycles play forward, odd cycles backward.
    Alternate = 2,
    /// Even cycles play backward, odd cycles forward.
    AlternateReverse = 3,
}

/// Whether the animation applies outside its active interval (`animation-fill-mode`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AnimationFillMode {
    /// No effect during the delay or after the last cycle.
    #[default]
    None = 0,
    /// Holds the final pose after the last cycle.
    Forwards = 1,
    /// Shows the first pose during the delay.
    Backwards = 2,
    /// Both [`Self::Forwards`] and [`Self::Backwards`].
    Both = 3,
}

impl AnimationFillMode {
    /// Holds the end pose after the last cycle.
    #[inline]
    pub const fn fills_forwards(self) -> bool {
        matches!(self, Self::Forwards | Self::Both)
    }

    /// Shows the start pose during the delay.
    #[inline]
    pub const fn fills_backwards(self) -> bool {
        matches!(self, Self::Backwards | Self::Both)
    }
}

/// Whether the animation clock advances (`animation-play-state`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AnimationPlayState {
    /// The clock advances every frame.
    #[default]
    Running = 0,
    /// The clock is frozen; the current pose stays applied and no frames are requested.
    Paused = 1,
}

/// What an animation does while the user prefers reduced motion.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReducedMotionBehavior {
    /// Jumps to the end: a finite animation that fills forwards shows its final pose, every
    /// other animation is removed.
    #[default]
    InstantEnd = 0,
    /// Freezes the animation clock at its current time.
    Pause = 1,
    /// Keeps playing only the `opacity` channel.
    FadeOnly = 2,
    /// Plays unchanged.
    Keep = 3,
}

/// Unit of the `translate_x` / `translate_y` keyframe channels.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TranslateUnit {
    /// Logical pixels.
    #[default]
    Px = 0,
    /// Percent of the node's own laid-out width (`translate_x`) or height (`translate_y`), like
    /// CSS `translate(-25%)`.
    Percent = 1,
}

/// One animatable node property: a keyframe channel (the discriminant is its word order in
/// `nv.res.keyframes`) and the property a bound motion value drives.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MotionChannel {
    /// Layer opacity (`0.0..=1.0`).
    Opacity = 0,
    /// Background color.
    Background = 1,
    /// Border color.
    BorderColor = 2,
    /// Foreground text color.
    TextColor = 3,
    /// Corner radius in logical px.
    BorderRadius = 4,
    /// Horizontal translation ([`TranslateUnit`]).
    TranslateX = 5,
    /// Vertical translation ([`TranslateUnit`]).
    TranslateY = 6,
    /// Horizontal scale factor.
    ScaleX = 7,
    /// Vertical scale factor.
    ScaleY = 8,
    /// Clockwise Z-axis rotation in degrees.
    RotateDeg = 9,
    /// 3D X-axis rotation in degrees (`rotateX`).
    RotateX = 10,
    /// 3D Y-axis rotation in degrees (`rotateY`).
    RotateY = 11,
    /// 3D Z-axis translation in logical px (`translateZ`).
    TranslateZ = 12,
    /// 3D perspective distance in logical px (`<= 0` disables perspective).
    Perspective = 13,
}

impl MotionChannel {
    /// Every channel in word order.
    pub const ALL: [Self; 14] = [
        Self::Opacity,
        Self::Background,
        Self::BorderColor,
        Self::TextColor,
        Self::BorderRadius,
        Self::TranslateX,
        Self::TranslateY,
        Self::ScaleX,
        Self::ScaleY,
        Self::RotateDeg,
        Self::RotateX,
        Self::RotateY,
        Self::TranslateZ,
        Self::Perspective,
    ];

    /// Presence mask of every channel.
    pub const ALL_BITS: u16 = (1 << Self::ALL.len()) - 1;

    /// Bit of this channel in a keyframe presence mask.
    #[inline]
    pub const fn bit(self) -> u16 {
        1 << self as u8
    }

    /// Whether the channel holds a [`ColorRgba`] (encoded as `to_u32`).
    #[inline]
    pub const fn is_color(self) -> bool {
        matches!(self, Self::Background | Self::BorderColor | Self::TextColor)
    }

    /// Whether the channel is one axis of the node transform.
    #[inline]
    pub const fn is_transform(self) -> bool {
        (self as u8) >= Self::TranslateX as u8
    }
}

/// Presence mask of every transform-axis channel.
pub const TRANSFORM_CHANNEL_BITS: u16 = MotionChannel::TranslateX.bit()
    | MotionChannel::TranslateY.bit()
    | MotionChannel::ScaleX.bit()
    | MotionChannel::ScaleY.bit()
    | MotionChannel::RotateDeg.bit()
    | MotionChannel::RotateX.bit()
    | MotionChannel::RotateY.bit()
    | MotionChannel::TranslateZ.bit()
    | MotionChannel::Perspective.bit();

/// One `@keyframes` step: an `offset` in `0.0..=1.0`, the optional easing of the segment that
/// starts here, and any subset of channel values. Channels a step leaves unset interpolate
/// between the neighbouring steps that set them (or the node's authored value when no step
/// sets them at `0%` / `100%`).
///
/// # Examples
///
/// ```rust
/// use nativeview_motion::{EasingCurve, KeyframeStep};
///
/// let step = KeyframeStep::at(0.5).opacity(0.4).rotate_deg(90.0).easing(EasingCurve::EaseIn);
/// assert_eq!(step.offset, 0.5);
/// assert_eq!(step.opacity, Some(0.4));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KeyframeStep {
    /// Position in the cycle, `0.0..=1.0`.
    pub offset: f32,
    /// Easing of the segment from this step to the next one setting the same channel (`None` =
    /// the animation's default easing).
    pub easing: Option<EasingCurve>,
    /// Opacity.
    pub opacity: Option<f32>,
    /// Background color.
    pub background: Option<ColorRgba>,
    /// Border color.
    pub border_color: Option<ColorRgba>,
    /// Text color.
    pub text_color: Option<ColorRgba>,
    /// Corner radius in logical px.
    pub border_radius: Option<f32>,
    /// Horizontal translation ([`AnimationSpec::translate_unit`]).
    pub translate_x: Option<f32>,
    /// Vertical translation ([`AnimationSpec::translate_unit`]).
    pub translate_y: Option<f32>,
    /// Horizontal scale.
    pub scale_x: Option<f32>,
    /// Vertical scale.
    pub scale_y: Option<f32>,
    /// Clockwise Z-axis rotation in degrees.
    pub rotate_deg: Option<f32>,
    /// 3D X-axis rotation in degrees (`rotateX`).
    pub rotate_x: Option<f32>,
    /// 3D Y-axis rotation in degrees (`rotateY`).
    pub rotate_y: Option<f32>,
    /// 3D Z-axis translation in logical px (`translateZ`).
    pub translate_z: Option<f32>,
    /// 3D perspective distance in logical px.
    pub perspective: Option<f32>,
}

macro_rules! step_setters {
    ($($(#[$doc:meta])* $name:ident: $ty:ty),* $(,)?) => {$(
        $(#[$doc])*
        #[inline]
        #[must_use]
        pub const fn $name(mut self, v: $ty) -> Self {
            self.$name = Some(v);
            self
        }
    )*};
}

impl KeyframeStep {
    /// Empty step at `offset` (clamped to `0.0..=1.0`; NaN becomes `0.0`).
    #[inline]
    pub fn at(offset: f32) -> Self {
        Self { offset: if offset.is_nan() { 0.0 } else { offset.clamp(0.0, 1.0) }, ..Self::default() }
    }

    step_setters!(
        /// Sets the opacity.
        opacity: f32,
        /// Sets the background color.
        background: ColorRgba,
        /// Sets the border color.
        border_color: ColorRgba,
        /// Sets the text color.
        text_color: ColorRgba,
        /// Sets the corner radius.
        border_radius: f32,
        /// Sets the horizontal translation.
        translate_x: f32,
        /// Sets the vertical translation.
        translate_y: f32,
        /// Sets the horizontal scale.
        scale_x: f32,
        /// Sets the vertical scale.
        scale_y: f32,
        /// Sets the Z-axis rotation in degrees.
        rotate_deg: f32,
        /// Sets the 3D X-axis rotation in degrees.
        rotate_x: f32,
        /// Sets the 3D Y-axis rotation in degrees.
        rotate_y: f32,
        /// Sets the 3D Z-axis translation in logical px.
        translate_z: f32,
        /// Sets the 3D perspective distance in logical px.
        perspective: f32,
        /// Sets the easing of the segment starting at this step.
        easing: EasingCurve,
    );

    /// Sets a uniform scale on both axes.
    #[inline]
    #[must_use]
    pub const fn scale(self, s: f32) -> Self {
        self.scale_x(s).scale_y(s)
    }

    /// Sets both translation axes.
    #[inline]
    #[must_use]
    pub const fn translate(self, x: f32, y: f32) -> Self {
        self.translate_x(x).translate_y(y)
    }

    /// Presence mask of the channels this step sets ([`MotionChannel::bit`]).
    pub fn channel_mask(&self) -> u16 {
        MotionChannel::ALL
            .into_iter()
            .filter(|&ch| self.word(ch).is_some())
            .fold(0, |m, ch| m | ch.bit())
    }

    /// Encoded value word of `ch` (`f32` bits, or `ColorRgba::to_u32` for colors).
    pub(crate) fn word(&self, ch: MotionChannel) -> Option<u32> {
        let f = |v: Option<f32>| v.map(f32::to_bits);
        let c = |v: Option<ColorRgba>| v.map(ColorRgba::to_u32);
        match ch {
            MotionChannel::Opacity => f(self.opacity),
            MotionChannel::Background => c(self.background),
            MotionChannel::BorderColor => c(self.border_color),
            MotionChannel::TextColor => c(self.text_color),
            MotionChannel::BorderRadius => f(self.border_radius),
            MotionChannel::TranslateX => f(self.translate_x),
            MotionChannel::TranslateY => f(self.translate_y),
            MotionChannel::ScaleX => f(self.scale_x),
            MotionChannel::ScaleY => f(self.scale_y),
            MotionChannel::RotateDeg => f(self.rotate_deg),
            MotionChannel::RotateX => f(self.rotate_x),
            MotionChannel::RotateY => f(self.rotate_y),
            MotionChannel::TranslateZ => f(self.translate_z),
            MotionChannel::Perspective => f(self.perspective),
        }
    }

    /// Sets `ch` from its encoded value word.
    pub(crate) fn set_word(&mut self, ch: MotionChannel, w: u32) {
        let f = f32::from_bits(w);
        match ch {
            MotionChannel::Opacity => self.opacity = Some(f),
            MotionChannel::Background => self.background = Some(ColorRgba::from_u32(w)),
            MotionChannel::BorderColor => self.border_color = Some(ColorRgba::from_u32(w)),
            MotionChannel::TextColor => self.text_color = Some(ColorRgba::from_u32(w)),
            MotionChannel::BorderRadius => self.border_radius = Some(f),
            MotionChannel::TranslateX => self.translate_x = Some(f),
            MotionChannel::TranslateY => self.translate_y = Some(f),
            MotionChannel::ScaleX => self.scale_x = Some(f),
            MotionChannel::ScaleY => self.scale_y = Some(f),
            MotionChannel::RotateDeg => self.rotate_deg = Some(f),
            MotionChannel::RotateX => self.rotate_x = Some(f),
            MotionChannel::RotateY => self.rotate_y = Some(f),
            MotionChannel::TranslateZ => self.translate_z = Some(f),
            MotionChannel::Perspective => self.perspective = Some(f),
        }
    }
}

/// A declarative keyframe animation (one CSS `animation` list entry with its `@keyframes`).
///
/// `id` identifies the animation across updates: replacing an animation with one of a different
/// `id` restarts it, while changing any other field of a same-`id` animation (duration, play
/// state, ...) keeps its clock.
///
/// # Examples
///
/// ```rust
/// use nativeview_motion::{AnimationDirection, AnimationSpec, IterationCount, KeyframeStep};
///
/// let wiggle = AnimationSpec::new(
///     "wiggle",
///     600,
///     [KeyframeStep::at(0.25).rotate_deg(-6.0), KeyframeStep::at(0.75).rotate_deg(6.0)],
/// )
/// .iterations(IterationCount::Infinite)
/// .direction(AnimationDirection::Alternate);
/// assert_eq!(wiggle.keyframes.len(), 2);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationSpec {
    /// Stable identity (restart key).
    pub id: Key64,
    /// Length of one cycle.
    pub duration_ms: DurationMs,
    /// Wait before the first cycle starts.
    pub delay_ms: DurationMs,
    /// Easing of every keyframe segment that does not set its own.
    pub default_easing: EasingCurve,
    /// Number of cycles.
    pub iteration_count: IterationCount,
    /// Cycle direction.
    pub direction: AnimationDirection,
    /// Fill behaviour outside the active interval.
    pub fill_mode: AnimationFillMode,
    /// Whether the clock runs.
    pub play_state: AnimationPlayState,
    /// Behaviour under `prefers-reduced-motion`.
    pub reduced_motion: ReducedMotionBehavior,
    /// Unit of the translation channels.
    pub translate_unit: TranslateUnit,
    /// Steps sorted by non-decreasing `offset` (later steps win ties).
    pub keyframes: Arc<[KeyframeStep]>,
}

impl AnimationSpec {
    /// Animation `name` (its `id` is `Key64::of(name)`) running one `duration_ms` cycle through
    /// `keyframes` (stably sorted by offset) with an `ease` default easing, like CSS.
    pub fn new(name: &str, duration_ms: u32, keyframes: impl Into<Arc<[KeyframeStep]>>) -> Self {
        Self::with_id(Key64::of(name), duration_ms, keyframes)
    }

    /// Same as [`Self::new`] with an explicit `id`.
    pub fn with_id(id: Key64, duration_ms: u32, keyframes: impl Into<Arc<[KeyframeStep]>>) -> Self {
        let mut keyframes: Arc<[KeyframeStep]> = keyframes.into();
        if keyframes.windows(2).any(|w| w[1].offset < w[0].offset) {
            let mut sorted = keyframes.to_vec();
            sorted.sort_by(|a, b| a.offset.total_cmp(&b.offset));
            keyframes = sorted.into();
        }
        Self {
            id,
            duration_ms: DurationMs(duration_ms),
            delay_ms: DurationMs(0),
            default_easing: EasingCurve::Ease,
            iteration_count: IterationCount::Finite(1.0),
            direction: AnimationDirection::Normal,
            fill_mode: AnimationFillMode::None,
            play_state: AnimationPlayState::Running,
            reduced_motion: ReducedMotionBehavior::InstantEnd,
            translate_unit: TranslateUnit::Px,
            keyframes,
        }
    }

    /// Sets the start delay.
    #[inline]
    #[must_use]
    pub fn delay_ms(mut self, ms: u32) -> Self {
        self.delay_ms = DurationMs(ms);
        self
    }

    /// Sets the default segment easing.
    #[inline]
    #[must_use]
    pub fn easing(mut self, easing: EasingCurve) -> Self {
        self.default_easing = easing;
        self
    }

    /// Sets the cycle count.
    #[inline]
    #[must_use]
    pub fn iterations(mut self, count: IterationCount) -> Self {
        self.iteration_count = count;
        self
    }

    /// Repeats forever (`iterations(IterationCount::Infinite)`).
    #[inline]
    #[must_use]
    pub fn infinite(self) -> Self {
        self.iterations(IterationCount::Infinite)
    }

    /// Sets the cycle direction.
    #[inline]
    #[must_use]
    pub fn direction(mut self, direction: AnimationDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets the fill mode.
    #[inline]
    #[must_use]
    pub fn fill_mode(mut self, fill: AnimationFillMode) -> Self {
        self.fill_mode = fill;
        self
    }

    /// Sets the play state.
    #[inline]
    #[must_use]
    pub fn play_state(mut self, state: AnimationPlayState) -> Self {
        self.play_state = state;
        self
    }

    /// Sets the reduced-motion behaviour.
    #[inline]
    #[must_use]
    pub fn reduced_motion(mut self, behavior: ReducedMotionBehavior) -> Self {
        self.reduced_motion = behavior;
        self
    }

    /// Sets the translation unit.
    #[inline]
    #[must_use]
    pub fn translate_unit(mut self, unit: TranslateUnit) -> Self {
        self.translate_unit = unit;
        self
    }

    /// Union of every step's channel presence mask.
    pub fn channel_mask(&self) -> u16 {
        self.keyframes.iter().fold(0, |m, s| m | s.channel_mask())
    }

    /// `animate-spin`: one clockwise turn per second, linear, forever.
    pub fn spin() -> Self {
        Self::new("nv.animate.spin", 1000, [KeyframeStep::at(1.0).rotate_deg(360.0)])
            .easing(EasingCurve::Linear)
            .infinite()
    }

    /// `animate-pulse`: opacity dips to `0.5` mid-cycle every 2 s with
    /// `cubic-bezier(0.4, 0, 0.6, 1)`, forever.
    pub fn pulse() -> Self {
        Self::new("nv.animate.pulse", 2000, [KeyframeStep::at(0.5).opacity(0.5)])
            .easing(EasingCurve::CubicBezier(0.4, 0.0, 0.6, 1.0))
            .infinite()
    }

    /// `animate-bounce`: rises by 25 % of the node height and falls back every second, forever.
    pub fn bounce() -> Self {
        let up = EasingCurve::CubicBezier(0.8, 0.0, 1.0, 1.0);
        let down = EasingCurve::CubicBezier(0.0, 0.0, 0.2, 1.0);
        Self::new(
            "nv.animate.bounce",
            1000,
            [
                KeyframeStep::at(0.0).translate_y(-25.0).easing(up),
                KeyframeStep::at(0.5).translate_y(0.0).easing(down),
                KeyframeStep::at(1.0).translate_y(-25.0).easing(up),
            ],
        )
        .translate_unit(TranslateUnit::Percent)
        .infinite()
    }

    /// `animate-ping`: scales to `2x` while fading out over the first 75 % of every second,
    /// forever.
    pub fn ping() -> Self {
        Self::new(
            "nv.animate.ping",
            1000,
            [KeyframeStep::at(0.75).scale(2.0).opacity(0.0), KeyframeStep::at(1.0).scale(2.0).opacity(0.0)],
        )
        .easing(EasingCurve::CubicBezier(0.0, 0.0, 0.2, 1.0))
        .infinite()
    }

    /// The [`AnimationTiming`] of this spec.
    #[inline]
    pub fn timing(&self) -> AnimationTiming {
        AnimationTiming {
            duration_s: f64::from(self.duration_ms.0) / 1000.0,
            delay_s: f64::from(self.delay_ms.0) / 1000.0,
            iterations: f64::from(self.iteration_count.as_f32()),
            direction: self.direction,
            fill_mode: self.fill_mode,
        }
    }
}

#[cfg(test)]
mod tests;
