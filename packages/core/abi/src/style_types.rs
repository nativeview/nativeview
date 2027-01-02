//! Core geometric and color value types shared across NV crates (`ColorRgba`, `Dimension`,
//! `EdgeInsets`, `FlexDirection`, `FlexJustify`, `FlexAlign`, `StrokeCap`).

use crate::table::ValueSetDesc;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// How an open stroke and the dashes of a dashed stroke end.
///
/// Borders, vector pictures and Lottie animations share it. The values are `NV_STROKE_CAP_*`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi_macros::ReprEnum)]
pub enum StrokeCap {
    /// Ends flat at the end point (`butt`).
    Butt = 0,
    /// Adds a half circle of half the stroke width (`round`).
    Round = 1,
    /// Adds half a square of half the stroke width (`square`).
    Square = 2,
}

const _: () = {
    assert!(StrokeCap::Butt as u32 == crate::NV_STROKE_CAP_BUTT);
    assert!(StrokeCap::Round as u32 == crate::NV_STROKE_CAP_ROUND);
    assert!(StrokeCap::Square as u32 == crate::NV_STROKE_CAP_SQUARE);
};

impl StrokeCap {
    /// The name SVG (`stroke-linecap`) and Canvas 2D (`lineCap`) use.
    #[inline]
    #[must_use]
    pub const fn as_svg_attr(self) -> &'static str {
        match self {
            Self::Butt => "butt",
            Self::Round => "round",
            Self::Square => "square",
        }
    }
}

/// CSS dimension value used in layout specs and cross-crate style bridges.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum Dimension {
    /// Automatic intrinsic or constraint-derived size (`auto`).
    #[default]
    Auto,
    /// Absolute logical pixel/point length (`px`).
    Points(f32),
    /// Percentage of the parent container's corresponding axis (`%`).
    Percent(f32),
    /// Percentage of the query container's width (`1cqw` = 1%).
    Cqw(f32),
    /// Percentage of the query container's height (`1cqh` = 1%).
    Cqh(f32),
    /// Percentage of the query container's inline size (`1cqi` = 1%).
    Cqi(f32),
    /// Percentage of the query container's block size (`1cqb` = 1%).
    Cqb(f32),
    /// Percentage of the viewport width (`1vw` = 1%).
    Vw(f32),
    /// Percentage of the viewport height (`1vh` = 1%).
    Vh(f32),
    /// Percentage of the dynamic viewport height (`1dvh` = 1%).
    Dvh(f32),
    /// Percentage of the small viewport height (`1svh` = 1%).
    Svh(f32),
    /// Percentage of the large viewport height (`1lvh` = 1%).
    Lvh(f32),
    /// Percentage of `min(vw, vh)` (`1vmin` = 1%).
    Vmin(f32),
    /// Percentage of `max(vw, vh)` (`1vmax` = 1%).
    Vmax(f32),
    /// Intrinsic `min-content` sizing keyword.
    MinContent,
    /// Intrinsic `max-content` sizing keyword.
    MaxContent,
    /// Intrinsic `fit-content` (`0.0` = unconstrained, `> 0.0` = px limit).
    FitContent(f32),
    /// Keyed `calc()` expression slot (`u16` field/slot key into `Layout::calc_exprs`).
    Calc(u16),
}

/// Main-axis direction of a Flexbox container (CSS `flex-direction`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FlexDirection {
    /// Top-to-bottom column layout (`column`).
    #[default]
    Column = 0,
    /// Inline-start-to-end row layout (`row`).
    Row = 1,
    /// Bottom-to-top reversed column layout (`column-reverse`).
    ColumnReverse = 2,
    /// Inline-end-to-start reversed row layout (`row-reverse`).
    RowReverse = 3,
}

#[inline(always)]
const fn enum_from_word<T: Copy>(all: &[T], bits: u32) -> Option<T> {
    let idx = bits as usize;
    if idx < all.len() { Some(all[idx]) } else { None }
}

impl FlexDirection {
    /// Total number of [`FlexDirection`] variants.
    pub const COUNT: usize = 4;
    /// Minimum bit width required to pack a [`FlexDirection`] discriminant.
    pub const BITS: u8 = 2;
    /// Slice of all [`FlexDirection`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::Column,
        Self::Row,
        Self::ColumnReverse,
        Self::RowReverse,
    ];
    /// Named variants mirrored to hosts as `NV_FLEX_DIRECTION_<VARIANT>`.
    pub const VALUE_SET: ValueSetDesc = ValueSetDesc {
        name: "FlexDirection",
        flags: false,
        values: &[
            ("Column", 0),
            ("Row", 1),
            ("ColumnReverse", 2),
            ("RowReverse", 3),
        ],
    };

    /// Encodes this variant into its `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self as u32
    }

    /// Decodes a `u32` word back into a [`FlexDirection`], returning `None` if out of range.
    #[inline(always)]
    pub const fn try_from_word(bits: u32) -> Option<Self> {
        enum_from_word(Self::ALL, bits)
    }

    /// Encodes an optional [`FlexDirection`] into a 1-based `u32` word (`0` = `None`).
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            Some(x) => (x as u32) + 1,
        }
    }
}

