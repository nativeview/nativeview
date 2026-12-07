//! Wide-gamut & HDR color primitives ([`ColorSpace`], [`WideColor`], [`f32_to_f16`],
//! [`f16_to_f32`]) implementing CSS Color 4 chromaticity conversions (`sRGB`, `Display P3`,
//! `Rec.2020`, `Linear sRGB`, `Linear Display P3`), OKLab/OKLCH perceptual sRGB gamut mapping,
//! extended dynamic range (EDR) HDR headroom scaling & C¹ smooth-shoulder tone mapping, CSS
//! Color 4 serialization, and exact IEEE 754 binary16 (`RGBA16F`) packing with zero heap
//! allocations.

mod f16;

use core::fmt;

use nativeview_abi::ColorRgba;

pub use f16::{f16_to_f32, f32_to_f16};

/// Supported color spaces for [`WideColor`] and HDR render targets.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorSpace {
    /// Standard IEC 61966-2-1 gamma-encoded sRGB.
    #[default]
    Srgb = 0,
    /// Apple / W3C Display P3 (D65 white point, sRGB transfer curve, ~25% wider gamut than sRGB).
    DisplayP3 = 1,
    /// ITU-R BT.2020 wide-gamut color space (D65 white point, BT.2020 transfer curve).
    Rec2020 = 2,
    /// Extended linear-light sRGB (`RGBA16F` / scRGB HDR compositing space).
    LinearSrgb = 3,
    /// Extended linear-light Display P3.
    LinearDisplayP3 = 4,
}

impl ColorSpace {
    /// Decodes a raw discriminant byte into a [`ColorSpace`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Srgb),
            1 => Some(Self::DisplayP3),
            2 => Some(Self::Rec2020),
            3 => Some(Self::LinearSrgb),
            4 => Some(Self::LinearDisplayP3),
            _ => None,
        }
    }

    /// CSS Color 4 predefined space identifier used inside `color(<space> r g b / a)`.
    #[inline]
    pub const fn css_name(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::DisplayP3 => "display-p3",
            Self::Rec2020 => "rec2020",
            Self::LinearSrgb => "srgb-linear",
            Self::LinearDisplayP3 => "display-p3-linear",
        }
    }
}

/// Extended-range floating-point RGBA color tagged with its [`ColorSpace`].
///
/// Channel values in SDR are typically `[0.0, 1.0]`, while HDR / EDR highlights may exceed `1.0`
/// (e.g. `2.0` for 2× SDR white headroom on XDR / HDR10 displays) and out-of-gamut linear values
/// may be negative until gamut-mapped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WideColor {
    /// Red channel (finite; may exceed `1.0` in HDR/EDR).
    pub r: f32,
    /// Green channel (finite; may exceed `1.0` in HDR/EDR).
    pub g: f32,
    /// Blue channel (finite; may exceed `1.0` in HDR/EDR).
    pub b: f32,
    /// Straight alpha channel clamped to `[0.0, 1.0]`.
    pub a: f32,
    /// Source color space of `(r, g, b)`.
    pub space: ColorSpace,
}

impl Default for WideColor {
    #[inline]
    fn default() -> Self {
        Self::TRANSPARENT
    }
}

