//! Procedural Rust builder API for compiling vector animations directly into a validated flat
//! [`LottieAsset`](crate::format::LottieAsset) without JSON serialization overhead.

mod writer;

use nativeview_store::Rgba;

use crate::format::LottieAsset;
use crate::policy::{
    LOTTIE_LAYER_NULL, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE, LOTTIE_LAYER_SOLID,
    LOTTIE_NONE_INDEX, LOTTIE_SHAPE_ELLIPSE, LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GROUP_END,
    LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR, LOTTIE_SHAPE_RECT,
    LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM,
};

pub use self::writer::FlatAssetWriter;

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

/// Ergonomic procedural builder for authoring [`LottieAsset`] animations directly in Rust.
pub struct LottieBuilder {
    writer: FlatAssetWriter,
    root_layer_start: u32,
    root_layer_count: u32,
}

impl LottieBuilder {
    /// Starts building a new composition of size `width x height` at `fps` over `[in_frame, out_frame]`.
    #[must_use]
    pub fn new(width: f32, height: f32, fps: f32, in_frame: f32, out_frame: f32) -> Self {
        let mut writer = FlatAssetWriter::new(width, height, fps, in_frame, out_frame);
        writer.comps.push([0, 0]);
        Self {
            writer,
            root_layer_start: 0,
            root_layer_count: 0,
        }
    }

    /// Borrows the underlying [`FlatAssetWriter`] to define animated or static tracks.
    #[inline]
    pub fn writer(&mut self) -> &mut FlatAssetWriter {
        &mut self.writer
    }

    /// Adds a static 1D scalar track.
    #[inline]
    pub fn scalar(&mut self, v: f32) -> u32 {
        self.writer.add_static_track(&[v])
    }

    /// Adds a static 2D vector track.
    #[inline]
    pub fn vec2(&mut self, x: f32, y: f32) -> u32 {
        self.writer.add_static_track(&[x, y])
    }

    /// Adds a static normalized RGB color track from an [`Rgba`] color.
    #[inline]
    pub fn color(&mut self, c: Rgba) -> u32 {
        self.writer.add_static_track(&[
            f32::from(c.r()) / 255.0,
            f32::from(c.g()) / 255.0,
            f32::from(c.b()) / 255.0,
        ])
    }

    /// Adds an animated 1D track from `(frame, value, easing)` keyframes.
    pub fn anim_scalar(&mut self, keys: &[(f32, f32, Easing)]) -> u32 {
        let mut buf = Vec::with_capacity(keys.len());
        for &(t, v, e) in keys {
            buf.push((t, [v, 0.0, 0.0, 0.0], e));
        }
        self.writer.add_keyframed_track(1, &buf)
    }

    /// Adds an animated 2D track from `(frame, [x, y], easing)` keyframes.
    pub fn anim_vec2(&mut self, keys: &[(f32, [f32; 2], Easing)]) -> u32 {
        let mut buf = Vec::with_capacity(keys.len());
        for &(t, v, e) in keys {
            buf.push((t, [v[0], v[1], 0.0, 0.0], e));
        }
        self.writer.add_keyframed_track(2, &buf)
    }

    /// Adds an animated RGB color track from `(frame, Rgba, easing)` keyframes.
    pub fn anim_color(&mut self, keys: &[(f32, Rgba, Easing)]) -> u32 {
        let mut buf = Vec::with_capacity(keys.len());
        for &(t, c, e) in keys {
            buf.push((
                t,
                [
                    f32::from(c.r()) / 255.0,
                    f32::from(c.g()) / 255.0,
                    f32::from(c.b()) / 255.0,
                    f32::from(c.a()) / 255.0,
                ],
                e,
            ));
        }
        self.writer.add_keyframed_track(3, &buf)
    }

    /// Adds a null layer (transform parent) and returns its layer index.
    pub fn add_null_layer(&mut self, parent: Option<u32>, xform: TransformTracks) -> u32 {
        let idx = self.writer.layers.len() as u32;
        let (ip, op) = (self.writer.in_frame.to_bits(), self.writer.out_frame.to_bits());
        self.writer.layers.push([
            LOTTIE_LAYER_NULL, parent.unwrap_or(LOTTIE_NONE_INDEX), ip, op, 0.0f32.to_bits(),
            xform.anchor, xform.position, xform.scale, xform.rotation, xform.opacity,
            0, 0, 0, 0, 1.0f32.to_bits(), 0, 0, 0,
        ]);
        self.root_layer_count += 1;
        idx
    }

    /// Adds a solid-color rectangle layer and returns its layer index.
    pub fn add_solid_layer(
        &mut self,
        parent: Option<u32>,
        xform: TransformTracks,
        color: Rgba,
        width: f32,
        height: f32,
    ) -> u32 {
        let idx = self.writer.layers.len() as u32;
        let (ip, op) = (self.writer.in_frame.to_bits(), self.writer.out_frame.to_bits());
        self.writer.layers.push([
            LOTTIE_LAYER_SOLID, parent.unwrap_or(LOTTIE_NONE_INDEX), ip, op, 0.0f32.to_bits(),
            xform.anchor, xform.position, xform.scale, xform.rotation, xform.opacity,
            0, color.to_word(), width.max(0.0).to_bits(), height.max(0.0).to_bits(),
            1.0f32.to_bits(), 0, 0, 0,
        ]);
        self.root_layer_count += 1;
        idx
    }

