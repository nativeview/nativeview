//! Packed `RGBA8888` color word value ([`Rgba`]).

use nativeview_abi::table::FieldKind;

use super::WordValue;

/// Packed `RGBA8888` color (`r | g<<8 | b<<16 | a<<24`) stored in a single `u32` table word.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgba(pub u32);

impl Rgba {
    /// Fully transparent black (`rgba(0, 0, 0, 0)`).
    pub const TRANSPARENT: Self = Self(0);
    /// Opaque black (`rgba(0, 0, 0, 255)`).
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white (`rgba(255, 255, 255, 255)`).
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// Constructs a color from 8-bit red, green, blue, and alpha channels.
    #[inline(always)]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(u32::from_le_bytes([r, g, b, a]))
    }

    /// Constructs an opaque (`a = 255`) color from 8-bit RGB channels.
    #[inline(always)]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 255)
    }

    /// Returns the 8-bit red channel.
    #[inline(always)]
    pub const fn r(self) -> u8 {
        self.0 as u8
    }

    /// Returns the 8-bit green channel.
    #[inline(always)]
    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Returns the 8-bit blue channel.
    #[inline(always)]
    pub const fn b(self) -> u8 {
        (self.0 >> 16) as u8
    }

    /// Returns the 8-bit alpha channel.
    #[inline(always)]
    pub const fn a(self) -> u8 {
        (self.0 >> 24) as u8
    }

    /// Returns a copy of this color with its alpha channel replaced by `a`.
    #[inline(always)]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self(self.0 & 0x00FF_FFFF | (a as u32) << 24)
    }

    /// Returns a copy with its alpha multiplied by `factor` (clamped to `0.0..=1.0`; NaN gives `0`).
    #[inline]
    #[must_use]
    pub fn scale_alpha(self, factor: f32) -> Self {
        let a = (f32::from(self.a()) * factor.clamp(0.0, 1.0)).round() as u8;
        self.with_alpha(a)
    }

    /// Returns the raw little-endian `RGBA8888` `u32` word.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

/// Both pack `r | g << 8 | b << 16 | a << 24`: theme / style colors become table words for free.
impl From<nativeview_abi::ColorRgba> for Rgba {
    #[inline(always)]
    fn from(c: nativeview_abi::ColorRgba) -> Self {
        Self(c.to_u32())
    }
}

impl From<Rgba> for nativeview_abi::ColorRgba {
    #[inline(always)]
    fn from(c: Rgba) -> Self {
        Self::from_u32(c.0)
    }
}

impl WordValue for Rgba {
    const BITS: u8 = 32;
    const KIND: FieldKind = FieldKind::Color;
    #[inline(always)]
    fn to_bits(self) -> u32 {
        self.0
    }
    #[inline(always)]
    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}
