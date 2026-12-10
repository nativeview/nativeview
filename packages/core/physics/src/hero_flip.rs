//! Shared-element geometry ([`HeroRect`]) and the compositor-only FLIP transform
//! ([`FlipTransform`]: `translate_x`, `translate_y`, `scale_x`, `scale_y`, `border_radius`) that
//! renders a node laid out at a target box at any in-flight rectangle with zero layout thrash.
//! [`crate::FlipFlight4D`] drives these over time.

use crate::{finite_or, non_negative_or};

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
