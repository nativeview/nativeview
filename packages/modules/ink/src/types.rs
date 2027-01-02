//! Plain-data ink types: [`InkPoint`], [`PointerKind`], [`InkRect`], [`StrokeStyle`],
//! [`InkStroke`], [`InkDocument`], and interactive outcome/policy enums.

use nativeview_abi::{
    ColorRgba, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};

pub use crate::document::{InkDocument, InkStroke};

/// Sanitizes `v`, returning `fallback` when non-finite.
#[inline]
pub(crate) fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Input device that produced an ink stroke.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointerKind {
    /// Mouse or trackpad cursor.
    #[default]
    Mouse = 0,
    /// Stylus or digital pen.
    Pen = 1,
    /// Direct finger touch contact.
    Touch = 2,
}

impl PointerKind {
    /// Converts a `nativeview-abi` `NV_POINTER_TYPE_*` value into a [`PointerKind`].
    #[inline]
    #[must_use]
    pub const fn from_abi(raw: u8) -> Self {
        match raw {
            NV_POINTER_TYPE_PEN => Self::Pen,
            NV_POINTER_TYPE_TOUCH => Self::Touch,
            _ => Self::Mouse,
        }
    }

    /// Converts this pointer kind back to its `NV_POINTER_TYPE_*` discriminant.
    #[inline]
    #[must_use]
    pub const fn to_abi(self) -> u8 {
        match self {
            Self::Mouse => NV_POINTER_TYPE_MOUSE,
            Self::Pen => NV_POINTER_TYPE_PEN,
            Self::Touch => NV_POINTER_TYPE_TOUCH,
        }
    }
}

/// One raw input sample along a freehand ink stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InkPoint {
    /// Horizontal position in logical surface pixels.
    pub x: f32,
    /// Vertical position in logical surface pixels.
    pub y: f32,
    /// Monotonic sample timestamp in microseconds.
    pub time_us: u64,
    /// Optional normalized contact pressure in `[0.0, 1.0]`; `None` derives width from speed.
    pub pressure: Option<f32>,
}

impl InkPoint {
    /// Validates and constructs an [`InkPoint`], returning `None` if `x` or `y` is non-finite.
    ///
    /// Non-finite `pressure` becomes `None`; finite pressure is clamped to `[0.0, 1.0]`.
    #[inline]
    #[must_use]
    pub fn try_new(x: f32, y: f32, time_us: u64, pressure: Option<f32>) -> Option<Self> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let pressure = pressure.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 1.0));
        Some(Self { x, y, time_us, pressure })
    }

    /// Constructs a sanitized [`InkPoint`], replacing non-finite coordinates with `0.0`.
    #[inline]
    #[must_use]
    pub fn new(x: f32, y: f32, time_us: u64, pressure: Option<f32>) -> Self {
        Self {
            x: finite_or(x, 0.0),
            y: finite_or(y, 0.0),
            time_us,
            pressure: pressure.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 1.0)),
        }
    }
}

/// Axis-aligned bounding rectangle in logical surface pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InkRect {
    /// Left edge X coordinate.
    pub x: f32,
    /// Top edge Y coordinate.
    pub y: f32,
    /// Non-negative rectangle width.
    pub width: f32,
    /// Non-negative rectangle height.
    pub height: f32,
}

