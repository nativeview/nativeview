//! Strongly typed bitflags wrapper for [`crate::Lottie::lottie_flags`].

use crate::policy::{
    LOTTIE_FLAG_INHERIT_TEXT_COLOR, LOTTIE_FLAG_MIRROR_DIRECTIONAL, LOTTIE_FLAG_REDUCED_MOTION,
};

/// Bitflag on `Lottie::lottie_flags` forcing static `reduced_motion_frame` poster rendering.
pub const LOTTIE_REDUCED_MOTION_BIT: u8 = LOTTIE_FLAG_REDUCED_MOTION as u8;
/// Bitflag on `Lottie::lottie_flags` mirroring composition geometry horizontally under RTL layout.
pub const LOTTIE_MIRROR_DIRECTIONAL_BIT: u8 = LOTTIE_FLAG_MIRROR_DIRECTIONAL as u8;
/// Bitflag on `Lottie::lottie_flags` binding `"color.primary"` to inherited `Typography::color`
/// when `tint` is unset and `"color.primary"` is not overridden in `slots`.
pub const LOTTIE_INHERIT_TEXT_COLOR_BIT: u8 = LOTTIE_FLAG_INHERIT_TEXT_COLOR as u8;

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` bitflags wrapper for `Lottie::lottie_flags`
    /// (`LOTTIE_REDUCED_MOTION_BIT`, `LOTTIE_MIRROR_DIRECTIONAL_BIT`,
    /// `LOTTIE_INHERIT_TEXT_COLOR_BIT`).
    pub struct LottieFlags(pub u8);
}

impl LottieFlags {
    /// Empty lottie flags (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns `true` when every bit in `mask` is set.
    #[inline(always)]
    pub const fn contains(self, mask: u8) -> bool {
        (self.0 & mask) == mask
    }
}
