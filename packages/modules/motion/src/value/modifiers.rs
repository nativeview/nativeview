//! Composable animation algebra ([`MotionAnimation`]): `with_spring`, `with_timing`,
//! `with_decay`, `with_delay`, `with_sequence`, `with_repeat`, and `with_clamp`.
//!
//! A [`MotionAnimation`] is a `Copy` description stored inline: its tree of
//! [`AnimationNode`]s lives in a fixed array of [`MAX_ANIMATION_NODES`] entries in post-order
//! (children before parents, root last), so building, nesting, and starting an animation never
//! touches the heap. [`MotionAnimation::start`] resolves it against a start `(value, velocity)`
//! into an [`ActiveAnimation`](super::ActiveAnimation) with exact random-access evaluation.

use nativeview_physics::{DecaySpec, EasingCurve, SpringSpec};

use super::player::ActiveAnimation;
use crate::spring::MotionPreference;

/// Largest number of [`AnimationNode`]s one [`MotionAnimation`] holds (leaves plus every
/// `with_delay` / `with_sequence` seam / `with_repeat` / `with_clamp` wrapper).
///
/// Composing past the limit keeps the part that fits: a sequence drops the steps that no longer
/// fit and a wrapper returns its inner animation unchanged (debug builds assert instead).
pub const MAX_ANIMATION_NODES: usize = 16;

/// Iteration count of [`with_repeat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Repeat {
    /// Plays the inner animation `n` times (`0` completes immediately without moving).
    Finite(u32),
    /// Repeats until the value is set, re-animated, or cancelled.
    Infinite,
}

/// One node of a [`MotionAnimation`] tree. Child fields are indices into
/// [`MotionAnimation::nodes`] and always point at earlier nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnimationNode {
    /// Damped spring to `target`. Starts with `velocity` when `has_velocity`, otherwise with the
    /// value's current velocity.
    Spring {
        /// Resting value.
        target: f32,
        /// Spring physics.
        spec: SpringSpec,
        /// Explicit launch velocity (units/s), used when `has_velocity` is set.
        velocity: f32,
        /// Whether `velocity` overrides the inherited velocity.
        has_velocity: bool,
    },
    /// Eased interpolation to `target` over `duration_s`.
    Timing {
        /// Final value.
        target: f32,
        /// Duration in seconds.
        duration_s: f32,
        /// Timing function.
        easing: EasingCurve,
    },
    /// Exponential decay launched with `velocity`, stopping dead at `min` / `max`.
    Decay {
        /// Deceleration physics.
        spec: DecaySpec,
        /// Launch velocity (units/s).
        velocity: f32,
        /// Lower bound (`f32::NEG_INFINITY` when unclamped).
        min: f32,
        /// Upper bound (`f32::INFINITY` when unclamped).
        max: f32,
    },
    /// Holds the current value (velocity `0`) for `duration_s`.
    Hold {
        /// Hold duration in seconds.
        duration_s: f32,
    },
    /// Plays `first`, then `second` starting from `first`'s final value and velocity.
    Then {
        /// Node played first.
        first: u8,
        /// Node played once `first` completes.
        second: u8,
    },
    /// Replays `inner` from the repeat's start state; with `reverse`, every odd iteration plays
    /// `inner` backwards in time (CSS / WAAPI `direction: alternate`).
    Repeat {
        /// Repeated node.
        inner: u8,
        /// Iteration count.
        repeat: Repeat,
        /// Alternate direction on odd iterations.
        reverse: bool,
    },
    /// Clamps `inner`'s value to `[min, max]` (velocity `0` while held at a bound).
    Clamp {
        /// Lower bound.
        min: f32,
        /// Upper bound.
        max: f32,
        /// Clamped node.
        inner: u8,
    },
}

impl AnimationNode {
    /// Placeholder filling unused array slots.
    const EMPTY: Self = Self::Hold { duration_s: 0.0 };

    #[inline]
    fn offset_children(self, by: u8) -> Self {
        match self {
            Self::Then { first, second } => Self::Then {
                first: first + by,
                second: second + by,
            },
            Self::Repeat { inner, repeat, reverse } => Self::Repeat {
                inner: inner + by,
                repeat,
                reverse,
            },
            Self::Clamp { min, max, inner } => Self::Clamp {
                min,
                max,
                inner: inner + by,
            },
            leaf => leaf,
        }
    }
}

