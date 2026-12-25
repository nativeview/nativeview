//! Shared builder vocabulary types: easing curves, bezier paths, stroke/fill/trim/gradient/matte
//! enums, dash items, and transform track bundles.

use crate::builder::FlatAssetWriter;
use crate::policy::{
    LOTTIE_DASH_GAP, LOTTIE_DASH_LENGTH, LOTTIE_GRADIENT_LINEAR, LOTTIE_GRADIENT_RADIAL,
    LOTTIE_MATTE_ALPHA, LOTTIE_MATTE_ALPHA_INVERTED, LOTTIE_MATTE_LUMA,
    LOTTIE_MATTE_LUMA_INVERTED, LOTTIE_MATTE_NONE, LOTTIE_NONE_INDEX,
};

/// Cubic-bezier easing curve (`(ox, oy)` out-tangent, `(ix, iy)` in-tangent) or hold step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Easing {
    /// Out-tangent X (`0.0..=1.0`).
    pub ox: f32,
    /// Out-tangent Y.
    pub oy: f32,
    /// In-tangent X (`0.0..=1.0`).
    pub ix: f32,
    /// In-tangent Y.
    pub iy: f32,
    /// Step-hold keyframe (no interpolation until next keyframe).
    pub hold: bool,
}

impl Default for Easing {
    #[inline]
    fn default() -> Self {
        Self::LINEAR
    }
}

impl Easing {
    /// Linear easing `(0, 0) -> (1, 1)`.
    pub const LINEAR: Self = Self {
        ox: 0.0,
        oy: 0.0,
        ix: 1.0,
        iy: 1.0,
        hold: false,
    };

    /// Smooth ease-in-out `(0.42, 0.0) -> (0.58, 1.0)`.
    pub const EASE_IN_OUT: Self = Self {
        ox: 0.42,
        oy: 0.0,
        ix: 0.58,
        iy: 1.0,
        hold: false,
    };

    /// Fast-out smooth-in `(0.16, 1.0) -> (0.3, 1.0)`.
    pub const EASE_OUT: Self = Self {
        ox: 0.16,
        oy: 1.0,
        ix: 0.3,
        iy: 1.0,
        hold: false,
    };

    /// Hold keyframe (snaps at the next keyframe time).
    pub const HOLD: Self = Self {
        ox: 0.0,
        oy: 0.0,
        ix: 1.0,
        iy: 1.0,
        hold: true,
    };

    /// Custom cubic-bezier easing.
    #[inline]
    #[must_use]
    pub const fn cubic(ox: f32, oy: f32, ix: f32, iy: f32) -> Self {
        Self {
            ox,
            oy,
            ix,
            iy,
            hold: false,
        }
    }
}

/// One bezier path vertex with relative in/out control handles (Lottie convention).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BezierVertex {
    /// Anchor position `(x, y)`.
    pub pos: [f32; 2],
    /// Incoming tangent relative to `pos`.
    pub in_tan: [f32; 2],
    /// Outgoing tangent relative to `pos`.
    pub out_tan: [f32; 2],
}

impl BezierVertex {
    /// Corner vertex with zero tangents.
    #[inline]
    #[must_use]
    pub const fn corner(x: f32, y: f32) -> Self {
        Self {
            pos: [x, y],
            in_tan: [0.0, 0.0],
            out_tan: [0.0, 0.0],
        }
    }

    /// Smooth vertex with explicit relative in/out tangent offsets.
    #[inline]
    #[must_use]
    pub const fn smooth(pos: [f32; 2], in_tan: [f32; 2], out_tan: [f32; 2]) -> Self {
        Self {
            pos,
            in_tan,
            out_tan,
        }
    }
}

/// One bezier path shape (static or keyframe of a morphing path).
#[derive(Debug, Clone, PartialEq)]
pub struct BezierPath {
    /// Vertices along the path.
    pub vertices: Vec<BezierVertex>,
    /// Whether the final vertex connects back to the first vertex.
    pub closed: bool,
}

/// Stroke line-cap style matching Lottie `lc` (`1 = Butt, 2 = Round, 3 = Square`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieStrokeCap {
    /// Flat cap ending at the endpoint (`lc = 1`).
    Butt = 0,
    /// Semicircular cap (`lc = 2`).
    #[default]
    Round = 1,
    /// Projecting square cap (`lc = 3`).
    Square = 2,
}

/// Stroke line-join style matching Lottie `lj` (`1 = Miter, 2 = Round, 3 = Bevel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieStrokeJoin {
    /// Sharp miter join (`lj = 1`).
    Miter = 0,
    /// Circular arc join (`lj = 2`).
    #[default]
    Round = 1,
    /// Flat bevel join (`lj = 3`).
    Bevel = 2,
}

/// Fill winding rule matching Lottie `r` (`1 = NonZero, 2 = EvenOdd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieFillRule {
    /// Non-zero winding rule (`r = 1`).
    #[default]
    NonZero = 1,
    /// Even-odd winding rule (`r = 2`).
    EvenOdd = 2,
}

/// Trim path combination mode matching Lottie `m` (`1 = Simultaneous, 2 = Individual`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieTrimMode {
    /// Trims every path in the group independently (`m = 1`).
    #[default]
    Simultaneous = 1,
    /// Trims the combined arc length of all paths in the group sequentially (`m = 2`).
    Individual = 2,
}

