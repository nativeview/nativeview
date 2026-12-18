//! Packed CSS / Flexbox `Length` value with a free `0b11` niche for zero-overhead `Option<Length>`.

use nativeview_abi::table::{FieldKind, OptEncoding};

use super::{OptWord, WordValue};

/// Container-query-relative CSS length unit (CSS Containment Level 3 §6).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerUnit {
    /// 1% of a query container's width (`cqw`).
    Cqw = 1,
    /// 1% of a query container's height (`cqh`).
    Cqh = 2,
    /// 1% of a query container's inline size (`cqi`).
    Cqi = 3,
    /// 1% of a query container's block size (`cqb`).
    Cqb = 4,
}

impl ContainerUnit {
    /// Returns the CSS unit suffix string (`"cqw"`, `"cqh"`, `"cqi"`, or `"cqb"`).
    #[inline(always)]
    pub const fn css_suffix(self) -> &'static str {
        match self {
            Self::Cqw => "cqw",
            Self::Cqh => "cqh",
            Self::Cqi => "cqi",
            Self::Cqb => "cqb",
        }
    }

    /// Returns `true` if this unit resolves against the container's block/height axis.
    #[inline(always)]
    pub const fn is_block_axis(self) -> bool {
        matches!(self, Self::Cqh | Self::Cqb)
    }
}

/// CSS / Flexbox length packed in one word: `f32` bits with a 2-bit primary tag in the low
/// mantissa bits (`00` points, `01` percent, `10` auto / container-query unit, `11` `Option`
/// niche). Primary tag `10` sub-tags bits `2..=4` (`000` auto, `001` cqw, `010` cqh, `011` cqi,
/// `100` cqb), keeping `Option<Length>`'s `TagXor` niche and 1-word ABI unchanged.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Length(pub u32);

impl Length {
    const TAG_MASK: u32 = nativeview_abi::table::NV_LENGTH_TAG_MASK;
    const TAG_POINTS: u32 = nativeview_abi::table::NV_LENGTH_TAG_POINTS;
    const TAG_PERCENT: u32 = nativeview_abi::table::NV_LENGTH_TAG_PERCENT;
    const TAG_EXT: u32 = nativeview_abi::table::NV_LENGTH_TAG_EXT;

    const EXT_MASK: u32 = nativeview_abi::table::NV_LENGTH_EXT_MASK;
    const EXT_AUTO: u32 = nativeview_abi::table::NV_LENGTH_EXT_AUTO;
    const EXT_CQW: u32 = nativeview_abi::table::NV_LENGTH_EXT_CQW;
    const EXT_CQH: u32 = nativeview_abi::table::NV_LENGTH_EXT_CQH;
    const EXT_CQI: u32 = nativeview_abi::table::NV_LENGTH_EXT_CQI;
    const EXT_CQB: u32 = nativeview_abi::table::NV_LENGTH_EXT_CQB;

    /// CSS `auto` length.
    pub const AUTO: Self = Self(Self::EXT_AUTO);
    /// Zero logical points (`0.0`).
    pub const ZERO: Self = Self(0);

    #[inline(always)]
    const fn quantize(v: f32) -> u32 {
        if !v.is_finite() || v == 0.0 {
            return 0;
        }
        let bits = v.to_bits();
        // Avoid exponent overflow into +/-Inf when adding 2 ulps near f32::MAX.
        if (bits & 0x7FFF_FFFF) >= 0x7F7F_FFFE {
            return bits & !Self::TAG_MASK;
        }
        // Round to nearest multiple of 4 ulps so the 2 tag bits are free.
        (bits.wrapping_add(2)) & !Self::TAG_MASK
    }

    #[inline(always)]
    const fn quantize_ext(v: f32) -> u32 {
        if !v.is_finite() || v == 0.0 {
            return 0;
        }
        let bits = v.to_bits();
        // Avoid exponent overflow into +/-Inf when adding 16 ulps near f32::MAX.
        if (bits & 0x7FFF_FFFF) >= 0x7F7F_FFF0 {
            return bits & !Self::EXT_MASK;
        }
        // Round to nearest multiple of 32 ulps (18-bit mantissa: exact integers <= 262,144).
        (bits.wrapping_add(16)) & !Self::EXT_MASK
    }

