//! Zero-allocation interruptible FLIP shared-element (Hero) transition solver
//! ([`HeroRect`], [`FlipTransform`], [`HeroFlight`]).
//!
//! Computes exact compositor-only transforms (`translate_x`, `translate_y`, `scale_x`, `scale_y`,
//! `border_radius`) that map a target layout box back to an interpolated shared-element rectangle
//! with zero layout thrash, supporting velocity-preserving mid-flight reversal, live target
//! retargeting, interactive gesture scrubbing (e.g. swipe-back), and `prefers-reduced-motion`.

use crate::{finite_or, non_negative_or, SpringSpec, SpringState};

const MIN_EXTENT: f32 = 1e-3;

/// Axis-aligned shared-element geometry snapshot in surface logical pixels (dp).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HeroRect {
    /// Left coordinate in dp.
    pub x: f32,
    /// Top coordinate in dp.
    pub y: f32,
    /// Width in dp.
    pub width: f32,
    /// Height in dp.
    pub height: f32,
    /// Uniform corner radius in dp.
    pub border_radius: f32,
}

impl HeroRect {
    /// Creates a [`HeroRect`] from position, size, and corner radius.
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32, border_radius: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            border_radius,
        }
    }

    /// Linearly interpolates between `self` (`t = 0.0`) and `other` (`t = 1.0`).
    ///
    /// Allows slight spring overshoot outside `[0.0, 1.0]` while clamping width, height, and
    /// `border_radius` to non-negative finite values.
    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = finite_or(t, 0.0);
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            width: (self.width + (other.width - self.width) * t).max(0.0),
            height: (self.height + (other.height - self.height) * t).max(0.0),
            border_radius: (self.border_radius + (other.border_radius - self.border_radius) * t)
                .max(0.0),
        }
    }
}

/// Compositor-only FLIP transform applied around the target box's center (or top-left via
/// [`Self::top_left_translate`]) to render `current` without relayout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlipTransform {
    /// Center-origin horizontal translation in dp (`current_center_x - target_center_x`).
    pub translate_x: f32,
    /// Center-origin vertical translation in dp (`current_center_y - target_center_y`).
    pub translate_y: f32,
    /// Horizontal scale factor (`current.width / target.width`, clamped `>= 1e-3`).
    pub scale_x: f32,
    /// Vertical scale factor (`current.height / target.height`, clamped `>= 1e-3`).
    pub scale_y: f32,
    /// Interpolated corner radius in dp.
    pub border_radius: f32,
    /// Interpolated geometry rectangle in surface coordinates.
    pub current_rect: HeroRect,
    /// Current progress (`0.0` at `from`, `1.0` at `to`; may slightly overshoot on underdamped springs).
    pub progress: f32,
}

impl FlipTransform {
    /// Computes the exact center-origin compositor FLIP transform placing a node laid out at
    /// `target` visually onto `current`.
    #[inline]
    pub fn from_rects(current: HeroRect, target: HeroRect, progress: f32) -> Self {
        let cur_w = non_negative_or(current.width, 0.0);
        let cur_h = non_negative_or(current.height, 0.0);
        let tgt_w = non_negative_or(target.width, 0.0);
        let tgt_h = non_negative_or(target.height, 0.0);

        let cur_cx = finite_or(current.x, 0.0) + cur_w * 0.5;
        let cur_cy = finite_or(current.y, 0.0) + cur_h * 0.5;
        let tgt_cx = finite_or(target.x, 0.0) + tgt_w * 0.5;
        let tgt_cy = finite_or(target.y, 0.0) + tgt_h * 0.5;

        let scale_x = if tgt_w > MIN_EXTENT {
            (cur_w / tgt_w).max(MIN_EXTENT)
        } else {
            1.0
        };
        let scale_y = if tgt_h > MIN_EXTENT {
            (cur_h / tgt_h).max(MIN_EXTENT)
        } else {
            1.0
        };

        Self {
            translate_x: cur_cx - tgt_cx,
            translate_y: cur_cy - tgt_cy,
            scale_x,
            scale_y,
            border_radius: non_negative_or(current.border_radius, 0.0),
            current_rect: current,
            progress: finite_or(progress, 0.0),
        }
    }

    /// Returns the equivalent `(tx, ty)` translation when the host applies `scale` around the
    /// element's top-left origin `(0, 0)` instead of center `(50%, 50%)`.
    #[inline]
    pub fn top_left_translate(self, target: HeroRect) -> (f32, f32) {
        (
            finite_or(self.current_rect.x, 0.0) - finite_or(target.x, 0.0),
            finite_or(self.current_rect.y, 0.0) - finite_or(target.y, 0.0),
        )
    }