    /// Adds a shape layer built inside `f` and returns its layer index.
    pub fn add_shape_layer(
        &mut self,
        parent: Option<u32>,
        xform: TransformTracks,
        f: impl FnOnce(&mut ShapeListBuilder<'_>),
    ) -> u32 {
        let first_shape = self.writer.shapes.len() as u32;
        {
            let mut sb = ShapeListBuilder { writer: &mut self.writer };
            f(&mut sb);
        }
        let shape_count = (self.writer.shapes.len() as u32) - first_shape;
        let idx = self.writer.layers.len() as u32;
        let (ip, op) = (self.writer.in_frame.to_bits(), self.writer.out_frame.to_bits());
        self.writer.layers.push([
            LOTTIE_LAYER_SHAPE, parent.unwrap_or(LOTTIE_NONE_INDEX), ip, op, 0.0f32.to_bits(),
            xform.anchor, xform.position, xform.scale, xform.rotation, xform.opacity,
            first_shape, shape_count, 0, 0, 1.0f32.to_bits(), 0, 0, 0,
        ]);
        self.root_layer_count += 1;
        idx
    }

    /// Adds a precomp layer referencing `comp_index` (`>= 1`) and returns its layer index.
    pub fn add_precomp_layer(
        &mut self,
        parent: Option<u32>,
        xform: TransformTracks,
        comp_index: u32,
        start_time: f32,
    ) -> u32 {
        let idx = self.writer.layers.len() as u32;
        let (ip, op) = (self.writer.in_frame.to_bits(), self.writer.out_frame.to_bits());
        self.writer.layers.push([
            LOTTIE_LAYER_PRECOMP, parent.unwrap_or(LOTTIE_NONE_INDEX), ip, op, start_time.to_bits(),
            xform.anchor, xform.position, xform.scale, xform.rotation, xform.opacity,
            comp_index, 0, 0, 0, 1.0f32.to_bits(), 0, 0, 0,
        ]);
        self.root_layer_count += 1;
        idx
    }

    /// Finalizes and validates the composition into a [`LottieAsset`].
    #[must_use]
    pub fn build(mut self) -> LottieAsset {
        self.writer.comps[0] = [self.root_layer_start, self.root_layer_count];
        self.writer
            .finish()
            .expect("LottieBuilder produced valid flat asset")
    }
}

/// Builder for appending shape items inside a layer or shape group.
pub struct ShapeListBuilder<'a> {
    pub(crate) writer: &'a mut FlatAssetWriter,
}

impl<'a> ShapeListBuilder<'a> {
    /// Borrows the underlying writer for creating tracks.
    #[inline]
    pub fn writer(&mut self) -> &mut FlatAssetWriter {
        self.writer
    }

    /// Emits a nested shape group with transform `xform`.
    pub fn group(&mut self, xform: TransformTracks, f: impl FnOnce(&mut ShapeListBuilder<'_>)) {
        let start_idx = self.writer.shapes.len();
        self.writer.shapes.push([
            LOTTIE_SHAPE_GROUP_START,
            xform.anchor,
            xform.position,
            xform.scale,
            xform.rotation,
            xform.opacity,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            0,
            0,
        ]);
        f(self);
        let child_count = (self.writer.shapes.len() - start_idx - 1) as u32;
        self.writer.shapes[start_idx][8] = child_count;
        self.writer.shapes.push([
            LOTTIE_SHAPE_GROUP_END,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            0,
            0,
        ]);
    }

    /// Emits a static or morphing bezier path (`sh`).
    pub fn path(&mut self, keyframes: &[(f32, &BezierPath, Easing)]) {
        let (first, count) = self.writer.add_path_keyframes(keyframes);
        self.writer.shapes.push([
            LOTTIE_SHAPE_PATH,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            first,
            count,
            0,
            0,
        ]);
    }

    /// Emits a rounded rectangle (`rc`).
    pub fn rect(&mut self, pos: u32, size: u32, radius: u32) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_RECT,
            pos,
            size,
            radius,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            1,
            0,
        ]);
    }

    /// Emits an ellipse (`el`).
    pub fn ellipse(&mut self, pos: u32, size: u32) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_ELLIPSE,
            pos,
            size,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            1,
            0,
        ]);
    }

    /// Emits a polystar (`sr`: `is_star = true` for star, `false` for regular polygon).
    #[allow(clippy::too_many_arguments)]
    pub fn polystar(
        &mut self,
        is_star: bool,
        pos: u32,
        points: u32,
        rotation: u32,
        inner_r: u32,
        outer_r: u32,
        inner_round: u32,
        outer_round: u32,
    ) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_POLYSTAR,
            pos,
            points,
            rotation,
            inner_r,
            outer_r,
            inner_round,
            outer_round,
            0,
            0,
            if is_star { 1 } else { 2 },
            0,
        ]);
    }

    /// Emits a solid fill (`fl`).
    pub fn fill(&mut self, color: u32, opacity: u32, rule: LottieFillRule) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_FILL,
            color,
            opacity,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            rule as u32,
            0,
        ]);
    }

    /// Emits a solid stroke (`st`).
    pub fn stroke(
        &mut self,
        color: u32,
        opacity: u32,
        width: u32,
        cap: LottieStrokeCap,
        join: LottieStrokeJoin,
        miter_limit: f32,
    ) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_STROKE,
            color,
            opacity,
            width,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            pack_stroke_style(cap, join, miter_limit),
            0,
        ]);
    }

    /// Emits a trim-paths modifier (`tm`).
    pub fn trim(&mut self, start: u32, end: u32, offset: u32, mode: LottieTrimMode) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_TRIM,
            start,
            end,
            offset,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            0,
            0,
            mode as u32,
            0,
        ]);
    }
}