impl InkRect {
    /// Creates a sanitized [`InkRect`] with non-negative extents.
    #[inline]
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: finite_or(x, 0.0),
            y: finite_or(y, 0.0),
            width: finite_or(width, 0.0).max(0.0),
            height: finite_or(height, 0.0).max(0.0),
        }
    }

    /// Constructs an [`InkRect`] from inclusive `(min_x, min_y, max_x, max_y)` bounds.
    #[inline]
    #[must_use]
    pub fn from_min_max(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Self {
        let x0 = finite_or(min_x, 0.0);
        let y0 = finite_or(min_y, 0.0);
        let x1 = finite_or(max_x, x0).max(x0);
        let y1 = finite_or(max_y, y0).max(y0);
        Self { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
    }

    /// Right edge X coordinate (`x + width`).
    #[inline]
    #[must_use]
    pub fn max_x(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge Y coordinate (`y + height`).
    #[inline]
    #[must_use]
    pub fn max_y(self) -> f32 {
        self.y + self.height
    }

    /// Returns `true` when either dimension is zero.
    #[inline]
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// Returns the smallest rectangle containing both `self` and `other`.
    #[inline]
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self::from_min_max(
            self.x.min(other.x),
            self.y.min(other.y),
            self.max_x().max(other.max_x()),
            self.max_y().max(other.max_y()),
        )
    }

    /// Expands `self` to enclose a circle centered at `(cx, cy)` with radius `r`.
    #[inline]
    #[must_use]
    pub fn expand_circle(self, cx: f32, cy: f32, r: f32) -> Self {
        if !cx.is_finite() || !cy.is_finite() {
            return self;
        }
        let r = finite_or(r, 0.0).max(0.0);
        self.union(Self::from_min_max(cx - r, cy - r, cx + r, cy + r))
    }

    /// Returns a rectangle expanded outward by `padding` on every edge.
    #[inline]
    #[must_use]
    pub fn pad(self, padding: f32) -> Self {
        let p = finite_or(padding, 0.0).max(0.0);
        Self {
            x: self.x - p,
            y: self.y - p,
            width: self.width + p * 2.0,
            height: self.height + p * 2.0,
        }
    }
}

/// Visual and kinematic shaping parameters for an ink stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeStyle {
    /// Minimum stroke diameter in logical pixels.
    pub min_width: f32,
    /// Maximum stroke diameter in logical pixels.
    pub max_width: f32,
    /// Power-law pressure curve gamma (`1.0` linear, `< 1.0` softer, `> 1.0` firmer).
    pub pressure_gamma: f32,
    /// Interior point smoothing factor in `[0.0, 0.95]` (`0.0` = raw, tip always has zero lag).
    pub smoothing: f32,
    /// How strongly movement speed thins the stroke when pressure is absent (`0.0..=1.0`).
    pub velocity_sensitivity: f32,
    /// Speed in logical px/s at which velocity thinning reaches `min_width`.
    pub velocity_max_px_per_s: f32,
    /// Minimum spatial distance in logical pixels between consecutive spine samples.
    pub min_distance: f32,
    /// Stroke fill color for canvas painting and SVG export.
    pub color: ColorRgba,
}

impl Default for StrokeStyle {
    #[inline]
    fn default() -> Self {
        Self::signature()
    }
}

impl StrokeStyle {
    /// Balanced fountain-pen preset tuned for signatures and annotations.
    #[inline]
    #[must_use]
    pub const fn signature() -> Self {
        Self {
            min_width: 1.4,
            max_width: 4.6,
            pressure_gamma: 1.0,
            smoothing: 0.45,
            velocity_sensitivity: 0.65,
            velocity_max_px_per_s: 1_800.0,
            min_distance: 0.5,
            color: ColorRgba::rgb(15, 23, 42),
        }
    }

    /// Fine-tip technical pen preset with minimal width variation.
    #[inline]
    #[must_use]
    pub const fn fine_pen() -> Self {
        Self {
            min_width: 1.0,
            max_width: 2.2,
            pressure_gamma: 1.0,
            smoothing: 0.4,
            velocity_sensitivity: 0.35,
            velocity_max_px_per_s: 2_000.0,
            min_distance: 0.4,
            color: ColorRgba::rgb(15, 23, 42),
        }
    }

