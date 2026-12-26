//! Typed entering / exiting presets ([`EnterExitPreset`]): [`FadeIn`] / [`FadeOut`],
//! [`SlideInUp`] ... [`SlideOutRight`], [`ZoomIn`] / [`ZoomOut`], [`ScaleIn`] / [`ScaleOut`], and
//! custom [`MotionPose`] or keyframe ([`AnimationSpec`]) motion.

use nativeview_physics::EasingCurve;
use nativeview_tables::transform::Transform2D;

use crate::keyframes::{AnimationFillMode, AnimationSpec, IterationCount, ReducedMotionBehavior};
use crate::pose::MotionPose;
use crate::spring::SpringSpec;
use crate::table::{TransitionProperty, TransitionSpec};

/// Default enter duration of the built-in presets.
pub const DEFAULT_ENTER_MS: u32 = 220;
/// Default exit duration of the built-in presets.
pub const DEFAULT_EXIT_MS: u32 = 180;
/// Default distance of the slide presets, in logical pixels.
pub const DEFAULT_SLIDE_PX: f32 = 24.0;
/// Default start/end scale of [`ScaleIn`] / [`ScaleOut`].
pub const DEFAULT_SCALE: f32 = 0.95;

/// What an [`EnterExitPreset`] animates.
#[derive(Debug, Clone, PartialEq)]
pub enum PresetMotion {
    /// Enter from / exit to this pose, animated by the preset's [`TransitionSpec`].
    Pose(MotionPose),
    /// Play this keyframe animation (on the node's `animations` field) on enter / exit.
    Keyframes(AnimationSpec),
}

/// An entering or exiting animation for `.entering(...)` / `.exiting(...)`.
///
/// Pose presets animate every channel the pose sets between the pose and the node's authored
/// values with one [`TransitionSpec`]; a transform pose replaces the whole transform channel
/// (translation, scale, rotation, origin). Keyframe presets play an [`AnimationSpec`] once.
///
/// ```rust
/// use nativeview_motion::{EasingCurve, FadeIn, SlideOutDown, SpringSpec};
///
/// let enter = FadeIn::new().spring(SpringSpec::snappy()).delay_ms(40);
/// let exit = SlideOutDown::by(16.0).opacity(0.0).duration_ms(160).easing(EasingCurve::EaseIn);
/// assert_eq!(exit.spec.duration_ms.0, 160);
/// assert_eq!(enter.spec.delay_ms.0, 40);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct EnterExitPreset {
    /// The animated pose or keyframes.
    pub motion: PresetMotion,
    /// Timing of the pose transition (for keyframes: duration, delay, default easing, and
    /// reduced-motion behaviour of the animation).
    pub spec: TransitionSpec,
}

impl EnterExitPreset {
    /// Pose preset animated by a `duration_ms` ease-out transition.
    pub fn pose(pose: MotionPose, duration_ms: u32) -> Self {
        Self { motion: PresetMotion::Pose(pose), spec: TransitionSpec::all(duration_ms) }
    }

    /// Keyframe preset playing `animation` once; its duration, delay, default easing, and
    /// reduced-motion behaviour become the preset's timing.
    pub fn keyframes(animation: AnimationSpec) -> Self {
        let spec = TransitionSpec::all(animation.duration_ms.0)
            .delay_ms(animation.delay_ms.0)
            .easing(animation.default_easing)
            .reduced_motion_instant(animation.reduced_motion == ReducedMotionBehavior::InstantEnd);
        Self { motion: PresetMotion::Keyframes(animation), spec }
    }

    /// Sets the duration.
    #[must_use]
    pub fn duration_ms(mut self, ms: u32) -> Self {
        self.spec.duration_ms.0 = ms;
        self
    }

    /// Sets the start delay.
    #[must_use]
    pub fn delay_ms(mut self, ms: u32) -> Self {
        self.spec.delay_ms.0 = ms;
        self
    }

    /// Sets the easing curve.
    #[must_use]
    pub fn easing(mut self, easing: EasingCurve) -> Self {
        self.spec.easing = easing;
        self
    }

    /// Animates with `spring` (the duration becomes the spring's settle time). Interrupted
    /// springs keep their velocity on native backends and in Web presence animations.
    #[must_use]
    pub fn spring(mut self, spring: SpringSpec) -> Self {
        let delay = self.spec.delay_ms.0;
        let instant = self.spec.reduced_motion_instant;
        self.spec = TransitionSpec::spring(TransitionProperty::All, spring)
            .delay_ms(delay)
            .reduced_motion_instant(instant);
        self
    }

