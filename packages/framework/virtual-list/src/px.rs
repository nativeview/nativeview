//! Sub-pixel fixed-point units (`1/16` logical pixel) eliminating cumulative float drift.
//!
//! - [`Px16`] stores a single item length, gap, padding, or viewport dimension (`u32`, up to
//!   ~268.4 million logical pixels at 0.0625 px precision).
//! - [`Px16Sum`] stores cumulative offsets and total list extents (`u64`, up to ~1.15e18 logical
//!   pixels), guaranteeing exact conservation equations without floating-point rounding drift.

use core::fmt;

/// Fixed-point sub-pixel divisor (`16` units per logical pixel, `0.0625 px` resolution).
pub const PX16_SCALE: u32 = 16;

/// `v` when it is finite and positive, otherwise `0.0` (offsets and extents from a host).
#[inline]
pub(crate) fn sanitize_nonneg_f64(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Minimum sanitized size for a list item (`1.0` logical pixel = `16` px16).
pub const MIN_ITEM_PX16: Px16 = Px16(PX16_SCALE);

/// Measurement jitter hysteresis threshold (`0.5` logical pixel = `8` px16).
pub const HYSTERESIS_PX16: Px16 = Px16(PX16_SCALE / 2);

/// Fixed-point non-negative length in `1/16` logical pixels.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Px16(pub u32);

impl Px16 {
    /// Zero length.
    pub const ZERO: Self = Self(0);

    /// Minimum item extent (`1.0` logical px).
    pub const MIN_ITEM: Self = MIN_ITEM_PX16;

    /// Default measurement hysteresis (`0.5` logical px).
    pub const HYSTERESIS: Self = HYSTERESIS_PX16;

    /// Maximum representable single-item length (~268.4M logical px).
    pub const MAX: Self = Self(u32::MAX);

    /// Wraps a raw `1/16` px integer.
    #[inline(always)]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `1/16` px integer.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Converts whole logical pixels to `Px16`, saturating at [`Px16::MAX`].
    #[inline(always)]
    pub const fn from_px_u32(px: u32) -> Self {
        Self(px.saturating_mul(PX16_SCALE))
    }

    /// Converts a logical pixel `f32` to `Px16`.
    ///
    /// Non-finite (`NaN`, `+/-Inf`) and non-positive values sanitize to [`Px16::ZERO`].
    /// Large finite values saturate to [`Px16::MAX`].
    #[inline]
    pub fn from_f32(px: f32) -> Self {
        Self::from_f64(f64::from(px))
    }

    /// Converts a logical pixel `f64` to `Px16`.
    ///
    /// Non-finite (`NaN`, `+/-Inf`) and non-positive values sanitize to [`Px16::ZERO`].
    /// Large finite values saturate to [`Px16::MAX`].
    #[inline]
    pub fn from_f64(px: f64) -> Self {
        if !px.is_finite() || px <= 0.0 {
            return Self::ZERO;
        }
        let scaled = (px * f64::from(PX16_SCALE)).round();
        if scaled >= f64::from(u32::MAX) {
            Self::MAX
        } else if scaled <= 0.0 {
            Self::ZERO
        } else {
            Self(scaled as u32)
        }
    }

    /// Converts a logical pixel `f32` to a sanitized item extent clamped to `>= MIN_ITEM_PX16`.
    ///
    /// Non-finite (`NaN`, `+/-Inf`) and values `< 1.0` return [`MIN_ITEM_PX16`].
    #[inline]
    pub fn from_f32_item(px: f32) -> Self {
        Self::from_f64_item(f64::from(px))
    }

    /// Converts a logical pixel `f64` to a sanitized item extent clamped to `>= MIN_ITEM_PX16`.
    ///
    /// Non-finite (`NaN`, `+/-Inf`) and values `< 1.0` return [`MIN_ITEM_PX16`].
    #[inline]
    pub fn from_f64_item(px: f64) -> Self {
        let v = Self::from_f64(px);
        if v.0 < MIN_ITEM_PX16.0 {
            MIN_ITEM_PX16
        } else {
            v
        }
    }

    /// Converts to logical pixels as `f32`.
    #[inline(always)]
    pub const fn to_f32(self) -> f32 {
        self.0 as f32 / (PX16_SCALE as f32)
    }

    /// Converts to logical pixels as `f64`.
    #[inline(always)]
    pub const fn to_f64(self) -> f64 {
        self.0 as f64 / (PX16_SCALE as f64)
    }

    /// Absolute difference between two lengths.
    #[inline(always)]
    pub const fn abs_diff(self, other: Self) -> Self {
        Self(self.0.abs_diff(other.0))
    }

    /// Returns `true` when `|self - other| <= threshold`.
    #[inline(always)]
    pub const fn within_hysteresis(self, other: Self, threshold: Self) -> bool {
        self.0.abs_diff(other.0) <= threshold.0
    }

    /// Saturating addition.
    #[inline(always)]
    pub const fn saturating_add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }

    /// Saturating subtraction.
    #[inline(always)]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }

    /// Scales a length by an unsigned factor (`f64`), sanitizing non-finite/negative inputs to `0`.
    #[inline]
    pub fn scale_f64(self, factor: f64) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return Self::ZERO;
        }
        let scaled = (f64::from(self.0) * factor).round();
        if scaled >= f64::from(u32::MAX) {
            Self::MAX
        } else if scaled <= 0.0 {
            Self::ZERO
        } else {
            Self(scaled as u32)
        }
    }

    /// Widens to [`Px16Sum`].
    #[inline(always)]
    pub const fn to_sum(self) -> Px16Sum {
        Px16Sum(self.0 as u64)
    }
}