    /// Bold marker preset for visual notes and photo markups.
    #[inline]
    #[must_use]
    pub const fn marker() -> Self {
        Self {
            min_width: 4.0,
            max_width: 10.0,
            pressure_gamma: 0.9,
            smoothing: 0.5,
            velocity_sensitivity: 0.5,
            velocity_max_px_per_s: 2_200.0,
            min_distance: 0.75,
            color: ColorRgba::rgb(15, 23, 42),
        }
    }

    /// Returns a copy of `self` with every float field clamped to finite safe bounds.
    #[inline]
    #[must_use]
    pub fn sanitized(self) -> Self {
        let min_width = finite_or(self.min_width, 1.4).clamp(0.1, 256.0);
        let max_width = finite_or(self.max_width, min_width).clamp(min_width, 512.0);
        let pressure_gamma = finite_or(self.pressure_gamma, 1.0).clamp(0.1, 8.0);
        let smoothing = finite_or(self.smoothing, 0.45).clamp(0.0, 0.95);
        let velocity_sensitivity = finite_or(self.velocity_sensitivity, 0.65).clamp(0.0, 1.0);
        let velocity_max_px_per_s =
            finite_or(self.velocity_max_px_per_s, 1_800.0).clamp(10.0, 100_000.0);
        let min_distance = finite_or(self.min_distance, 0.5).clamp(0.0, 64.0);
        Self {
            min_width,
            max_width,
            pressure_gamma,
            smoothing,
            velocity_sensitivity,
            velocity_max_px_per_s,
            min_distance,
            color: self.color,
        }
    }

    /// Nominal mid-point width between `min_width` and `max_width`.
    #[inline]
    #[must_use]
    pub fn nominal_width(self) -> f32 {
        let s = self.sanitized();
        (s.min_width + s.max_width) * 0.5
    }
}

/// Incremental range of spine/outline vertices updated by one extend operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtendDelta {
    /// First spine index modified (`new_len` when nothing changed).
    pub first_changed: usize,
    /// Total spine point count after the extend.
    pub new_len: usize,
    /// Number of raw samples accepted during this extend call.
    pub accepted_samples: usize,
}

impl ExtendDelta {
    /// Returns `true` when the outline geometry changed.
    #[inline]
    #[must_use]
    pub const fn changed(self) -> bool {
        self.first_changed < self.new_len
    }
}

/// Result of feeding one sample into [`crate::InkSession::extend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtendOutcome {
    /// Sample accepted (returns the incremental [`ExtendDelta`]).
    Applied(ExtendDelta),
    /// Ignored because no stroke is currently active.
    NoActiveStroke,
    /// Ignored because a different pointer id is drawing (e.g. second finger).
    IgnoredSecondaryPointer,
    /// Ignored because the pointer type changed mid-stroke.
    IgnoredPointerTypeMismatch,
    /// Ignored because coordinates were non-finite or timestamp was out of order.
    IgnoredInvalidSample,
}

/// Outcome of routing a `nativeview-abi` [`nativeview_abi::ValidatedEvent`] into [`crate::InkSession::handle_event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InkEventOutcome {
    /// Event was not a relevant pointer event.
    Ignored,
    /// A new active stroke began on `PointerDown`.
    Began,
    /// The active stroke was extended (including any coalesced samples).
    Extended(ExtendDelta),
    /// The active stroke finished and was committed to the document.
    Ended,
    /// The active stroke was cancelled and discarded.
    Cancelled,
    /// A secondary pointer arrived while another pointer was already drawing.
    IgnoredSecondaryPointer,
    /// A touch contact was suppressed by palm rejection.
    RejectedPalm,
}

/// How [`crate::InkSession::resize`] transforms existing strokes when the drawing area changes size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResizePolicy {
    /// Update viewport metadata while keeping existing stroke coordinates untouched.
    #[default]
    KeepCoordinates,
    /// Uniformly scale and center existing strokes (and the active stroke) into the new box.
    ScaleUniform,
    /// Stretch stroke coordinates proportionally along X and Y into the new box.
    ScaleStretch,
}