/// A composable, `Copy`, heap-free animation description (Reanimated-style modifiers).
///
/// Build one with [`with_spring`], [`with_timing`], [`with_decay`], [`with_delay`],
/// [`with_sequence`], [`with_repeat`], or [`with_clamp`], then hand it to
/// [`MotionValue::animate`](super::MotionValue::animate) or [`Self::start`] it directly.
///
/// Every node starts from the value and velocity its predecessor ended with: a sequence step
/// picks up exactly where the previous one stopped, and a spring without an explicit
/// [`Self::with_velocity`] inherits the velocity of the motion it interrupts.
///
/// ```rust
/// use nativeview_motion::value::{with_delay, with_sequence, with_spring, with_timing};
/// use nativeview_motion::{EasingCurve, MotionPreference, SpringSpec};
///
/// let shake = with_sequence([
///     with_timing(20.0, 120, EasingCurve::EaseOut),
///     with_delay(80, with_spring(0.0, SpringSpec::snappy())),
/// ]);
/// let mut active = shake.start(0.0, 0.0, MotionPreference::Full);
/// assert_eq!(active.eval_at(0.12).0, 20.0);
/// assert_eq!(active.eval_at(0.15).0, 20.0); // holding during the delay
/// while !active.step(1.0 / 120.0, MotionPreference::Full) {}
/// assert_eq!(active.value(), 0.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionAnimation {
    nodes: [AnimationNode; MAX_ANIMATION_NODES],
    len: u8,
    /// Bit `i` set: node `i` completes instantly under `prefers-reduced-motion`.
    instant: u16,
}

impl MotionAnimation {
    #[inline]
    const fn leaf(node: AnimationNode) -> Self {
        let mut nodes = [AnimationNode::EMPTY; MAX_ANIMATION_NODES];
        nodes[0] = node;
        Self {
            nodes,
            len: 1,
            instant: 1,
        }
    }

    /// The node tree in post-order (the root is the last node).
    #[inline]
    pub fn nodes(&self) -> &[AnimationNode] {
        &self.nodes[..usize::from(self.len)]
    }

    /// Index of the root node.
    #[inline]
    pub const fn root(&self) -> u8 {
        self.len - 1
    }

    /// Whether node `idx` completes instantly under `prefers-reduced-motion`.
    #[inline]
    pub const fn is_instant_when_reduced(&self, idx: u8) -> bool {
        idx < 16 && (self.instant >> idx) & 1 == 1
    }

    /// Wraps the root as the child of `make(root)` (unchanged when full).
    fn wrap(mut self, make: impl FnOnce(u8) -> AnimationNode) -> Self {
        let len = usize::from(self.len);
        debug_assert!(len < MAX_ANIMATION_NODES, "MotionAnimation exceeds MAX_ANIMATION_NODES");
        if len >= MAX_ANIMATION_NODES {
            return self;
        }
        self.nodes[len] = make(self.root());
        self.instant |= 1 << len;
        self.len += 1;
        self
    }

    /// `self` then `next` (only `self` when the combination does not fit).
    fn then(mut self, next: &Self) -> Self {
        let (len, add) = (usize::from(self.len), usize::from(next.len));
        debug_assert!(len + add < MAX_ANIMATION_NODES, "MotionAnimation exceeds MAX_ANIMATION_NODES");
        if len + add >= MAX_ANIMATION_NODES {
            return self;
        }
        let first = self.root();
        for (dst, src) in self.nodes[len..len + add].iter_mut().zip(next.nodes()) {
            *dst = src.offset_children(self.len);
        }
        self.instant |= next.instant << len;
        self.len += next.len;
        self.wrap(|second| AnimationNode::Then { first, second })
    }

    /// Sets the launch velocity (units/s) of a root [`with_spring`] or [`with_decay`]; other
    /// roots are unchanged.
    #[inline]
    pub fn with_velocity(mut self, velocity: f32) -> Self {
        let root = usize::from(self.root());
        match &mut self.nodes[root] {
            AnimationNode::Spring { velocity: v, has_velocity, .. } => {
                *v = velocity;
                *has_velocity = velocity.is_finite();
            }
            AnimationNode::Decay { velocity: v, .. } => *v = velocity,
            _ => {}
        }
        self
    }