/// Main-axis item distribution in Flexbox containers (CSS `justify-content`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FlexJustify {
    /// Pack items toward the main-axis start edge.
    #[default]
    FlexStart = 0,
    /// Center items along the main axis.
    Center = 1,
    /// Pack items toward the main-axis end edge.
    FlexEnd = 2,
    /// Distribute items evenly with first at start and last at end.
    SpaceBetween = 3,
    /// Distribute items with equal half-size outer spacing.
    SpaceAround = 4,
    /// Distribute items with equal spacing everywhere.
    SpaceEvenly = 5,
}

impl FlexJustify {
    /// Total number of [`FlexJustify`] variants.
    pub const COUNT: usize = 6;
    /// Minimum bit width required to pack a [`FlexJustify`] discriminant.
    pub const BITS: u8 = 3;
    /// Slice of all [`FlexJustify`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::FlexStart,
        Self::Center,
        Self::FlexEnd,
        Self::SpaceBetween,
        Self::SpaceAround,
        Self::SpaceEvenly,
    ];
    /// Named variants mirrored to hosts as `NV_JUSTIFY_CONTENT_<VARIANT>`.
    pub const VALUE_SET: ValueSetDesc = ValueSetDesc {
        name: "JustifyContent",
        flags: false,
        values: &[
            ("FlexStart", 0),
            ("Center", 1),
            ("FlexEnd", 2),
            ("SpaceBetween", 3),
            ("SpaceAround", 4),
            ("SpaceEvenly", 5),
        ],
    };

    /// Encodes this variant into its `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self as u32
    }

    /// Decodes a `u32` word back into a [`FlexJustify`], returning `None` if out of range.
    #[inline(always)]
    pub const fn try_from_word(bits: u32) -> Option<Self> {
        enum_from_word(Self::ALL, bits)
    }

    /// Encodes an optional [`FlexJustify`] into a 1-based `u32` word (`0` = `None`).
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            Some(x) => (x as u32) + 1,
        }
    }
}

/// Cross-axis item alignment in Flexbox containers (CSS `align-items`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FlexAlign {
    /// Stretch items to fill the cross axis.
    #[default]
    Stretch = 0,
    /// Align items to the cross-axis start edge.
    FlexStart = 1,
    /// Center items along the cross axis.
    Center = 2,
    /// Align items to the cross-axis end edge.
    FlexEnd = 3,
    /// Align items along their text baseline.
    Baseline = 4,
}

impl FlexAlign {
    /// Total number of [`FlexAlign`] variants.
    pub const COUNT: usize = 5;
    /// Minimum bit width required to pack a [`FlexAlign`] discriminant.
    pub const BITS: u8 = 3;
    /// Slice of all [`FlexAlign`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::Stretch,
        Self::FlexStart,
        Self::Center,
        Self::FlexEnd,
        Self::Baseline,
    ];
    /// Named variants mirrored to hosts as `NV_ALIGN_ITEMS_<VARIANT>`.
    pub const VALUE_SET: ValueSetDesc = ValueSetDesc {
        name: "AlignItems",
        flags: false,
        values: &[
            ("Stretch", 0),
            ("FlexStart", 1),
            ("Center", 2),
            ("FlexEnd", 3),
            ("Baseline", 4),
        ],
    };

    /// Encodes this variant into its `u32` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self as u32
    }

    /// Decodes a `u32` word back into a [`FlexAlign`], returning `None` if out of range.
    #[inline(always)]
    pub const fn try_from_word(bits: u32) -> Option<Self> {
        enum_from_word(Self::ALL, bits)
    }

    /// Encodes an optional [`FlexAlign`] into a 1-based `u32` word (`0` = `None`).
    #[inline(always)]
    pub const fn opt_to_word(v: Option<Self>) -> u32 {
        match v {
            None => 0,
            Some(x) => (x as u32) + 1,
        }
    }
}