    /// Constructs a length in logical points (`px`).
    #[inline(always)]
    pub const fn points(v: f32) -> Self {
        Self(Self::quantize(v) | Self::TAG_POINTS)
    }

    /// `percent(50.0)` is 50 %.
    #[inline(always)]
    pub const fn percent(v: f32) -> Self {
        Self(Self::quantize(v) | Self::TAG_PERCENT)
    }

    /// `cqw(50.0)` is `50cqw` (50% of the enclosing query container's width).
    #[inline(always)]
    pub const fn cqw(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_CQW)
    }

    /// `cqh(50.0)` is `50cqh` (50% of the enclosing `size` query container's height).
    #[inline(always)]
    pub const fn cqh(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_CQH)
    }

    /// `cqi(50.0)` is `50cqi` (50% of the enclosing query container's inline size).
    #[inline(always)]
    pub const fn cqi(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_CQI)
    }

    /// `cqb(50.0)` is `50cqb` (50% of the enclosing `size` query container's block size).
    #[inline(always)]
    pub const fn cqb(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_CQB)
    }

    /// Extracts the numeric magnitude (returns `0.0` for [`Self::AUTO`]).
    #[inline(always)]
    pub const fn value(self) -> f32 {
        if self.0 & Self::TAG_MASK == Self::TAG_EXT {
            if self.0 & Self::EXT_MASK == Self::EXT_AUTO {
                0.0
            } else {
                f32::from_bits(self.0 & !Self::EXT_MASK)
            }
        } else {
            f32::from_bits(self.0 & !Self::TAG_MASK)
        }
    }

    /// Returns `true` if this length is [`Self::AUTO`].
    #[inline(always)]
    pub const fn is_auto(self) -> bool {
        self.0 & Self::EXT_MASK == Self::EXT_AUTO
    }

    /// Returns `true` if this length is a percentage (`0%..100%`).
    #[inline(always)]
    pub const fn is_percent(self) -> bool {
        self.0 & Self::TAG_MASK == Self::TAG_PERCENT
    }

    /// Returns `true` if this length is in logical points (`px`).
    #[inline(always)]
    pub const fn is_points(self) -> bool {
        self.0 & Self::TAG_MASK == Self::TAG_POINTS
    }

    /// Returns the point value when this is a finite, positive points length, else `fallback`.
    #[inline]
    pub fn positive_points_or(self, fallback: f32) -> f32 {
        let v = self.value();
        if self.is_points() && v.is_finite() && v > 0.0 { v } else { fallback }
    }

    /// Returns the container-query unit if this length is container-relative (`cqw`/`cqh`/`cqi`/`cqb`).
    #[inline(always)]
    pub const fn container_unit(self) -> Option<ContainerUnit> {
        match self.0 & Self::EXT_MASK {
            Self::EXT_CQW => Some(ContainerUnit::Cqw),
            Self::EXT_CQH => Some(ContainerUnit::Cqh),
            Self::EXT_CQI => Some(ContainerUnit::Cqi),
            Self::EXT_CQB => Some(ContainerUnit::Cqb),
            _ => None,
        }
    }

    /// Returns `true` if this length uses a container-query-relative unit.
    #[inline(always)]
    pub const fn is_container_relative(self) -> bool {
        self.container_unit().is_some()
    }

    /// Returns the raw packed `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }

    /// Decodes a raw `u32` word back into a [`Length`] (unrecognized tags normalize to [`Self::AUTO`]).
    #[inline(always)]
    pub const fn from_word(bits: u32) -> Self {
        match bits & Self::TAG_MASK {
            Self::TAG_POINTS | Self::TAG_PERCENT => Self(bits),
            Self::TAG_EXT => match bits & Self::EXT_MASK {
                Self::EXT_AUTO => Self::AUTO,
                Self::EXT_CQW | Self::EXT_CQH | Self::EXT_CQI | Self::EXT_CQB => Self(bits),
                _ => Self::AUTO,
            },
            // Tag `11` is unused: normalize to auto so every pattern is valid.
            _ => Self::AUTO,
        }
    }

    /// Encodes `Option<Length>` into 32 bits with `0 = None` via tag-niche XOR.
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            // Valid low tags are {00, 01, 10}; XORing with 0b11 maps them to {11, 10, 01},
            // guaranteeing non-zero low tag bits so `0` is strictly `None`.
            Some(l) => Self::from_word(l.0).0 ^ Self::TAG_MASK,
        }
    }

    /// Converts this packed length into an unpacked [`nativeview_abi::Dimension`].
    #[inline(always)]
    pub const fn to_dimension(self) -> nativeview_abi::Dimension {
        if self.is_points() {
            nativeview_abi::Dimension::Points(self.value())
        } else if self.is_percent() {
            nativeview_abi::Dimension::Percent(self.value())
        } else if let Some(u) = self.container_unit() {
            match u {
                ContainerUnit::Cqw => nativeview_abi::Dimension::Cqw(self.value()),
                ContainerUnit::Cqh => nativeview_abi::Dimension::Cqh(self.value()),
                ContainerUnit::Cqi => nativeview_abi::Dimension::Cqi(self.value()),
                ContainerUnit::Cqb => nativeview_abi::Dimension::Cqb(self.value()),
            }
        } else {
            nativeview_abi::Dimension::Auto
        }
    }

    /// Resolves against `basis` (percent base); `None` for `auto` or container-relative units.
    #[inline]
    pub fn resolve(self, basis: f32) -> Option<f32> {
        match self.0 & Self::TAG_MASK {
            Self::TAG_POINTS => Some(self.value()),
            Self::TAG_PERCENT => Some(self.value() * basis / 100.0),
            _ => None,
        }
    }

    /// Resolves against `basis` (percent base) and `(container_w, container_h)` (query container
    /// content-box size, or small viewport fallback per CSS Containment 3 §6); `None` for `auto`.
    #[inline]
    pub fn resolve_with_container(
        self,
        basis: f32,
        container_w: f32,
        container_h: f32,
    ) -> Option<f32> {
        match self.0 & Self::TAG_MASK {
            Self::TAG_POINTS => Some(self.value()),
            Self::TAG_PERCENT => Some(self.value() * basis / 100.0),
            Self::TAG_EXT => match self.container_unit()? {
                ContainerUnit::Cqw | ContainerUnit::Cqi => Some(self.value() * container_w / 100.0),
                ContainerUnit::Cqh | ContainerUnit::Cqb => Some(self.value() * container_h / 100.0),
            },
            _ => None,
        }
    }
}