    /// Bounds the animation to `[min, max]`: a root [`with_decay`] stops dead at the boundary it
    /// reaches (exact hit time); any other root is wrapped in [`with_clamp`].
    #[inline]
    pub fn clamp(mut self, min: f32, max: f32) -> Self {
        let root = usize::from(self.root());
        if let AnimationNode::Decay { min: lo, max: hi, .. } = &mut self.nodes[root] {
            *lo = min;
            *hi = max;
            return self;
        }
        with_clamp(min, max, self)
    }

    /// Whether every node of this animation completes instantly (`true`, the default) or plays
    /// normally (`false`) while `prefers-reduced-motion` is active.
    #[inline]
    pub fn reduced_motion_instant(mut self, instant: bool) -> Self {
        self.instant = if instant { (1u32 << self.len).wrapping_sub(1) as u16 } else { 0 };
        self
    }

    /// Starts this animation from `value` moving at `velocity` (units/s) under `preference`.
    #[inline]
    pub fn start(self, value: f32, velocity: f32, preference: MotionPreference) -> ActiveAnimation {
        ActiveAnimation::new(self, value, velocity, preference)
    }
}

/// Animates to `target` with spring physics, inheriting the current velocity unless
/// [`MotionAnimation::with_velocity`] sets one.
#[inline]
pub fn with_spring(target: f32, spec: SpringSpec) -> MotionAnimation {
    MotionAnimation::leaf(AnimationNode::Spring {
        target,
        spec,
        velocity: 0.0,
        has_velocity: false,
    })
}

/// Animates to `target` over `duration_ms` along `easing`.
#[inline]
pub fn with_timing(target: f32, duration_ms: u32, easing: EasingCurve) -> MotionAnimation {
    MotionAnimation::leaf(AnimationNode::Timing {
        target,
        duration_s: duration_ms as f32 / 1000.0,
        easing,
    })
}

/// Coasts from the current value with launch `velocity` (units/s), decelerating per `spec`
/// until it stops; bound it with [`MotionAnimation::clamp`].
#[inline]
pub fn with_decay(spec: DecaySpec, velocity: f32) -> MotionAnimation {
    MotionAnimation::leaf(AnimationNode::Decay {
        spec,
        velocity,
        min: f32::NEG_INFINITY,
        max: f32::INFINITY,
    })
}

/// Holds the current value for `delay_ms`, then plays `inner` (which then starts at rest).
#[inline]
pub fn with_delay(delay_ms: u32, inner: MotionAnimation) -> MotionAnimation {
    hold(delay_ms as f32 / 1000.0).then(&inner)
}

/// Plays `steps` one after another; each step starts from the previous step's final value and
/// velocity. An empty sequence completes immediately.
pub fn with_sequence(steps: impl IntoIterator<Item = MotionAnimation>) -> MotionAnimation {
    let mut steps = steps.into_iter();
    let Some(first) = steps.next() else {
        return hold(0.0);
    };
    steps.fold(first, |acc, step| acc.then(&step))
}

/// Repeats `inner` per `repeat`, restarting each iteration from the value the repeat started
/// at; with `reverse`, odd iterations play backwards (`direction: alternate`).
#[inline]
pub fn with_repeat(inner: MotionAnimation, repeat: Repeat, reverse: bool) -> MotionAnimation {
    inner.wrap(|inner| AnimationNode::Repeat { inner, repeat, reverse })
}

/// Clamps `inner`'s value to `[min, max]` (bounds are reordered when swapped; NaN bounds and
/// infinite bounds on the wrong side, such as a `+inf` minimum, leave that side unbounded).
#[inline]
pub fn with_clamp(min: f32, max: f32, inner: MotionAnimation) -> MotionAnimation {
    let (min, max) = sanitize_bounds(min, max);
    inner.wrap(|inner| AnimationNode::Clamp { min, max, inner })
}

/// `[min, max]` reordered when swapped; a NaN bound, or an infinite bound on the wrong side (a
/// `+inf` minimum), leaves that side unbounded.
#[inline]
pub(crate) fn sanitize_bounds(min: f32, max: f32) -> (f32, f32) {
    let lo = if min.is_nan() { f32::NEG_INFINITY } else { min };
    let hi = if max.is_nan() { f32::INFINITY } else { max };
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let min = if lo == f32::INFINITY { f32::NEG_INFINITY } else { lo };
    let max = if hi == f32::NEG_INFINITY { f32::INFINITY } else { hi };
    (min, max)
}

#[inline]
fn hold(duration_s: f32) -> MotionAnimation {
    MotionAnimation::leaf(AnimationNode::Hold { duration_s })
}