/// Four-sided scalar edge insets in logical pixels (`top`, `right`, `bottom`, `left`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct EdgeInsets {
    /// Top edge inset.
    pub top: f32,
    /// Right edge inset.
    pub right: f32,
    /// Bottom edge inset.
    pub bottom: f32,
    /// Left edge inset.
    pub left: f32,
}

impl EdgeInsets {
    /// Constructs uniform insets with `v` on all four edges.
    pub const fn all(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    /// Constructs symmetric insets (`top = bottom = vertical`, `left = right = horizontal`).
    pub const fn symmetric(vertical: f32, horizontal: f32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }
}

/// Straight (non-premultiplied) 8-bit sRGBA color (`r`, `g`, `b`, `a`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ColorRgba {
    /// Red channel (`0..=255`).
    pub r: u8,
    /// Green channel (`0..=255`).
    pub g: u8,
    /// Blue channel (`0..=255`).
    pub b: u8,
    /// Alpha opacity channel (`0` = transparent, `255` = opaque).
    pub a: u8,
}

impl ColorRgba {
    /// Fully transparent black (`rgba(0, 0, 0, 0)`).
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    /// Opaque white (`rgb(255, 255, 255)`).
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    /// Opaque black (`rgb(0, 0, 0)`).
    pub const BLACK: Self = Self::rgb(0, 0, 0);

    /// Constructs an opaque sRGB color (`a = 255`).
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Constructs an sRGBA color with explicit alpha.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Returns a copy of this color with its alpha channel replaced by `a`.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Composites this straight-alpha color over the opaque `base` (`src-over`) and returns the
    /// resulting opaque color, e.g. to flatten a translucent background for alpha-less JPEG.
    ///
    /// ```
    /// use nativeview_abi::ColorRgba;
    /// assert_eq!(ColorRgba::TRANSPARENT.flatten_onto(ColorRgba::WHITE), ColorRgba::WHITE);
    /// assert_eq!(ColorRgba::rgba(0, 0, 0, 128).flatten_onto(ColorRgba::WHITE), ColorRgba::rgb(127, 127, 127));
    /// assert_eq!(ColorRgba::rgb(10, 20, 30).flatten_onto(ColorRgba::WHITE), ColorRgba::rgb(10, 20, 30));
    /// ```
    pub const fn flatten_onto(self, base: Self) -> Self {
        let a = self.a as u32;
        let inv = 255 - a;
        Self::rgb(
            ((self.r as u32 * a + base.r as u32 * inv + 127) / 255) as u8,
            ((self.g as u32 * a + base.g as u32 * inv + 127) / 255) as u8,
            ((self.b as u32 * a + base.b as u32 * inv + 127) / 255) as u8,
        )
    }

    /// Packs `[r, g, b, a]` into a little-endian `u32`.
    pub const fn to_u32(self) -> u32 {
        u32::from_le_bytes([self.r, self.g, self.b, self.a])
    }

    /// Unpacks a little-endian `u32` created by [`Self::to_u32`] back into a [`ColorRgba`].
    pub const fn from_u32(v: u32) -> Self {
        let [r, g, b, a] = v.to_le_bytes();
        Self { r, g, b, a }
    }

    /// Displays the opaque channels as a lowercase CSS hex color (`#rrggbb`), ignoring alpha.
    ///
    /// ```
    /// use nativeview_abi::ColorRgba;
    /// assert_eq!(ColorRgba::rgba(0x0a, 0xbc, 0xff, 0x40).hex_rgb().to_string(), "#0abcff");
    /// ```
    pub const fn hex_rgb(self) -> HexRgb {
        HexRgb(self)
    }

    /// Displays as lowercase CSS `#rrggbb` when opaque (`a == 255`) or `#rrggbbaa` otherwise.
    pub const fn hex_css(self) -> HexCss {
        HexCss(self)
    }
}

/// [`ColorRgba::hex_rgb`] display adapter: writes `#rrggbb` without allocating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HexRgb(pub ColorRgba);