impl fmt::Display for Px16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.4}px", self.to_f64())
    }
}

/// Exact cumulative offset or total list extent in `1/16` logical pixels (`u64`).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Px16Sum(pub u64);

impl Px16Sum {
    /// Zero offset.
    pub const ZERO: Self = Self(0);

    /// Maximum representable cumulative extent.
    pub const MAX: Self = Self(u64::MAX);

    /// Wraps a raw `u64` in `1/16` px units.
    #[inline(always)]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw `u64` in `1/16` px units.
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Converts whole logical pixels (`u64`) to `Px16Sum`, saturating on overflow.
    #[inline(always)]
    pub const fn from_px_u64(px: u64) -> Self {
        Self(px.saturating_mul(PX16_SCALE as u64))
    }

    /// Widens a single [`Px16`] length.
    #[inline(always)]
    pub const fn from_px16(v: Px16) -> Self {
        Self(v.0 as u64)
    }

    /// Converts a logical pixel `f32` to `Px16Sum` (non-finite/negative -> `0`).
    #[inline]
    pub fn from_f32(px: f32) -> Self {
        Self::from_f64(f64::from(px))
    }

    /// Converts a logical pixel `f64` to `Px16Sum` (non-finite/negative -> `0`).
    #[inline]
    pub fn from_f64(px: f64) -> Self {
        if !px.is_finite() || px <= 0.0 {
            return Self::ZERO;
        }
        let scaled = (px * f64::from(PX16_SCALE)).round();
        if scaled >= (u64::MAX as f64) {
            Self::MAX
        } else if scaled <= 0.0 {
            Self::ZERO
        } else {
            Self(scaled as u64)
        }
    }

    /// Converts to logical pixels as `f32`.
    #[inline(always)]
    pub const fn to_f32(self) -> f32 {
        (self.0 as f64 / (PX16_SCALE as f64)) as f32
    }

    /// Converts to logical pixels as `f64`.
    #[inline(always)]
    pub const fn to_f64(self) -> f64 {
        self.0 as f64 / (PX16_SCALE as f64)
    }

    /// Saturating addition.
    #[inline(always)]
    pub const fn saturating_add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }

    /// Saturating addition with a [`Px16`].
    #[inline(always)]
    pub const fn saturating_add_px16(self, rhs: Px16) -> Self {
        Self(self.0.saturating_add(rhs.0 as u64))
    }

    /// Saturating subtraction.
    #[inline(always)]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }

    /// Saturating subtraction with a [`Px16`].
    #[inline(always)]
    pub const fn saturating_sub_px16(self, rhs: Px16) -> Self {
        Self(self.0.saturating_sub(rhs.0 as u64))
    }

    /// Absolute difference between two cumulative offsets.
    #[inline(always)]
    pub const fn abs_diff(self, other: Self) -> Self {
        Self(self.0.abs_diff(other.0))
    }

    /// Signed difference `self - other` clamped to `i64::MIN..=i64::MAX`.
    #[inline(always)]
    pub const fn signed_diff(self, other: Self) -> i64 {
        if self.0 >= other.0 {
            let diff = self.0 - other.0;
            if diff > i64::MAX as u64 {
                i64::MAX
            } else {
                diff as i64
            }
        } else {
            let diff = other.0 - self.0;
            if diff > (i64::MAX as u64) {
                i64::MIN
            } else {
                -(diff as i64)
            }
        }
    }

    /// Applies a signed `px16` delta, clamping below at `0` and above at `u64::MAX`.
    #[inline(always)]
    pub const fn apply_signed_delta(self, delta_px16: i64) -> Self {
        if delta_px16 >= 0 {
            Self(self.0.saturating_add(delta_px16 as u64))
        } else {
            Self(self.0.saturating_sub(delta_px16.unsigned_abs()))
        }
    }

    /// Narrows to [`Px16`], saturating at [`Px16::MAX`].
    #[inline(always)]
    pub const fn saturating_to_px16(self) -> Px16 {
        if self.0 > u32::MAX as u64 {
            Px16::MAX
        } else {
            Px16(self.0 as u32)
        }
    }
}

impl From<Px16> for Px16Sum {
    #[inline(always)]
    fn from(value: Px16) -> Self {
        Self(value.0 as u64)
    }
}

impl fmt::Display for Px16Sum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.4}px", self.to_f64())
    }
}