    /// Returns `true` when this transform is effectively identity (`to` settled).
    #[inline]
    pub fn is_identity(self) -> bool {
        self.translate_x.abs() <= 1e-3
            && self.translate_y.abs() <= 1e-3
            && (self.scale_x - 1.0).abs() <= 1e-3
            && (self.scale_y - 1.0).abs() <= 1e-3
    }
}

/// Interruptible, zero-allocation spring-driven FLIP shared-element flight controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeroFlight {
    from: HeroRect,
    to: HeroRect,
    spec: SpringSpec,
    spring: SpringState,
    scrubbing: bool,
    reduced_motion: bool,
}

impl HeroFlight {
    /// Starts a new spring-driven FLIP transition from `from` (`progress = 0.0`) to `to` (`1.0`).
    #[inline]
    pub fn new(from: HeroRect, to: HeroRect, spec: SpringSpec) -> Self {
        Self {
            from,
            to,
            spec,
            spring: SpringState::new(0.0, 1.0),
            scrubbing: false,
            reduced_motion: false,
        }
    }

    /// Starts a transition that snaps immediately to `to` on the first step when
    /// `prefers-reduced-motion` is enabled.
    #[inline]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        if reduced {
            self.spring = SpringState::new(1.0, 1.0);
        }
        self
    }

    /// Current source rectangle (`progress = 0.0`).
    #[inline]
    pub const fn from_rect(&self) -> HeroRect {
        self.from
    }

    /// Current destination rectangle (`progress = 1.0`).
    #[inline]
    pub const fn to_rect(&self) -> HeroRect {
        self.to
    }

    /// Current spring target (`1.0` forward, `0.0` reversed).
    #[inline]
    pub const fn target_progress(&self) -> f32 {
        self.spring.target
    }

    /// Live progress velocity in normalized progress units per second.
    #[inline]
    pub const fn velocity(&self) -> f32 {
        self.spring.velocity
    }

    /// Returns `true` when not scrubbing and the underlying spring has settled at its target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        !self.scrubbing && self.spring.is_settled(&self.spec)
    }

    /// Evaluates the current [`FlipTransform`] relative to `self.to` without advancing time.
    #[inline]
    pub fn sample(&self) -> FlipTransform {
        let p = self.spring.value;
        let current = self.from.lerp(self.to, p);
        FlipTransform::from_rects(current, self.to, p)
    }

    /// Advances the spring by `dt_s` seconds and returns the updated [`FlipTransform`].
    pub fn step(&mut self, dt_s: f32) -> FlipTransform {
        if self.reduced_motion {
            self.scrubbing = false;
            self.spring.value = self.spring.target;
            self.spring.velocity = 0.0;
            return self.sample();
        }
        if !self.scrubbing {
            self.spring.step(&self.spec, dt_s);
        }
        self.sample()
    }

    /// Reverses the flight mid-air (`1.0 <-> 0.0`) while preserving exact live spring velocity.
    #[inline]
    pub fn reverse(&mut self) {
        self.scrubbing = false;
        let next_target = if self.spring.target >= 0.5 { 0.0 } else { 1.0 };
        self.spring.retarget(next_target);
        if self.reduced_motion {
            self.spring.value = next_target;
            self.spring.velocity = 0.0;
        }
    }

    /// Updates the destination rectangle live (e.g. during window resize or scroll) without
    /// resetting progress or velocity.
    #[inline]
    pub fn retarget_to(&mut self, new_to: HeroRect) {
        self.to = new_to;
    }

    /// Scrubs the transition directly to `progress` (`0.0..=1.0`, e.g. driven by an interactive
    /// edge-swipe back gesture), pausing spring integration until [`Self::release`] is called.
    #[inline]
    pub fn scrub(&mut self, progress: f32) -> FlipTransform {
        self.scrubbing = true;
        let p = finite_or(progress, 0.0).clamp(0.0, 1.0);
        self.spring.value = p;
        self.spring.velocity = 0.0;
        self.sample()
    }

    /// Hands control back from interactive scrubbing to the spring solver with initial
    /// `velocity_per_s` (normalized progress/sec) toward `1.0` (`commit_to_target == true`) or
    /// `0.0` (`commit_to_target == false`).
    #[inline]
    pub fn release(&mut self, velocity_per_s: f32, commit_to_target: bool) {
        self.scrubbing = false;
        let target = if commit_to_target { 1.0 } else { 0.0 };
        self.spring.target = target;
        self.spring.velocity = if self.reduced_motion {
            0.0
        } else {
            finite_or(velocity_per_s, 0.0)
        };
        if self.reduced_motion {
            self.spring.value = target;
        }
    }
}