    /// Whether `prefers-reduced-motion` skips the animation (`true` by default).
    #[must_use]
    pub fn reduced_motion_instant(mut self, instant: bool) -> Self {
        self.spec.reduced_motion_instant = instant;
        self
    }

    /// Adds an opacity channel to a pose preset (e.g. `SlideInUp::new().opacity(0.0)` also fades).
    /// No effect on keyframe presets.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        if let PresetMotion::Pose(pose) = &mut self.motion {
            *pose = pose.opacity(opacity);
        }
        self
    }

    /// Adds a Gaussian blur channel (`radius_px >= 0.0` in logical pixels) to a pose preset
    /// (e.g. `FadeIn::new().blur(4.0)` also de-blurs on entry). No effect on keyframe presets.
    #[must_use]
    pub fn blur(mut self, radius_px: f32) -> Self {
        if let PresetMotion::Pose(pose) = &mut self.motion {
            *pose = pose.blur(radius_px);
        }
        self
    }

    /// The pose of a pose preset.
    #[inline]
    pub fn as_pose(&self) -> Option<MotionPose> {
        match &self.motion {
            PresetMotion::Pose(p) => Some(*p),
            PresetMotion::Keyframes(_) => None,
        }
    }

    /// The keyframe animation of a keyframe preset with the preset's timing applied: one finite
    /// run (an infinite count plays once) filling both ways.
    pub fn animation(&self) -> Option<AnimationSpec> {
        let PresetMotion::Keyframes(anim) = &self.motion else {
            return None;
        };
        let iterations = match anim.iteration_count {
            IterationCount::Finite(n) => IterationCount::Finite(n),
            IterationCount::Infinite => IterationCount::Finite(1.0),
        };
        let reduced = if self.spec.reduced_motion_instant {
            ReducedMotionBehavior::InstantEnd
        } else {
            ReducedMotionBehavior::Keep
        };
        let mut out = anim.clone().iterations(iterations).fill_mode(AnimationFillMode::Both).reduced_motion(reduced);
        out.duration_ms = self.spec.duration_ms;
        out.delay_ms = self.spec.delay_ms;
        out.default_easing = self.spec.easing;
        Some(out)
    }
}

impl From<AnimationSpec> for EnterExitPreset {
    #[inline]
    fn from(animation: AnimationSpec) -> Self {
        Self::keyframes(animation)
    }
}

impl From<MotionPose> for EnterExitPreset {
    /// A pose preset with the default enter timing.
    #[inline]
    fn from(pose: MotionPose) -> Self {
        Self::pose(pose, DEFAULT_ENTER_MS)
    }
}

fn exit_pose(pose: MotionPose) -> EnterExitPreset {
    EnterExitPreset::pose(pose, DEFAULT_EXIT_MS).easing(EasingCurve::EaseIn)
}

fn enter_pose(pose: MotionPose) -> EnterExitPreset {
    EnterExitPreset::pose(pose, DEFAULT_ENTER_MS)
}

fn translated(x: f32, y: f32) -> MotionPose {
    MotionPose::new().transform(Transform2D::translate(x, y))
}

fn scaled(s: f32) -> MotionPose {
    MotionPose::new().transform(Transform2D::scale(s))
}

/// Inherent `EnterExitPreset` builder methods on a named preset, so `FadeIn::new().spring(...)`
/// needs no trait import.
macro_rules! preset_builders {
    ($($name:ident),*) => {$(
        impl $name {
            /// [`EnterExitPreset::duration_ms`].
            #[must_use]
            pub fn duration_ms(self, ms: u32) -> EnterExitPreset {
                EnterExitPreset::from(self).duration_ms(ms)
            }

            /// [`EnterExitPreset::delay_ms`].
            #[must_use]
            pub fn delay_ms(self, ms: u32) -> EnterExitPreset {
                EnterExitPreset::from(self).delay_ms(ms)
            }

            /// [`EnterExitPreset::easing`].
            #[must_use]
            pub fn easing(self, easing: EasingCurve) -> EnterExitPreset {
                EnterExitPreset::from(self).easing(easing)
            }

            /// [`EnterExitPreset::spring`].
            #[must_use]
            pub fn spring(self, spring: SpringSpec) -> EnterExitPreset {
                EnterExitPreset::from(self).spring(spring)
            }

            /// [`EnterExitPreset::reduced_motion_instant`].
            #[must_use]
            pub fn reduced_motion_instant(self, instant: bool) -> EnterExitPreset {
                EnterExitPreset::from(self).reduced_motion_instant(instant)
            }

            /// [`EnterExitPreset::opacity`].
            #[must_use]
            pub fn opacity(self, opacity: f32) -> EnterExitPreset {
                EnterExitPreset::from(self).opacity(opacity)
            }

            /// [`EnterExitPreset::blur`].
            #[must_use]
            pub fn blur(self, radius_px: f32) -> EnterExitPreset {
                EnterExitPreset::from(self).blur(radius_px)
            }
        }
    )*};
}

