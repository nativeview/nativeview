//! Core geometric and color value types shared across NV crates (`ColorRgba`, `Dimension`,
//! `EdgeInsets`, `FlexDirection`, `FlexJustify`, `FlexAlign`).

use crate::table::ValueSetDesc;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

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
        let idx = bits as usize;
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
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
        let idx = bits as usize;
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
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
        let idx = bits as usize;
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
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

/// Precomputed sRGB-to-linear luminance lookup table for `0..=255` (WCAG 2.1 / IEC 61966-2-1),
/// eliminating `f32::powf(2.4)` calls from hot contrast checks.
const SRGB_LUM_LUT: [f32; 256] = [
    0.00000000e+00, 3.03526984e-04, 6.07053967e-04, 9.10580951e-04,
    1.21410793e-03, 1.51763492e-03, 1.82116190e-03, 2.12468888e-03,
    2.42821587e-03, 2.73174285e-03, 3.03526984e-03, 3.34653576e-03,
    3.67650732e-03, 4.02471702e-03, 4.39144204e-03, 4.77695348e-03,
    5.18151670e-03, 5.60539162e-03, 6.04883302e-03, 6.51209079e-03,
    6.99541019e-03, 7.49903204e-03, 8.02319299e-03, 8.56812562e-03,
    9.13405870e-03, 9.72121732e-03, 1.03298230e-02, 1.09600940e-02,
    1.16122452e-02, 1.22864884e-02, 1.29830323e-02, 1.37020830e-02,
    1.44438436e-02, 1.52085144e-02, 1.59962934e-02, 1.68073758e-02,
    1.76419545e-02, 1.85002201e-02, 1.93823610e-02, 2.02885631e-02,
    2.12190104e-02, 2.21738848e-02, 2.31533662e-02, 2.41576324e-02,
    2.51868596e-02, 2.62412219e-02, 2.73208916e-02, 2.84260395e-02,
    2.95568344e-02, 3.07134437e-02, 3.18960331e-02, 3.31047666e-02,
    3.43398068e-02, 3.56013149e-02, 3.68894504e-02, 3.82043716e-02,
    3.95462353e-02, 4.09151969e-02, 4.23114106e-02, 4.37350293e-02,
    4.51862044e-02, 4.66650863e-02, 4.81718242e-02, 4.97065660e-02,
    5.12694584e-02, 5.28606470e-02, 5.44802764e-02, 5.61284900e-02,
    5.78054302e-02, 5.95112382e-02, 6.12460542e-02, 6.30100177e-02,
    6.48032667e-02, 6.66259386e-02, 6.84781698e-02, 7.03600957e-02,
    7.22718507e-02, 7.42135684e-02, 7.61853815e-02, 7.81874218e-02,
    8.02198203e-02, 8.22827071e-02, 8.43762115e-02, 8.65004620e-02,
    8.86555863e-02, 9.08417112e-02, 9.30589628e-02, 9.53074666e-02,
    9.75873471e-02, 9.98987282e-02, 1.02241733e-01, 1.04616484e-01,
    1.07023103e-01, 1.09461711e-01, 1.11932428e-01, 1.14435374e-01,
    1.16970668e-01, 1.19538428e-01, 1.22138772e-01, 1.24771818e-01,
    1.27437680e-01, 1.30136477e-01, 1.32868322e-01, 1.35633330e-01,
    1.38431615e-01, 1.41263291e-01, 1.44128471e-01, 1.47027266e-01,
    1.49959790e-01, 1.52926152e-01, 1.55926464e-01, 1.58960835e-01,
    1.62029376e-01, 1.65132195e-01, 1.68269400e-01, 1.71441101e-01,
    1.74647404e-01, 1.77888416e-01, 1.81164244e-01, 1.84474995e-01,
    1.87820772e-01, 1.91201683e-01, 1.94617830e-01, 1.98069320e-01,
    2.01556254e-01, 2.05078736e-01, 2.08636870e-01, 2.12230757e-01,
    2.15860500e-01, 2.19526200e-01, 2.23227957e-01, 2.26965874e-01,
    2.30740049e-01, 2.34550582e-01, 2.38397574e-01, 2.42281122e-01,
    2.46201327e-01, 2.50158285e-01, 2.54152094e-01, 2.58182853e-01,
    2.62250658e-01, 2.66355605e-01, 2.70497791e-01, 2.74677312e-01,
    2.78894263e-01, 2.83148740e-01, 2.87440838e-01, 2.91770650e-01,
    2.96138271e-01, 3.00543794e-01, 3.04987314e-01, 3.09468923e-01,
    3.13988713e-01, 3.18546778e-01, 3.23143209e-01, 3.27778098e-01,
    3.32451536e-01, 3.37163615e-01, 3.41914425e-01, 3.46704056e-01,
    3.51532600e-01, 3.56400144e-01, 3.61306780e-01, 3.66252596e-01,
    3.71237680e-01, 3.76262123e-01, 3.81326011e-01, 3.86429434e-01,
    3.91572478e-01, 3.96755231e-01, 4.01977780e-01, 4.07240212e-01,
    4.12542613e-01, 4.17885071e-01, 4.23267670e-01, 4.28690497e-01,
    4.34153636e-01, 4.39657174e-01, 4.45201195e-01, 4.50785783e-01,
    4.56411023e-01, 4.62077000e-01, 4.67783796e-01, 4.73531496e-01,
    4.79320183e-01, 4.85149940e-01, 4.91020850e-01, 4.96932995e-01,
    5.02886458e-01, 5.08881321e-01, 5.14917665e-01, 5.20995573e-01,
    5.27115126e-01, 5.33276404e-01, 5.39479489e-01, 5.45724461e-01,
    5.52011402e-01, 5.58340390e-01, 5.64711506e-01, 5.71124829e-01,
    5.77580440e-01, 5.84078418e-01, 5.90618841e-01, 5.97201788e-01,
    6.03827339e-01, 6.10495571e-01, 6.17206562e-01, 6.23960392e-01,
    6.30757136e-01, 6.37596874e-01, 6.44479682e-01, 6.51405637e-01,
    6.58374817e-01, 6.65387298e-01, 6.72443157e-01, 6.79542470e-01,
    6.86685312e-01, 6.93871761e-01, 7.01101892e-01, 7.08375780e-01,
    7.15693501e-01, 7.23055129e-01, 7.30460740e-01, 7.37910409e-01,
    7.45404210e-01, 7.52942217e-01, 7.60524505e-01, 7.68151147e-01,
    7.75822218e-01, 7.83537792e-01, 7.91297940e-01, 7.99102738e-01,
    8.06952258e-01, 8.14846572e-01, 8.22785754e-01, 8.30769877e-01,
    8.38799012e-01, 8.46873232e-01, 8.54992608e-01, 8.63157213e-01,
    8.71367119e-01, 8.79622397e-01, 8.87923118e-01, 8.96269353e-01,
    9.04661174e-01, 9.13098652e-01, 9.21581856e-01, 9.30110858e-01,
    9.38685728e-01, 9.47306537e-01, 9.55973353e-01, 9.64686248e-01,
    9.73445290e-01, 9.82250550e-01, 9.91102097e-01, 1.00000000e+00,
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