impl core::fmt::Display for HexRgb {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let ColorRgba { r, g, b, .. } = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

/// [`ColorRgba::hex_css`] display adapter: writes `#rrggbb` when opaque else `#rrggbbaa`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HexCss(pub ColorRgba);

impl core::fmt::Display for HexCss {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let ColorRgba { r, g, b, a } = self.0;
        if a == 255 {
            write!(f, "#{r:02x}{g:02x}{b:02x}")
        } else {
            write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

/// Precomputed sRGB-to-linear luminance lookup table for `0..=255` (WCAG 2.1 / IEC 61966-2-1),
/// eliminating `f32::powf(2.4)` calls from hot contrast checks.
const SRGB_LUM_LUT: [f32; 256] = [
    0.00000000e+00, 3.035_27e-4, 6.070_54e-4, 9.105_81e-4,
    1.214_108e-3, 1.517_635e-3, 1.821_162e-3, 2.124_688_8e-3,
    2.428_216e-3, 2.731_742_8e-3, 3.035_27e-3, 3.346_535_8e-3,
    3.676_507_4e-3, 4.024_717e-3, 4.391_442e-3, 4.776_953_3e-3,
    5.181_516_5e-3, 5.605_391_7e-3, 6.048_833e-3, 6.512_090_6e-3,
    6.995_41e-3, 7.499_032e-3, 8.023_193e-3, 8.568_126e-3,
    9.134_059e-3, 9.721_218e-3, 1.032_982_3e-2, 1.096_009_4e-2,
    1.161_224_5e-2, 1.228_648_8e-2, 1.29830323e-02, 1.370_208_3e-2,
    1.444_384_4e-2, 1.520_851_4e-2, 1.599_629_4e-2, 1.680_737_5e-2,
    1.764_195_4e-2, 1.850_022e-2, 1.938_236_1e-2, 2.028_856_2e-2,
    2.121_901e-2, 2.217_388_5e-2, 2.315_336_7e-2, 2.415_763_2e-2,
    2.518_686e-2, 2.624_122_2e-2, 2.732_089_2e-2, 2.842_604e-2,
    2.955_683_5e-2, 3.071_344_5e-2, 3.189_603_2e-2, 3.310_476_6e-2,
    3.433_980_8e-2, 3.560_131_4e-2, 3.688_945e-2, 3.820_437_2e-2,
    3.954_623_6e-2, 4.091_52e-2, 4.231_141e-2, 4.373_503e-2,
    4.518_620_3e-2, 4.666_508_7e-2, 4.817_182_6e-2, 4.970_656_7e-2,
    5.126_945_7e-2, 5.286_064_7e-2, 5.448_027_7e-2, 5.612_849e-2,
    5.780_543e-2, 5.951_123_7e-2, 6.124_605_2e-2, 6.301_001_5e-2,
    6.480_326_5e-2, 6.662_594e-2, 6.847_817e-2, 7.036_009_4e-2,
    7.227_185e-2, 7.421_357e-2, 7.618_538e-2, 7.818_742e-2,
    8.021_982e-2, 8.228_271e-2, 8.437_621e-2, 8.650_046e-2,
    8.865_558e-2, 9.084_171e-2, 9.305_896_6e-2, 9.530_747e-2,
    9.758_735e-2, 9.989_872_6e-2, 1.022_417_3e-1, 1.04616484e-01,
    1.07023103e-01, 1.094_617_1e-1, 1.119_324_3e-1, 1.14435374e-01,
    1.16970668e-01, 1.195_384_3e-1, 1.221_387_7e-1, 1.247_718_2e-1,
    1.274_376_8e-1, 1.301_364_7e-1, 1.328_683_2e-1, 1.356_333_3e-1,
    1.384_316_1e-1, 1.412_632_9e-1, 1.441_284_7e-1, 1.470_272_7e-1,
    1.499_597_9e-1, 1.529_261_5e-1, 1.559_264_7e-1, 1.589_608_3e-1,
    1.620_293_7e-1, 1.651_322e-1, 1.682_694e-1, 1.714_411_1e-1,
    1.746_474e-1, 1.778_884_2e-1, 1.811_642_5e-1, 1.844_749_9e-1,
    1.878_207_8e-1, 1.912_016_9e-1, 1.946_178_2e-1, 1.980_693_2e-1,
    2.015_562_5e-1, 2.050_787_4e-1, 2.086_368_7e-1, 2.122_307_6e-1,
    2.158_605e-1, 2.195_262e-1, 2.232_279_6e-1, 2.269_658_7e-1,
    2.307_400_6e-1, 2.345_505_8e-1, 2.383_975_7e-1, 2.422_811_2e-1,
    2.462_013_2e-1, 2.501_582_8e-1, 2.541_521e-1, 2.581_828_5e-1,
    2.622_506_6e-1, 2.663_556e-1, 2.704_978e-1, 2.746_773e-1,
    2.788_942_8e-1, 2.831_487_4e-1, 2.874_408_4e-1, 2.917_706_4e-1,
    2.961_382_6e-1, 3.005_437_9e-1, 3.049_873e-1, 3.094_689_2e-1,
    3.139_887_2e-1, 3.185_467_7e-1, 3.231_432e-1, 3.277_781e-1,
    3.324_515_2e-1, 3.371_636_3e-1, 3.419_144_2e-1, 3.467_040_7e-1,
    3.515_326e-1, 3.564_001_3e-1, 3.613_068e-1, 3.662_526e-1,
    3.712_376_7e-1, 3.762_621_3e-1, 3.813_260_2e-1, 3.864_294_3e-1,
    3.915_724_8e-1, 3.967_552_2e-1, 4.019_777_8e-1, 4.072_402e-1,
    4.125_426e-1, 4.178_850_7e-1, 4.232_676_6e-1, 4.286_905e-1,
    4.341_536_5e-1, 4.396_571_8e-1, 4.452_012e-1, 4.507_858e-1,
    4.564_110_3e-1, 4.620_77e-1, 4.677_838e-1, 4.735_314_8e-1,
    4.793_201_7e-1, 4.851_499_5e-1, 4.910_208_6e-1, 4.969_329_8e-1,
    5.028_865e-1, 5.088_813_3e-1, 5.149_177e-1, 5.209_955_6e-1,
    5.271_151e-1, 5.332_764e-1, 5.394_795e-1, 5.457_244_5e-1,
    5.520_114_3e-1, 5.583_404e-1, 5.647_115e-1, 5.711_248_5e-1,
    5.775_804_5e-1, 5.840_784_3e-1, 5.906_188_5e-1, 5.972_017_6e-1,
    6.038_273_6e-1, 6.104_955_7e-1, 6.172_066e-1, 6.239_604e-1,
    6.307_571_5e-1, 6.375_968_5e-1, 6.444_797e-1, 6.514_056_3e-1,
    6.583_748_5e-1, 6.653_873e-1, 6.724_431_5e-1, 6.795_425e-1,
    6.866_853e-1, 6.938_717_4e-1, 7.011_019e-1, 7.083_757_5e-1,
    7.156_935e-1, 7.230_551e-1, 7.304_607_6e-1, 7.379_104e-1,
    7.454_042e-1, 7.529_422e-1, 7.605_245e-1, 7.681_511_6e-1,
    7.758_222e-1, 7.835_378e-1, 7.912_979e-1, 7.991_027e-1,
    8.069_522_4e-1, 8.148_466e-1, 8.227_857_4e-1, 8.307_699e-1,
    8.387_99e-1, 8.468_732e-1, 8.549_926e-1, 8.631_572e-1,
    8.713_671e-1, 8.796_224e-1, 8.879_231e-1, 8.962_694e-1,
    9.046_612e-1, 9.130_986_3e-1, 9.215_818_6e-1, 9.301_109e-1,
    9.386_857e-1, 9.473_065e-1, 9.559_733e-1, 9.646_863e-1,
    9.734_453e-1, 9.822_506e-1, 9.911_021e-1, 1.0,
];

#[inline]
const fn srgb_channel_lum(c: u8) -> f32 {
    SRGB_LUM_LUT[c as usize]
}

/// Relative luminance in `[0.0, 1.0]` per WCAG 2.1.
#[inline]
pub const fn wcag_relative_luminance(c: ColorRgba) -> f32 {
    0.2126 * srgb_channel_lum(c.r)
        + 0.7152 * srgb_channel_lum(c.g)
        + 0.0722 * srgb_channel_lum(c.b)
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
#[inline]
pub const fn wcag_contrast_ratio(a: ColorRgba, b: ColorRgba) -> f32 {
    let la = wcag_relative_luminance(a);
    let lb = wcag_relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luminance_table_matches_the_srgb_transfer_function() {
        for c in 0u8..=255 {
            let v = f32::from(c) / 255.0;
            let expected = if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            assert!((srgb_channel_lum(c) - expected).abs() < 1e-6, "SRGB_LUM_LUT[{c}] mismatch");
        }
    }

    #[test]
    fn contrast_ratio_spans_one_to_twenty_one_symmetrically() {
        let (black, white) = (ColorRgba::BLACK, ColorRgba::WHITE);
        assert!((wcag_contrast_ratio(black, white) - 21.0).abs() < 1e-3);
        assert_eq!(wcag_contrast_ratio(black, white), wcag_contrast_ratio(white, black));
        assert!((wcag_contrast_ratio(white, white) - 1.0).abs() < 1e-6);
        assert!(wcag_contrast_ratio(ColorRgba::rgb(170, 170, 170), white) < 4.5);
    }

    #[test]
    fn hex_rgb_ignores_alpha_and_pads_channels() {
        assert_eq!(ColorRgba::rgba(1, 0x2a, 0xff, 0).hex_rgb().to_string(), "#012aff");
    }
}