macro_rules! fixed_presets {
    ($($(#[$doc:meta])* $name:ident => $make:expr;)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, Default, PartialEq)]
        pub struct $name;

        impl $name {
            /// The preset.
            #[inline]
            pub const fn new() -> Self {
                Self
            }
        }

        impl From<$name> for EnterExitPreset {
            fn from(_: $name) -> Self {
                $make
            }
        }

        preset_builders!($name);
    )*};
}

fixed_presets! {
    /// Fades in from opacity `0`.
    FadeIn => enter_pose(MotionPose::new().opacity(0.0));
    /// Fades out to opacity `0`.
    FadeOut => exit_pose(MotionPose::new().opacity(0.0));
    /// Grows from scale `0` about the node's center.
    ZoomIn => enter_pose(scaled(0.0));
    /// Shrinks to scale `0` about the node's center.
    ZoomOut => exit_pose(scaled(0.0));
}

macro_rules! slide_presets {
    ($($(#[$doc:meta])* $name:ident => $make:ident, |$o:ident| ($dx:expr, $dy:expr);)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct $name {
            /// Slide distance in logical pixels.
            pub offset: f32,
        }

        impl $name {
            /// The preset over [`DEFAULT_SLIDE_PX`].
            #[inline]
            pub const fn new() -> Self {
                Self { offset: DEFAULT_SLIDE_PX }
            }

            /// The preset over `offset` logical pixels.
            #[inline]
            pub const fn by(offset: f32) -> Self {
                Self { offset }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl From<$name> for EnterExitPreset {
            fn from(p: $name) -> Self {
                let $o = p.offset;
                $make(translated($dx, $dy))
            }
        }

        preset_builders!($name);
    )*};
}

slide_presets! {
    /// Enters moving up: starts the offset below its laid-out position.
    SlideInUp => enter_pose, |o| (0.0, o);
    /// Enters moving down: starts the offset above its laid-out position.
    SlideInDown => enter_pose, |o| (0.0, -o);
    /// Enters moving left: starts the offset right of its laid-out position.
    SlideInLeft => enter_pose, |o| (o, 0.0);
    /// Enters moving right: starts the offset left of its laid-out position.
    SlideInRight => enter_pose, |o| (-o, 0.0);
    /// Exits moving up: ends the offset above its laid-out position.
    SlideOutUp => exit_pose, |o| (0.0, -o);
    /// Exits moving down: ends the offset below its laid-out position.
    SlideOutDown => exit_pose, |o| (0.0, o);
    /// Exits moving left: ends the offset left of its laid-out position.
    SlideOutLeft => exit_pose, |o| (-o, 0.0);
    /// Exits moving right: ends the offset right of its laid-out position.
    SlideOutRight => exit_pose, |o| (o, 0.0);
}

macro_rules! scale_presets {
    ($($(#[$doc:meta])* $name:ident => $make:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct $name {
            /// Start (enter) or end (exit) scale.
            pub scale: f32,
        }

        impl $name {
            /// The preset at [`DEFAULT_SCALE`].
            #[inline]
            pub const fn new() -> Self {
                Self { scale: DEFAULT_SCALE }
            }

            /// The preset at `scale`.
            #[inline]
            pub const fn at(scale: f32) -> Self {
                Self { scale }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl From<$name> for EnterExitPreset {
            fn from(p: $name) -> Self {
                $make(scaled(p.scale).opacity(0.0))
            }
        }

        preset_builders!($name);
    )*};
}

scale_presets! {
    /// Fades in from opacity `0` while scaling up from [`DEFAULT_SCALE`] (or [`ScaleIn::at`]).
    ScaleIn => enter_pose;
    /// Fades out to opacity `0` while scaling down to [`DEFAULT_SCALE`] (or [`ScaleOut::at`]).
    ScaleOut => exit_pose;
}
