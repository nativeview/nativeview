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

/// Viewport-relative CSS length unit (CSS Values and Units Level 4 §6.1.2).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewportUnit {
    /// 1% of the viewport width (`vw`).
    Vw = 5,
    /// 1% of the viewport height (`vh`).
    Vh = 6,
    /// 1% of the dynamic viewport height (`dvh`).
    Dvh = 7,
    /// 1% of the small viewport height (`svh`).
    Svh = 8,
    /// 1% of the large viewport height (`lvh`).
    Lvh = 9,
    /// 1% of `min(viewport width, viewport height)` (`vmin`).
    Vmin = 10,
    /// 1% of `max(viewport width, viewport height)` (`vmax`).
    Vmax = 11,
}

impl ViewportUnit {
    /// Returns the CSS unit suffix string (`"vw"`, `"vh"`, `"dvh"`, `"svh"`, `"lvh"`, `"vmin"`, `"vmax"`).
    #[inline(always)]
    pub const fn css_suffix(self) -> &'static str {
        match self {
            Self::Vw => "vw",
            Self::Vh => "vh",
            Self::Dvh => "dvh",
            Self::Svh => "svh",
            Self::Lvh => "lvh",
            Self::Vmin => "vmin",
            Self::Vmax => "vmax",
        }
    }

    /// Resolves `100` units against `(vw, vh, dvh, svh, lvh)` in logical pixels.
    #[inline(always)]
    pub const fn basis_px(self, vw: f32, vh: f32, dvh: f32, svh: f32, lvh: f32) -> f32 {
        match self {
            Self::Vw => vw,
            Self::Vh => vh,
            Self::Dvh => dvh,
            Self::Svh => svh,
            Self::Lvh => lvh,
            Self::Vmin => vw.min(vh),
            Self::Vmax => vw.max(vh),
        }
    }
}