impl Default for Length {
    fn default() -> Self {
        Self::AUTO
    }
}

impl WordValue for Length {
    const BITS: u8 = 32;
    const KIND: FieldKind = FieldKind::Length;
    #[inline(always)]
    fn to_bits(self) -> u32 {
        self.0
    }
    #[inline(always)]
    fn from_bits(bits: u32) -> Self {
        Self::from_word(bits)
    }
}

impl OptWord for Length {
    const OPT_BITS: u8 = 32;
    const OPT_KIND: FieldKind = FieldKind::Length;
    const OPT_ENCODING: OptEncoding = OptEncoding::TagXor;

    #[inline(always)]
    fn opt_to_bits(v: Option<Self>) -> u32 {
        Self::opt_to_word(v)
    }

    #[inline(always)]
    fn opt_from_bits(bits: u32) -> Option<Self> {
        if bits & Self::TAG_MASK == 0 {
            None
        } else {
            Some(Self(bits ^ Self::TAG_MASK))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_and_opt_length_roundtrip() {
        for v in [0.0f32, 1.0, 16.0, 0.5, 1234.0, -8.0] {
            assert_eq!(Length::points(v).value(), v);
            assert_eq!(Length::percent(v).value(), v);
            assert!(Length::points(v).is_points());
            assert!(Length::percent(v).is_percent());

            let p = Length::points(v);
            let pb = Some(p).to_bits();
            assert_ne!(pb, 0);
            assert_eq!(<Option<Length> as WordValue>::from_bits(pb), Some(p));

            let pct = Length::percent(v);
            let pcb = Some(pct).to_bits();
            assert_ne!(pcb, 0);
            assert_eq!(<Option<Length> as WordValue>::from_bits(pcb), Some(pct));
        }
        let third = Length::percent(100.0 / 3.0).value();
        assert!((third - 100.0 / 3.0).abs() < 1e-4);
        assert!(Length::AUTO.is_auto());
        assert_eq!(Length::from_bits(0b11), Length::AUTO);
        assert_eq!(Length::percent(50.0).resolve(200.0), Some(100.0));
        assert_eq!(Length::AUTO.resolve(200.0), None);

        assert_eq!(<Option<Length> as WordValue>::to_bits(None), 0);
        assert_eq!(<Option<Length> as WordValue>::from_bits(0), None);
        assert_eq!(<Option<Length> as WordValue>::from_bits(0x1234_5600), None);
        assert_eq!(
            <Option<Length> as WordValue>::from_bits(Some(Length::AUTO).to_bits()),
            Some(Length::AUTO)
        );
        assert_eq!(
            <Option<Length> as WordValue>::from_bits(Some(Length::ZERO).to_bits()),
            Some(Length::ZERO)
        );
        // Raw invalid tag 0b11 normalizes to AUTO and never aliases None.
        assert_eq!(
            <Option<Length> as WordValue>::from_bits(Some(Length(0b11)).to_bits()),
            Some(Length::AUTO)
        );
        assert_eq!(Length::points(12.5).to_dimension(), nativeview_abi::Dimension::Points(12.5));
        assert_eq!(Length::percent(75.0).to_dimension(), nativeview_abi::Dimension::Percent(75.0));
        assert_eq!(Length::AUTO.to_dimension(), nativeview_abi::Dimension::Auto);
        assert_eq!(Length(0b11).to_dimension(), nativeview_abi::Dimension::Auto);
    }

    #[test]
    fn container_relative_units_roundtrip_and_resolve() {
        let cases = [
            (Length::cqw(50.0), ContainerUnit::Cqw, 50.0f32, 200.0f32),
            (Length::cqh(25.0), ContainerUnit::Cqh, 25.0f32, 50.0f32),
            (Length::cqi(10.0), ContainerUnit::Cqi, 10.0f32, 40.0f32),
            (Length::cqb(75.0), ContainerUnit::Cqb, 75.0f32, 150.0f32),
        ];
        for (len, unit, val, expected_px) in cases {
            assert_eq!(len.container_unit(), Some(unit));
            assert!(len.is_container_relative());
            assert!(!len.is_auto());
            assert!(!len.is_points());
            assert!(!len.is_percent());
            assert_eq!(len.value(), val);
            assert_eq!(Length::from_word(len.to_word()), len);
            // Option<Length> TagXor niche roundtrip.
            let opt_bits = Some(len).to_bits();
            assert_ne!(opt_bits, 0);
            assert_eq!(<Option<Length> as WordValue>::from_bits(opt_bits), Some(len));
            assert_eq!(
                len.to_dimension(),
                match unit {
                    ContainerUnit::Cqw => nativeview_abi::Dimension::Cqw(val),
                    ContainerUnit::Cqh => nativeview_abi::Dimension::Cqh(val),
                    ContainerUnit::Cqi => nativeview_abi::Dimension::Cqi(val),
                    ContainerUnit::Cqb => nativeview_abi::Dimension::Cqb(val),
                }
            );
            assert_eq!(len.resolve(100.0), None);
            assert_eq!(len.resolve_with_container(100.0, 400.0, 200.0), Some(expected_px));
        }
        // Invalid sub-tags under low tag `10` normalize to AUTO.
        assert_eq!(Length::from_word(0b1_0110), Length::AUTO);
        assert_eq!(Length::from_word(0b1_1110), Length::AUTO);
        assert_eq!(Length::cqw(f32::NAN).value(), 0.0);
        assert_eq!(Length::cqh(-0.0).value().to_bits(), 0.0f32.to_bits());
    }
}