#[inline]
fn clean_f32(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn srgb_to_linear_f64(c: f64) -> f64 {
    let sign = if c < 0.0 { -1.0 } else { 1.0 };
    let a = c.abs();
    if a <= 0.04045 {
        c / 12.92
    } else {
        sign * ((a + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb_f64(c: f64) -> f64 {
    let sign = if c < 0.0 { -1.0 } else { 1.0 };
    let a = c.abs();
    if a <= 0.0031308 {
        12.92 * c
    } else {
        sign * (1.055 * a.powf(1.0 / 2.4) - 0.055)
    }
}

#[inline]
fn rec2020_to_linear_f64(c: f64) -> f64 {
    const ALPHA: f64 = 1.099_296_826_809_44;
    const BETA: f64 = 0.018_053_968_510_807;
    let sign = if c < 0.0 { -1.0 } else { 1.0 };
    let a = c.abs();
    if a < 4.5 * BETA {
        c / 4.5
    } else {
        sign * ((a + ALPHA - 1.0) / ALPHA).powf(1.0 / 0.45)
    }
}

#[inline]
fn linear_to_rec2020_f64(c: f64) -> f64 {
    const ALPHA: f64 = 1.099_296_826_809_44;
    const BETA: f64 = 0.018_053_968_510_807;
    let sign = if c < 0.0 { -1.0 } else { 1.0 };
    let a = c.abs();
    if a < BETA {
        4.5 * c
    } else {
        sign * (ALPHA * a.powf(0.45) - (ALPHA - 1.0))
    }
}

#[inline]
fn mat3_mul(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

// Exact CSS Color 4 D65 matrices.
const LIN_SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.412_390_799_265_959_5, 0.357_584_339_383_878, 0.180_480_788_401_834_3],
    [0.212_639_005_871_510_36, 0.715_168_678_767_756, 0.072_192_315_360_733_71],
    [0.019_330_818_715_591_85, 0.119_194_779_794_625_99, 0.950_532_152_249_660_7],
];
const XYZ_TO_LIN_SRGB: [[f64; 3]; 3] = [
    [3.240_969_941_904_521_3, -1.537_383_177_570_093_5, -0.498_610_760_293_003_3],
    [-0.969_243_636_280_879_8, 1.875_967_501_507_720_6, 0.041_555_057_407_175_61],
    [0.055_630_079_696_993_61, -0.203_976_958_888_976_57, 1.056_971_514_242_878_6],
];
const LIN_P3_TO_XYZ: [[f64; 3]; 3] = [
    [0.486_570_948_648_216_2, 0.265_667_693_169_093_06, 0.198_217_285_234_362_5],
    [0.228_974_564_069_748_8, 0.691_738_521_836_506_4, 0.079_286_914_093_745],
    [0.0, 0.045_113_381_858_902_64, 1.043_944_368_900_976],
];
const XYZ_TO_LIN_P3: [[f64; 3]; 3] = [
    [2.493_496_911_941_425, -0.931_383_617_919_123_9, -0.402_710_784_450_716_84],
    [-0.829_488_969_561_574_7, 1.762_664_060_318_346_3, 0.023_624_685_841_943_577],
    [0.035_845_830_243_784_47, -0.076_172_389_268_041_82, 0.956_884_524_007_687_2],
];
const LIN_REC2020_TO_XYZ: [[f64; 3]; 3] = [
    [0.636_958_048_301_291_4, 0.144_616_903_586_208_32, 0.168_880_975_164_172_1],
    [0.262_700_212_011_267_1, 0.677_998_071_518_870_8, 0.059_301_716_469_861_96],
    [0.0, 0.028_072_693_049_087_428, 1.060_985_057_710_791],
];
const XYZ_TO_LIN_REC2020: [[f64; 3]; 3] = [
    [1.716_651_187_971_267_4, -0.355_670_783_776_392_33, -0.253_366_281_373_659_74],
    [-0.666_684_351_832_489_2, 1.616_481_236_634_939_5, 0.015_768_545_813_911_13],
    [0.017_639_857_445_310_783, -0.042_770_613_257_808_524, 0.942_103_121_235_473_8],
];

// Björn Ottosson OKLab <-> Linear sRGB matrices.
#[inline]
fn lin_srgb_to_oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

#[inline]
fn oklab_to_lin_srgb([l_big, a, b]: [f64; 3]) -> [f64; 3] {
    let l_ = l_big + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l_big - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l_big - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
    ]
}

#[inline]
fn in_unit_gamut([r, g, b]: [f64; 3]) -> bool {
    const EPS: f64 = 1e-6;
    (-EPS..=1.0 + EPS).contains(&r)
        && (-EPS..=1.0 + EPS).contains(&g)
        && (-EPS..=1.0 + EPS).contains(&b)
}

impl WideColor {
    /// Transparent black in sRGB.
    pub const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
        space: ColorSpace::Srgb,
    };

    /// Creates a sanitized [`WideColor`] in `space`.
    #[inline]
    pub fn new(r: f32, g: f32, b: f32, a: f32, space: ColorSpace) -> Self {
        Self {
            r: clean_f32(r),
            g: clean_f32(g),
            b: clean_f32(b),
            a: clean_f32(a).clamp(0.0, 1.0),
            space,
        }
    }

    /// Returns a sanitized copy with finite channels and `a` clamped to `[0.0, 1.0]`.
    #[inline]
    pub fn sanitized(self) -> Self {
        Self::new(self.r, self.g, self.b, self.a, self.space)
    }

    /// Creates an opaque Display P3 color (`a = 1.0`).
    #[inline]
    pub fn display_p3(r: f32, g: f32, b: f32) -> Self {
        Self::new(r, g, b, 1.0, ColorSpace::DisplayP3)
    }

    /// Creates a Display P3 color with explicit alpha.
    #[inline]
    pub fn display_p3_alpha(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::new(r, g, b, a, ColorSpace::DisplayP3)
    }

    /// Creates an extended linear-sRGB HDR color (e.g. `headroom > 1.0` for specular highlights).
    #[inline]
    pub fn hdr_linear_srgb(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::new(r, g, b, a, ColorSpace::LinearSrgb)
    }

    /// Creates a Rec.2020 color with explicit alpha.
    #[inline]
    pub fn rec2020(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::new(r, g, b, a, ColorSpace::Rec2020)
    }

    /// Promotes an 8-bit sRGB [`ColorRgba`] into a [`WideColor`].
    #[inline]
    pub fn from_srgb_u8(c: ColorRgba) -> Self {
        Self::new(
            f32::from(c.r) / 255.0,
            f32::from(c.g) / 255.0,
            f32::from(c.b) / 255.0,
            f32::from(c.a) / 255.0,
            ColorSpace::Srgb,
        )
    }

    /// Returns a copy scaled in linear light by HDR headroom `multiplier` (`>= 0.0`) in
    /// [`ColorSpace::LinearSrgb`] (preserving chromaticity for Apple XDR / Windows HDR EDR).
    #[inline]
    pub fn with_hdr_headroom(self, multiplier: f32) -> Self {
        let lin = self.to_space(ColorSpace::LinearSrgb);
        let m = if multiplier.is_finite() && multiplier >= 0.0 {
            multiplier
        } else {
            1.0
        };
        Self::new(lin.r * m, lin.g * m, lin.b * m, lin.a, ColorSpace::LinearSrgb)
    }

    /// Converts sanitized `(r, g, b)` to CIE XYZ (D65) in `f64`.
    #[inline]
    pub fn to_xyz_d65(self) -> [f64; 3] {
        let [r, g, b] = [
            f64::from(clean_f32(self.r)),
            f64::from(clean_f32(self.g)),
            f64::from(clean_f32(self.b)),
        ];
        match self.space {
            ColorSpace::Srgb => mat3_mul(
                LIN_SRGB_TO_XYZ,
                [srgb_to_linear_f64(r), srgb_to_linear_f64(g), srgb_to_linear_f64(b)],
            ),
            ColorSpace::DisplayP3 => mat3_mul(
                LIN_P3_TO_XYZ,
                [srgb_to_linear_f64(r), srgb_to_linear_f64(g), srgb_to_linear_f64(b)],
            ),
            ColorSpace::Rec2020 => mat3_mul(
                LIN_REC2020_TO_XYZ,
                [rec2020_to_linear_f64(r), rec2020_to_linear_f64(g), rec2020_to_linear_f64(b)],
            ),
            ColorSpace::LinearSrgb => mat3_mul(LIN_SRGB_TO_XYZ, [r, g, b]),
            ColorSpace::LinearDisplayP3 => mat3_mul(LIN_P3_TO_XYZ, [r, g, b]),
        }
    }

    /// Converts this color into `target` color space using exact CSS Color 4 D65 matrices.
    #[inline]
    pub fn to_space(self, target: ColorSpace) -> Self {
        let s = self.sanitized();
        if s.space == target {
            return s;
        }
        let xyz = s.to_xyz_d65();
        let [r, g, b] = match target {
            ColorSpace::Srgb => {
                let lin = mat3_mul(XYZ_TO_LIN_SRGB, xyz);
                [
                    linear_to_srgb_f64(lin[0]),
                    linear_to_srgb_f64(lin[1]),
                    linear_to_srgb_f64(lin[2]),
                ]
            }
            ColorSpace::DisplayP3 => {
                let lin = mat3_mul(XYZ_TO_LIN_P3, xyz);
                [
                    linear_to_srgb_f64(lin[0]),
                    linear_to_srgb_f64(lin[1]),
                    linear_to_srgb_f64(lin[2]),
                ]
            }
            ColorSpace::Rec2020 => {
                let lin = mat3_mul(XYZ_TO_LIN_REC2020, xyz);
                [
                    linear_to_rec2020_f64(lin[0]),
                    linear_to_rec2020_f64(lin[1]),
                    linear_to_rec2020_f64(lin[2]),
                ]
            }
            ColorSpace::LinearSrgb => mat3_mul(XYZ_TO_LIN_SRGB, xyz),
            ColorSpace::LinearDisplayP3 => mat3_mul(XYZ_TO_LIN_P3, xyz),
        };
        Self::new(r as f32, g as f32, b as f32, s.a, target)
    }

    /// Applies a `C¹`-continuous hue-preserving max-channel Reinhard highlight shoulder in
    /// [`ColorSpace::LinearSrgb`]: exact identity for SDR channels `<= 0.8`, smoothly compressing
    /// highlights into `[0.8, 1.0)` with zero discontinuity at `1.0` and guaranteeing
    /// `0.0 <= r, g, b <= 1.0` even for saturated HDR primaries.
    pub fn reinhard_tonemap_sdr(self) -> Self {
        const KNEE: f64 = 0.8;
        const HEAD: f64 = 1.0 - KNEE;
        let lin = self.to_space(ColorSpace::LinearSrgb);
        let r = f64::from(lin.r).max(0.0);
        let g = f64::from(lin.g).max(0.0);
        let b = f64::from(lin.b).max(0.0);
        let max_c = r.max(g).max(b);
        if max_c <= KNEE {
            return Self::new(r as f32, g as f32, b as f32, lin.a, ColorSpace::LinearSrgb);
        }
        let excess = max_c - KNEE;
        let compressed = KNEE + HEAD * (excess / (excess + HEAD));
        let scale = compressed / max_c;
        Self::new(
            (r * scale) as f32,
            (g * scale) as f32,
            (b * scale) as f32,
            lin.a,
            ColorSpace::LinearSrgb,
        )
    }

    /// Maps this color perceptually into 8-bit sRGB [`ColorRgba`] by preserving OKLCH lightness
    /// and hue while binary-searching maximum in-gamut chroma (CSS Color 4 §13.2).
    pub fn to_srgb_gamut_mapped(self) -> ColorRgba {
        let lin = self.to_space(ColorSpace::LinearSrgb);
        let rgb = [f64::from(lin.r), f64::from(lin.g), f64::from(lin.b)];
        let mapped_lin = if in_unit_gamut(rgb) {
            rgb
        } else {
            let [l, a, b] = lin_srgb_to_oklab(rgb);
            if l <= 0.0 {
                [0.0, 0.0, 0.0]
            } else if l >= 1.0 {
                [1.0, 1.0, 1.0]
            } else {
                let mut lo = 0.0_f64;
                let mut hi = 1.0_f64;
                let mut best = oklab_to_lin_srgb([l, 0.0, 0.0]);
                for _ in 0..18 {
                    let mid = 0.5 * (lo + hi);
                    let cand = oklab_to_lin_srgb([l, a * mid, b * mid]);
                    if in_unit_gamut(cand) {
                        lo = mid;
                        best = cand;
                    } else {
                        hi = mid;
                    }
                }
                best
            }
        };
        let to_u8 = |v: f64| -> u8 {
            (linear_to_srgb_f64(v.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8
        };
        ColorRgba::rgba(
            to_u8(mapped_lin[0]),
            to_u8(mapped_lin[1]),
            to_u8(mapped_lin[2]),
            (lin.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }

    /// Packs this color into four IEEE 754 binary16 half-floats `[r, g, b, a]` in an explicit
    /// `target` [`ColorSpace`].
    #[inline]
    pub fn to_rgba16f_in(self, target: ColorSpace) -> [u16; 4] {
        let c = self.to_space(target);
        [
            f32_to_f16(c.r),
            f32_to_f16(c.g),
            f32_to_f16(c.b),
            f32_to_f16(c.a),
        ]
    }

    /// Packs this color canonically in [`ColorSpace::LinearSrgb`] (`scRGB` `RGBA16F`) into four
    /// IEEE 754 binary16 half-floats `[r, g, b, a]`.
    #[inline]
    pub fn to_rgba16f(self) -> [u16; 4] {
        self.to_rgba16f_in(ColorSpace::LinearSrgb)
    }

    /// Packs this color in [`ColorSpace::LinearDisplayP3`] into four IEEE 754 binary16
    /// half-floats `[r, g, b, a]` for native Apple/Metal Display P3 HDR surfaces.
    #[inline]
    pub fn to_linear_p3_rgba16f(self) -> [u16; 4] {
        self.to_rgba16f_in(ColorSpace::LinearDisplayP3)
    }

    /// Unpacks four IEEE 754 binary16 half-floats `[r, g, b, a]` into a [`WideColor`].
    #[inline]
    pub fn from_rgba16f(bits: [u16; 4], space: ColorSpace) -> Self {
        Self::new(
            f16_to_f32(bits[0]),
            f16_to_f32(bits[1]),
            f16_to_f32(bits[2]),
            f16_to_f32(bits[3]),
            space,
        )
    }

    /// Writes a sanitized CSS Color 4 `color(<space> r g b / a)` literal into `out` with zero
    /// intermediate allocations.
    pub fn write_css(self, out: &mut impl fmt::Write) -> fmt::Result {
        let s = self.sanitized();
        if (s.a - 1.0).abs() < 1e-4 {
            write!(
                out,
                "color({} {:.5} {:.5} {:.5})",
                s.space.css_name(),
                s.r,
                s.g,
                s.b
            )
        } else {
            write!(
                out,
                "color({} {:.5} {:.5} {:.5} / {:.4})",
                s.space.css_name(),
                s.r,
                s.g,
                s.b,
                s.a
            )
        }
    }

    /// Formats a sanitized CSS Color 4 `color(<space> r g b / a)` string.
    pub fn to_css_string(self) -> String {
        let mut out = String::with_capacity(48);
        let _ = self.write_css(&mut out);
        out
    }
}

impl fmt::Display for WideColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_css(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_display_p3_rec2020_conversions_gamut_map_and_sanitization() {
        let srgb = WideColor::from_srgb_u8(ColorRgba::rgb(220, 60, 40));
        let p3 = srgb.to_space(ColorSpace::DisplayP3);
        let back = p3.to_space(ColorSpace::Srgb);
        assert!((back.r - srgb.r).abs() < 1e-4);
        assert!((back.g - srgb.g).abs() < 1e-4);
        assert!((back.b - srgb.b).abs() < 1e-4);

        let rec = srgb.to_space(ColorSpace::Rec2020);
        let back_rec = rec.to_space(ColorSpace::Srgb);
        assert!((back_rec.r - srgb.r).abs() < 1e-4);
        assert!((back_rec.g - srgb.g).abs() < 1e-4);
        assert!((back_rec.b - srgb.b).abs() < 1e-4);

        // Vivid Display P3 & Rec.2020 primaries + HDR + negative values gamut-map cleanly.
        let p3_red = WideColor::display_p3(1.0, 0.0, 0.0);
        let lin_srgb = p3_red.to_space(ColorSpace::LinearSrgb);
        assert!(lin_srgb.r > 1.0 && lin_srgb.g < 0.0);
        let mapped = p3_red.to_srgb_gamut_mapped();
        assert!(mapped.r >= 230 && mapped.g < 80 && mapped.b < 80 && mapped.a == 255);
        assert!(p3_red.to_css_string().starts_with("color(display-p3 1.00000"));

        let rec_green = WideColor::rec2020(0.0, 1.0, 0.0, 1.0).to_srgb_gamut_mapped();
        assert!(rec_green.g >= 200 && rec_green.a == 255);
        let neg_mapped = WideColor::hdr_linear_srgb(-0.5, -0.2, -0.1, 1.0).to_srgb_gamut_mapped();
        assert_eq!(neg_mapped, ColorRgba::rgba(0, 0, 0, 255));
        let hdr_white = WideColor::hdr_linear_srgb(3.0, 3.0, 3.0, 0.5).to_srgb_gamut_mapped();
        assert_eq!(hdr_white, ColorRgba::rgba(255, 255, 255, 128));

        // Direct struct mutation with NaN/Inf is sanitized by to_space & to_css_string.
        let mut dirty = WideColor::display_p3(1.0, 0.5, 0.2);
        dirty.r = f32::NAN;
        dirty.a = f32::INFINITY;
        let same = dirty.to_space(ColorSpace::DisplayP3);
        assert_eq!(same.r, 0.0);
        assert_eq!(same.a, 0.0);
        assert!(!dirty.to_css_string().contains("NaN") && !dirty.to_css_string().contains("inf"));
    }

    #[test]
    fn hdr_tonemap_is_c1_continuous_and_bounds_all_saturated_primaries_and_rgba16f_is_unambiguous() {
        // C1 continuity across 1.0 (no brightness cliff!).
        let at_1 = WideColor::hdr_linear_srgb(1.0, 1.0, 1.0, 1.0).reinhard_tonemap_sdr();
        let above_1 = WideColor::hdr_linear_srgb(1.0001, 1.0001, 1.0001, 1.0).reinhard_tonemap_sdr();
        assert!((above_1.r - at_1.r).abs() < 1e-4, "cliff at 1.0: at_1={} above_1={}", at_1.r, above_1.r);
        assert!(above_1.r >= at_1.r, "must be monotonic");

        // Saturated HDR blue, HDR red, and P3 red at 2x headroom MUST all satisfy max(r,g,b) <= 1.0!
        for sample in [
            WideColor::hdr_linear_srgb(0.0, 0.0, 2.0, 1.0),
            WideColor::hdr_linear_srgb(10.0, 0.0, 0.0, 1.0),
            WideColor::display_p3(1.0, 0.0, 0.0).with_hdr_headroom(2.0),
            WideColor::hdr_linear_srgb(-0.25, 0.5, 0.25, 1.0),
        ] {
            let sdr = sample.reinhard_tonemap_sdr();
            assert!(
                sdr.r >= 0.0 && sdr.r <= 1.0 && sdr.g >= 0.0 && sdr.g <= 1.0 && sdr.b >= 0.0 && sdr.b <= 1.0,
                "out of [0,1]: sample={sample:?} -> sdr={sdr:?}"
            );
        }

        // to_rgba16f() ALWAYS packs canonically in LinearSrgb even when source is LinearDisplayP3!
        let lin_p3 = WideColor::new(1.0, 0.0, 0.0, 1.0, ColorSpace::LinearDisplayP3);
        let packed_srgb = lin_p3.to_rgba16f();
        let unpacked_srgb = WideColor::from_rgba16f(packed_srgb, ColorSpace::LinearSrgb);
        let expected_lin_srgb = lin_p3.to_space(ColorSpace::LinearSrgb);
        assert!((unpacked_srgb.r - expected_lin_srgb.r).abs() < 1e-2);
        assert!((unpacked_srgb.g - expected_lin_srgb.g).abs() < 1e-2);

        // Explicit LinearDisplayP3 packing preserves Display P3 primaries verbatim.
        let packed_p3 = lin_p3.to_linear_p3_rgba16f();
        let unpacked_p3 = WideColor::from_rgba16f(packed_p3, ColorSpace::LinearDisplayP3);
        assert!((unpacked_p3.r - 1.0).abs() < 1e-3 && unpacked_p3.g.abs() < 1e-3);
    }
}