/// Gradient geometry kind matching Lottie `t` (`1 = Linear, 2 = Radial`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieGradientKind {
    /// Linear gradient from `start` to `end` (`t = 1`).
    #[default]
    Linear = LOTTIE_GRADIENT_LINEAR as isize,
    /// Radial gradient centered at `start` with radius `|end - start|` and optional focal point (`t = 2`).
    Radial = LOTTIE_GRADIENT_RADIAL as isize,
}

/// Layer track matte mode matching Lottie `tt` (`0 = None, 1..=4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieMatteMode {
    /// No track matte (`tt = 0`).
    #[default]
    None = LOTTIE_MATTE_NONE as isize,
    /// Alpha matte (`tt = 1`, keeps content inside matte alpha).
    Alpha = LOTTIE_MATTE_ALPHA as isize,
    /// Inverted alpha matte (`tt = 2`, punches out matte alpha).
    AlphaInverted = LOTTIE_MATTE_ALPHA_INVERTED as isize,
    /// Luma matte (`tt = 3`).
    Luma = LOTTIE_MATTE_LUMA as isize,
    /// Inverted luma matte (`tt = 4`).
    LumaInverted = LOTTIE_MATTE_LUMA_INVERTED as isize,
}

/// Stroke dash entry kind (`Dash` = painted segment, `Gap` = unpainted space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LottieDashKind {
    /// Painted dash segment (`"n": "d"`).
    #[default]
    Dash = LOTTIE_DASH_LENGTH as isize,
    /// Unpainted gap segment (`"n": "g"`).
    Gap = LOTTIE_DASH_GAP as isize,
}

/// One dash or gap entry referencing a 1D animation track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LottieDashItem {
    /// Dash or gap entry kind.
    pub kind: LottieDashKind,
    /// 1D track index supplying the dash/gap length in composition units.
    pub track: u32,
}

/// Normalized gradient color + alpha stop (`offset`, `r`, `g`, `b`, `a` all in `0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStopInput {
    /// Normalized stop position along the gradient (`0.0..=1.0`).
    pub offset: f32,
    /// Red channel (`0.0..=1.0`).
    pub r: f32,
    /// Green channel (`0.0..=1.0`).
    pub g: f32,
    /// Blue channel (`0.0..=1.0`).
    pub b: f32,
    /// Alpha channel (`0.0..=1.0`).
    pub a: f32,
}

impl GradientStopInput {
    /// Constructs an opaque normalized gradient stop.
    #[inline]
    #[must_use]
    pub const fn rgb(offset: f32, r: f32, g: f32, b: f32) -> Self {
        Self {
            offset,
            r,
            g,
            b,
            a: 1.0,
        }
    }

    /// Constructs a normalized RGBA gradient stop.
    #[inline]
    #[must_use]
    pub const fn rgba(offset: f32, r: f32, g: f32, b: f32, a: f32) -> Self {
        Self {
            offset,
            r,
            g,
            b,
            a,
        }
    }
}

/// Packs stroke cap, join, and miter limit (scaled ×10) into shape `aux2`.
#[inline]
#[must_use]
pub fn pack_stroke_style(cap: LottieStrokeCap, join: LottieStrokeJoin, miter_limit: f32) -> u32 {
    let ml = (miter_limit.clamp(1.0, 200.0) * 10.0).round() as u32;
    (cap as u32 & 0xF) | (((join as u32) & 0xF) << 4) | (ml << 8)
}

/// Unpacks `(cap, join, miter_limit)` from shape `aux2`.
#[inline]
#[must_use]
pub fn unpack_stroke_style(aux2: u32) -> (LottieStrokeCap, LottieStrokeJoin, f32) {
    let cap = match aux2 & 0xF {
        0 => LottieStrokeCap::Butt,
        2 => LottieStrokeCap::Square,
        _ => LottieStrokeCap::Round,
    };
    let join = match (aux2 >> 4) & 0xF {
        0 => LottieStrokeJoin::Miter,
        2 => LottieStrokeJoin::Bevel,
        _ => LottieStrokeJoin::Round,
    };
    let ml = ((aux2 >> 8) as f32 * 0.1).max(1.0);
    (cap, join, ml)
}

/// Transform tracks shared by layers and shape groups.
#[derive(Debug, Clone, Copy)]
pub struct TransformTracks {
    /// Anchor point 2D track.
    pub anchor: u32,
    /// Position 2D track.
    pub position: u32,
    /// Scale percentage 2D track (`100.0 = 1.0x`).
    pub scale: u32,
    /// Rotation degrees 1D track.
    pub rotation: u32,
    /// Opacity percentage 1D track (`0.0..=100.0`).
    pub opacity: u32,
}

impl Default for TransformTracks {
    /// Identity transform using compact `LOTTIE_NONE_INDEX` sentinels (zero extra tracks).
    #[inline]
    fn default() -> Self {
        Self {
            anchor: LOTTIE_NONE_INDEX,
            position: LOTTIE_NONE_INDEX,
            scale: LOTTIE_NONE_INDEX,
            rotation: LOTTIE_NONE_INDEX,
            opacity: LOTTIE_NONE_INDEX,
        }
    }
}

impl TransformTracks {
    /// Identity transform tracks (`anchor=[0,0], pos=[0,0], scale=[100,100], rot=0, opacity=100`).
    pub fn identity(w: &mut FlatAssetWriter) -> Self {
        Self {
            anchor: w.add_static_track(&[0.0, 0.0]),
            position: w.add_static_track(&[0.0, 0.0]),
            scale: w.add_static_track(&[100.0, 100.0]),
            rotation: w.add_static_track(&[0.0]),
            opacity: w.add_static_track(&[100.0]),
        }
    }
}
