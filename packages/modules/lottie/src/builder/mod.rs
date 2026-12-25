//! Procedural Rust builder API for compiling vector animations directly into a validated flat
//! `NVLT` v2 [`LottieAsset`](crate::format::LottieAsset) without JSON serialization overhead.

mod types;
mod writer;

use nativeview_store::Rgba;

use crate::format::{IntoLottieKey, LottieAsset};
use crate::policy::{
    LOTTIE_LAYER_FLAG_MATTE_SOURCE, LOTTIE_LAYER_NULL, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE,
    LOTTIE_LAYER_SOLID, LOTTIE_MATTE_NONE, LOTTIE_NONE_INDEX, LOTTIE_SHAPE_ELLIPSE,
    LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GRADIENT_FILL, LOTTIE_SHAPE_GRADIENT_STROKE,
    LOTTIE_SHAPE_GROUP_END, LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR,
    LOTTIE_SHAPE_RECT, LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM, LOTTIE_SLOT_COLOR,
    LOTTIE_SLOT_SCALAR, LOTTIE_SLOT_VEC2, LOTTIE_SLOT_VEC4,
};

pub use self::types::{
    pack_stroke_style, unpack_stroke_style, BezierPath, BezierVertex, Easing, GradientStopInput,
    LottieDashItem, LottieDashKind, LottieFillRule, LottieGradientKind, LottieMatteMode,
    LottieStrokeCap, LottieStrokeJoin, LottieTrimMode, TransformTracks,
};
pub use self::writer::FlatAssetWriter;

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

    /// Registers a named marker (`name`, `start_frame`, `duration`).
    #[inline]
    pub fn add_marker(&mut self, name: impl IntoLottieKey, start_frame: f32, duration: f32) {
        self.writer
            .add_marker(name.into_lottie_key(), start_frame, duration);
    }

    /// Registers a color slot (`LOTTIE_SLOT_COLOR`) with default RGBA and returns its slot index.
    pub fn add_color_slot(&mut self, name: impl IntoLottieKey, default_rgba: Rgba) -> u32 {
        let track = self.writer.add_static_track(&[
            f32::from(default_rgba.r()) / 255.0,
            f32::from(default_rgba.g()) / 255.0,
            f32::from(default_rgba.b()) / 255.0,
            f32::from(default_rgba.a()) / 255.0,
        ]);
        let slot_idx = self
            .writer
            .add_slot(name.into_lottie_key(), LOTTIE_SLOT_COLOR, track);
        self.writer.bind_track_slot(track, slot_idx);
        slot_idx
    }

    /// Registers a 1D scalar slot (`LOTTIE_SLOT_SCALAR`) and returns its slot index.
    pub fn add_scalar_slot(&mut self, name: impl IntoLottieKey, default_val: f32) -> u32 {
        let track = self.writer.add_static_track(&[default_val]);
        let slot_idx = self
            .writer
            .add_slot(name.into_lottie_key(), LOTTIE_SLOT_SCALAR, track);
        self.writer.bind_track_slot(track, slot_idx);
        slot_idx
    }

    /// Registers a 2D vector slot (`LOTTIE_SLOT_VEC2`) and returns its slot index.
    pub fn add_vec2_slot(&mut self, name: impl IntoLottieKey, default_val: [f32; 2]) -> u32 {
        let track = self.writer.add_static_track(&default_val);
        let slot_idx = self
            .writer
            .add_slot(name.into_lottie_key(), LOTTIE_SLOT_VEC2, track);
        self.writer.bind_track_slot(track, slot_idx);
        slot_idx
    }

    /// Registers a 4D vector slot (`LOTTIE_SLOT_VEC4`) and returns its slot index.
    pub fn add_vec4_slot(&mut self, name: impl IntoLottieKey, default_val: [f32; 4]) -> u32 {
        let track = self.writer.add_static_track(&default_val);
        let slot_idx = self
            .writer
            .add_slot(name.into_lottie_key(), LOTTIE_SLOT_VEC4, track);
        self.writer.bind_track_slot(track, slot_idx);
        slot_idx
    }

    /// Binds `track` to `slot_idx` and returns `track`.
    #[inline]
    pub fn bind_slot(&mut self, track: u32, slot_idx: u32) -> u32 {
        self.writer.bind_track_slot(track, slot_idx);
        track
    }

    /// Adds a static normalized gradient and returns its gradient index.
    #[inline]
    pub fn add_static_gradient(&mut self, stops: &[GradientStopInput]) -> u32 {
        self.writer.add_static_gradient(stops)
    }

    /// Adds a keyframed normalized gradient and returns its gradient index.
    #[inline]
    pub fn add_keyframed_gradient(
        &mut self,
        stop_count: usize,
        frames: &[(f32, &[GradientStopInput], Easing)],
    ) -> u32 {
        self.writer.add_keyframed_gradient(stop_count, frames)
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
        let (ip, op) = (
            self.writer.in_frame.to_bits(),
            self.writer.out_frame.to_bits(),
        );
        self.writer.layers.push([
            LOTTIE_LAYER_NULL,
            parent.unwrap_or(LOTTIE_NONE_INDEX),
            ip,
            op,
            0.0f32.to_bits(),
            xform.anchor,
            xform.position,
            xform.scale,
            xform.rotation,
            xform.opacity,
            0,
            0,
            0,
            0,
            1.0f32.to_bits(),
            0,
            LOTTIE_MATTE_NONE,
            LOTTIE_NONE_INDEX,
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
        let (ip, op) = (
            self.writer.in_frame.to_bits(),
            self.writer.out_frame.to_bits(),
        );
        self.writer.layers.push([
            LOTTIE_LAYER_SOLID,
            parent.unwrap_or(LOTTIE_NONE_INDEX),
            ip,
            op,
            0.0f32.to_bits(),
            xform.anchor,
            xform.position,
            xform.scale,
            xform.rotation,
            xform.opacity,
            0,
            color.to_word(),
            width.max(0.0).to_bits(),
            height.max(0.0).to_bits(),
            1.0f32.to_bits(),
            0,
            LOTTIE_MATTE_NONE,
            LOTTIE_NONE_INDEX,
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
            let mut sb = ShapeListBuilder {
                writer: &mut self.writer,
            };
            f(&mut sb);
        }
        let shape_count = (self.writer.shapes.len() as u32) - first_shape;
        let idx = self.writer.layers.len() as u32;
        let (ip, op) = (
            self.writer.in_frame.to_bits(),
            self.writer.out_frame.to_bits(),
        );
        self.writer.layers.push([
            LOTTIE_LAYER_SHAPE,
            parent.unwrap_or(LOTTIE_NONE_INDEX),
            ip,
            op,
            0.0f32.to_bits(),
            xform.anchor,
            xform.position,
            xform.scale,
            xform.rotation,
            xform.opacity,
            first_shape,
            shape_count,
            0,
            0,
            1.0f32.to_bits(),
            0,
            LOTTIE_MATTE_NONE,
            LOTTIE_NONE_INDEX,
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
        let (ip, op) = (
            self.writer.in_frame.to_bits(),
            self.writer.out_frame.to_bits(),
        );
        self.writer.layers.push([
            LOTTIE_LAYER_PRECOMP,
            parent.unwrap_or(LOTTIE_NONE_INDEX),
            ip,
            op,
            start_time.to_bits(),
            xform.anchor,
            xform.position,
            xform.scale,
            xform.rotation,
            xform.opacity,
            comp_index,
            0,
            0,
            0,
            1.0f32.to_bits(),
            0,
            LOTTIE_MATTE_NONE,
            LOTTIE_NONE_INDEX,
        ]);
        self.root_layer_count += 1;
        idx
    }

    /// Configures a track matte on `layer_idx` sourced from `matte_source_layer_idx` and marks
    /// `matte_source_layer_idx` as a matte source (`LOTTIE_LAYER_FLAG_MATTE_SOURCE`).
    pub fn set_layer_matte(
        &mut self,
        layer_idx: u32,
        mode: LottieMatteMode,
        matte_source_layer_idx: u32,
    ) {
        if mode == LottieMatteMode::None {
            if let Some(layer) = self.writer.layers.get_mut(layer_idx as usize) {
                layer[16] = LOTTIE_MATTE_NONE;
                layer[17] = LOTTIE_NONE_INDEX;
            }
            return;
        }
        if layer_idx == matte_source_layer_idx
            || (layer_idx as usize) >= self.writer.layers.len()
            || (matte_source_layer_idx as usize) >= self.writer.layers.len()
        {
            return;
        }
        self.writer.layers[layer_idx as usize][16] = mode as u32;
        self.writer.layers[layer_idx as usize][17] = matte_source_layer_idx;
        self.writer.layers[matte_source_layer_idx as usize][15] |= LOTTIE_LAYER_FLAG_MATTE_SOURCE;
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
        self.stroke_dashed(color, opacity, width, cap, join, miter_limit, &[], None);
    }

    /// Emits a solid stroke (`st`) with optional dash/gap pattern and dash offset track.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_dashed(
        &mut self,
        color: u32,
        opacity: u32,
        width: u32,
        cap: LottieStrokeCap,
        join: LottieStrokeJoin,
        miter_limit: f32,
        dashes: &[LottieDashItem],
        dash_offset: Option<u32>,
    ) {
        let (first_dash, dash_count) = self.writer.add_dashes(dashes);
        self.writer.shapes.push([
            LOTTIE_SHAPE_STROKE,
            color,
            opacity,
            width,
            dash_offset.unwrap_or(LOTTIE_NONE_INDEX),
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            first_dash,
            dash_count,
            pack_stroke_style(cap, join, miter_limit),
            0,
        ]);
    }

    /// Emits a linear or radial gradient fill (`gf`).
    #[allow(clippy::too_many_arguments)]
    pub fn gradient_fill(
        &mut self,
        kind: LottieGradientKind,
        start: u32,
        end: u32,
        opacity: u32,
        highlight_len: Option<u32>,
        highlight_angle: Option<u32>,
        gradient_idx: u32,
        rule: LottieFillRule,
    ) {
        self.writer.shapes.push([
            LOTTIE_SHAPE_GRADIENT_FILL,
            start,
            end,
            opacity,
            highlight_len.unwrap_or(LOTTIE_NONE_INDEX),
            highlight_angle.unwrap_or(LOTTIE_NONE_INDEX),
            LOTTIE_NONE_INDEX,
            LOTTIE_NONE_INDEX,
            gradient_idx,
            kind as u32,
            rule as u32,
            0,
        ]);
    }

    /// Emits a linear or radial gradient stroke (`gs`) with optional dash/gap pattern.
    #[allow(clippy::too_many_arguments)]
    pub fn gradient_stroke(
        &mut self,
        kind: LottieGradientKind,
        start: u32,
        end: u32,
        opacity: u32,
        width: u32,
        cap: LottieStrokeCap,
        join: LottieStrokeJoin,
        miter_limit: f32,
        dashes: &[LottieDashItem],
        dash_offset: Option<u32>,
        highlight_len: Option<u32>,
        highlight_angle: Option<u32>,
        gradient_idx: u32,
    ) {
        let (first_dash, dash_count) = self.writer.add_dashes(dashes);
        let radial_bit = u32::from(kind == LottieGradientKind::Radial) << 1;
        let flags = radial_bit | ((dash_count & 0xFF) << 8);
        self.writer.shapes.push([
            LOTTIE_SHAPE_GRADIENT_STROKE,
            start,
            end,
            opacity,
            width,
            dash_offset.unwrap_or(LOTTIE_NONE_INDEX),
            highlight_len.unwrap_or(LOTTIE_NONE_INDEX),
            highlight_angle.unwrap_or(LOTTIE_NONE_INDEX),
            gradient_idx,
            first_dash,
            pack_stroke_style(cap, join, miter_limit),
            flags,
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