/// CSS / Flexbox length packed in one word: `f32` bits with a 2-bit primary tag in the low
/// mantissa bits (`00` points, `01` percent, `10` extended, `11` `Option` niche).
///
/// Primary tag `10` uses 6-bit extended sub-tags (`bits 2..=5`, 16 slots): `0` `auto`,
/// `1..=4` `cqw`/`cqh`/`cqi`/`cqb`, `5..=11` `vw`/`vh`/`dvh`/`svh`/`lvh`/`vmin`/`vmax`,
/// `12` `min-content`, `13` `max-content`, `14` `fit-content` (`0.0` unconstrained, `>0.0` px
/// limit), `15` `calc()` (`u16` slot key in upper 16 bits). Keeping `Option<Length>`'s `TagXor`
/// niche and 1-word ABI unchanged; 17-bit float payload represents exact integers up to `131,072`.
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
    const EXT_VW: u32 = nativeview_abi::table::NV_LENGTH_EXT_VW;
    const EXT_VH: u32 = nativeview_abi::table::NV_LENGTH_EXT_VH;
    const EXT_DVH: u32 = nativeview_abi::table::NV_LENGTH_EXT_DVH;
    const EXT_SVH: u32 = nativeview_abi::table::NV_LENGTH_EXT_SVH;
    const EXT_LVH: u32 = nativeview_abi::table::NV_LENGTH_EXT_LVH;
    const EXT_VMIN: u32 = nativeview_abi::table::NV_LENGTH_EXT_VMIN;
    const EXT_VMAX: u32 = nativeview_abi::table::NV_LENGTH_EXT_VMAX;
    const EXT_MIN_CONTENT: u32 = nativeview_abi::table::NV_LENGTH_EXT_MIN_CONTENT;
    const EXT_MAX_CONTENT: u32 = nativeview_abi::table::NV_LENGTH_EXT_MAX_CONTENT;
    const EXT_FIT_CONTENT: u32 = nativeview_abi::table::NV_LENGTH_EXT_FIT_CONTENT;
    const EXT_CALC: u32 = nativeview_abi::table::NV_LENGTH_EXT_CALC;

    /// CSS `auto` length.
    pub const AUTO: Self = Self(Self::EXT_AUTO);
    /// Zero logical points (`0.0`).
    pub const ZERO: Self = Self(0);
    /// CSS `min-content` intrinsic sizing keyword.
    pub const MIN_CONTENT: Self = Self(Self::EXT_MIN_CONTENT);
    /// CSS `max-content` intrinsic sizing keyword.
    pub const MAX_CONTENT: Self = Self(Self::EXT_MAX_CONTENT);
    /// CSS unconstrained `fit-content` intrinsic sizing keyword.
    pub const FIT_CONTENT: Self = Self(Self::EXT_FIT_CONTENT);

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
        // Avoid exponent overflow into +/-Inf when adding 32 ulps near f32::MAX.
        if (bits & 0x7FFF_FFFF) >= 0x7F7F_FFE0 {
            return bits & !Self::EXT_MASK;
        }
        // Round to nearest multiple of 64 ulps (17-bit mantissa: exact integers <= 131,072).
        (bits.wrapping_add(32)) & !Self::EXT_MASK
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

    /// `vw(100.0)` is `100vw` (100% of viewport width).
    #[inline(always)]
    pub const fn vw(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_VW)
    }

    /// `vh(100.0)` is `100vh` (100% of viewport height).
    #[inline(always)]
    pub const fn vh(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_VH)
    }

    /// `dvh(100.0)` is `100dvh` (100% of dynamic viewport height).
    #[inline(always)]
    pub const fn dvh(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_DVH)
    }

    /// `svh(100.0)` is `100svh` (100% of small viewport height).
    #[inline(always)]
    pub const fn svh(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_SVH)
    }

    /// `lvh(100.0)` is `100lvh` (100% of large viewport height).
    #[inline(always)]
    pub const fn lvh(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_LVH)
    }

    /// `vmin(50.0)` is `50vmin` (50% of `min(vw, vh)`).
    #[inline(always)]
    pub const fn vmin(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_VMIN)
    }

    /// `vmax(50.0)` is `50vmax` (50% of `max(vw, vh)`).
    #[inline(always)]
    pub const fn vmax(v: f32) -> Self {
        Self(Self::quantize_ext(v) | Self::EXT_VMAX)
    }

    /// `fit-content` (`limit_px <= 0.0` or non-finite encodes unconstrained `fit-content`;
    /// `limit_px > 0.0` encodes `fit-content(<limit_px>px)`).
    #[inline(always)]
    pub const fn fit_content(limit_px: f32) -> Self {
        if !limit_px.is_finite() || limit_px <= 0.0 {
            Self::FIT_CONTENT
        } else {
            Self(Self::quantize_ext(limit_px) | Self::EXT_FIT_CONTENT)
        }
    }

    /// Keyed `calc()` expression slot (`u16` slot/field key into `Layout::calc_exprs`).
    #[inline(always)]
    pub const fn calc(slot: u16) -> Self {
        Self(((slot as u32) << 16) | Self::EXT_CALC)
    }

    /// Extracts the numeric magnitude (`0.0` for `auto`, `min-content`, `max-content`, `calc`,
    /// and reserved tag `0b11`).
    #[inline(always)]
    pub const fn value(self) -> f32 {
        match self.0 & Self::TAG_MASK {
            Self::TAG_POINTS | Self::TAG_PERCENT => f32::from_bits(self.0 & !Self::TAG_MASK),
            Self::TAG_EXT => match self.0 & Self::EXT_MASK {
                Self::EXT_AUTO
                | Self::EXT_MIN_CONTENT
                | Self::EXT_MAX_CONTENT
                | Self::EXT_CALC => 0.0,
                _ => f32::from_bits(self.0 & !Self::EXT_MASK),
            },
            _ => 0.0,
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

    /// Returns `true` if this length is `min-content`.
    #[inline(always)]
    pub const fn is_min_content(self) -> bool {
        self.0 & Self::EXT_MASK == Self::EXT_MIN_CONTENT
    }

    /// Returns `true` if this length is `max-content`.
    #[inline(always)]
    pub const fn is_max_content(self) -> bool {
        self.0 & Self::EXT_MASK == Self::EXT_MAX_CONTENT
    }

    /// Returns `true` if this length is `fit-content` (constrained or unconstrained).
    #[inline(always)]
    pub const fn is_fit_content(self) -> bool {
        self.0 & Self::EXT_MASK == Self::EXT_FIT_CONTENT
    }

    /// Returns `Some(px)` when this is `fit-content(<px>)` with a positive limit, else `None`.
    #[inline(always)]
    pub const fn fit_content_limit(self) -> Option<f32> {
        if self.is_fit_content() {
            let v = f32::from_bits(self.0 & !Self::EXT_MASK);
            if v.is_finite() && v > 0.0 {
                Some(v)
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Returns `true` if this length is a `calc()` slot reference.
    #[inline(always)]
    pub const fn is_calc(self) -> bool {
        self.0 & Self::EXT_MASK == Self::EXT_CALC
    }

    /// Returns the `u16` slot key when this length is a `calc()` reference.
    #[inline(always)]
    pub const fn calc_slot(self) -> Option<u16> {
        if self.is_calc() {
            Some((self.0 >> 16) as u16)
        } else {
            None
        }
    }

    /// Returns `true` if this length is an intrinsic sizing keyword (`min-content`/`max-content`/`fit-content`).
    #[inline(always)]
    pub const fn is_intrinsic_keyword(self) -> bool {
        matches!(
            self.0 & Self::EXT_MASK,
            Self::EXT_MIN_CONTENT | Self::EXT_MAX_CONTENT | Self::EXT_FIT_CONTENT
        )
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

    /// Returns the viewport unit if this length is viewport-relative (`vw`/`vh`/`dvh`/`svh`/`lvh`/`vmin`/`vmax`).
    #[inline(always)]
    pub const fn viewport_unit(self) -> Option<ViewportUnit> {
        match self.0 & Self::EXT_MASK {
            Self::EXT_VW => Some(ViewportUnit::Vw),
            Self::EXT_VH => Some(ViewportUnit::Vh),
            Self::EXT_DVH => Some(ViewportUnit::Dvh),
            Self::EXT_SVH => Some(ViewportUnit::Svh),
            Self::EXT_LVH => Some(ViewportUnit::Lvh),
            Self::EXT_VMIN => Some(ViewportUnit::Vmin),
            Self::EXT_VMAX => Some(ViewportUnit::Vmax),
            _ => None,
        }
    }

    /// Returns `true` if this length uses a viewport-relative unit.
    #[inline(always)]
    pub const fn is_viewport_relative(self) -> bool {
        self.viewport_unit().is_some()
    }

    /// Returns the raw packed `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }

    /// Decodes a raw `u32` word back into a [`Length`] (unused tag `11` normalizes to [`Self::AUTO`]).
    #[inline(always)]
    pub const fn from_word(bits: u32) -> Self {
        match bits & Self::TAG_MASK {
            Self::TAG_POINTS | Self::TAG_PERCENT => Self(bits),
            Self::TAG_EXT => match bits & Self::EXT_MASK {
                Self::EXT_AUTO => Self::AUTO,
                Self::EXT_MIN_CONTENT => Self::MIN_CONTENT,
                Self::EXT_MAX_CONTENT => Self::MAX_CONTENT,
                Self::EXT_CALC => Self((bits & 0xFFFF_0000) | Self::EXT_CALC),
                _ => Self(bits),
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
        match self.0 & Self::TAG_MASK {
            Self::TAG_POINTS => nativeview_abi::Dimension::Points(self.value()),
            Self::TAG_PERCENT => nativeview_abi::Dimension::Percent(self.value()),
            Self::TAG_EXT => match self.0 & Self::EXT_MASK {
                Self::EXT_CQW => nativeview_abi::Dimension::Cqw(self.value()),
                Self::EXT_CQH => nativeview_abi::Dimension::Cqh(self.value()),
                Self::EXT_CQI => nativeview_abi::Dimension::Cqi(self.value()),
                Self::EXT_CQB => nativeview_abi::Dimension::Cqb(self.value()),
                Self::EXT_VW => nativeview_abi::Dimension::Vw(self.value()),
                Self::EXT_VH => nativeview_abi::Dimension::Vh(self.value()),
                Self::EXT_DVH => nativeview_abi::Dimension::Dvh(self.value()),
                Self::EXT_SVH => nativeview_abi::Dimension::Svh(self.value()),
                Self::EXT_LVH => nativeview_abi::Dimension::Lvh(self.value()),
                Self::EXT_VMIN => nativeview_abi::Dimension::Vmin(self.value()),
                Self::EXT_VMAX => nativeview_abi::Dimension::Vmax(self.value()),
                Self::EXT_MIN_CONTENT => nativeview_abi::Dimension::MinContent,
                Self::EXT_MAX_CONTENT => nativeview_abi::Dimension::MaxContent,
                Self::EXT_FIT_CONTENT => nativeview_abi::Dimension::FitContent(self.value()),
                Self::EXT_CALC => nativeview_abi::Dimension::Calc((self.0 >> 16) as u16),
                _ => nativeview_abi::Dimension::Auto,
            },
            _ => nativeview_abi::Dimension::Auto,
        }
    }

    /// Resolves against `basis` (percent base); `None` for `auto`, relative, keyword, or `calc` units.
    #[inline]
    pub fn resolve(self, basis: f32) -> Option<f32> {
        match self.0 & Self::TAG_MASK {
            Self::TAG_POINTS => Some(self.value()),
            Self::TAG_PERCENT => Some(self.value() * basis / 100.0),
            _ => None,
        }
    }

    /// Resolves against `basis` (percent base) and `(container_w, container_h)` (query container
    /// content-box size, or small viewport fallback per CSS Containment 3 §6); `None` for `auto`,
    /// viewport units (see [`Self::resolve_viewport`]), keywords, and `calc`.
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

    /// Resolves a viewport-relative length against `(vw, vh, dvh, svh, lvh)` in logical pixels.
    #[inline]
    pub fn resolve_viewport(self, vw: f32, vh: f32, dvh: f32, svh: f32, lvh: f32) -> Option<f32> {
        let unit = self.viewport_unit()?;
        Some(self.value() * unit.basis_px(vw, vh, dvh, svh, lvh) / 100.0)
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
