//! Zero-allocation per-frame evaluator walking a validated flat [`LottieAssetView`] into
//! reusable [`LottieEvalScratch`] draw-command buffers.

pub mod geometry;
mod tracks;
pub mod trim;

use nativeview_abi::ColorRgba;

use crate::builder::{
    unpack_stroke_style, LottieFillRule, LottieStrokeCap, LottieStrokeJoin, LottieTrimMode,
};
use crate::format::{LottieAssetView, LottieSectionOffsets};
use crate::policy::{
    LOTTIE_COMP_WORDS, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE, LOTTIE_LAYER_SOLID,
    LOTTIE_LAYER_WORDS, LOTTIE_MAX_GROUP_DEPTH, LOTTIE_MAX_PRECOMP_DEPTH, LOTTIE_SHAPE_ELLIPSE,
    LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GROUP_END, LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH,
    LOTTIE_SHAPE_POLYSTAR, LOTTIE_SHAPE_RECT, LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM,
    LOTTIE_SHAPE_WORDS,
};

pub use self::geometry::{
    compute_fit_transform, solve_cubic_bezier_easing, Affine2D, PathCmd,
};
use self::geometry::{emit_ellipse_cmds, emit_polystar_cmds, emit_rect_cmds};
use self::tracks::{
    emit_path_kfs, eval_track_1d, eval_track_2d, eval_track_3d, resolve_layer_transform,
};
use self::trim::{apply_trim_path, TrimSeg};

/// Style of a single evaluated [`DrawCommand`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrawPaint {
    /// Solid fill with resolved RGBA (already incorporating layer/group/fill opacity) and fill rule.
    Fill {
        /// Final premultiplied-alpha-free RGBA8888 fill color.
        color: ColorRgba,
        /// Winding fill rule (`NonZero` or `EvenOdd`).
        rule: LottieFillRule,
    },
    /// Solid stroke with resolved RGBA, stroke width in composition units, cap, join, and miter limit.
    Stroke {
        /// Final RGBA8888 stroke color.
        color: ColorRgba,
        /// Stroke width in composition units (already scaled by active affine scale).
        width: f32,
        /// Line cap style.
        cap: LottieStrokeCap,
        /// Line join style.
        join: LottieStrokeJoin,
        /// Miter limit (`>= 1.0`).
        miter_limit: f32,
    },
}

/// One flat evaluated draw command referencing `scratch.path_cmds[cmd_start..cmd_end]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawCommand {
    /// Start index into [`LottieEvalScratch::path_cmds`].
    pub cmd_start: usize,
    /// Exclusive end index into [`LottieEvalScratch::path_cmds`].
    pub cmd_end: usize,
    /// Fill or stroke paint parameters.
    pub paint: DrawPaint,
}

#[derive(Debug, Clone, Copy)]
struct ActiveTrim {
    start: f32,
    end: f32,
    offset: f32,
    mode: LottieTrimMode,
}

/// Reusable scratch buffers for zero-allocation per-frame Lottie evaluation.
///
/// Create once per player/renderer node (or reuse across frames), call [`Self::evaluate_frame`] or
/// [`Self::evaluate_progress`], and draw [`Self::commands`] using [`Self::path_cmds_for`].
/// Once capacities warm up on the first frame, subsequent frames allocate **0 bytes** on the heap.
#[derive(Debug, Clone)]
pub struct LottieEvalScratch {
    commands: Vec<DrawCommand>,
    path_cmds: Vec<PathCmd>,
    geo_cmds: Vec<PathCmd>,
    trimmed_cmds: Vec<PathCmd>,
    trim_segs: Vec<TrimSeg>,
    trim_subpaths: Vec<(usize, usize, f32)>,
    child_indices: Vec<usize>,
}

impl Default for LottieEvalScratch {
    #[inline]
    fn default() -> Self {
        Self::with_capacity(64, 512)
    }
}

impl LottieEvalScratch {
    /// Allocates reusable scratch buffers sized for typical vector animations.
    #[must_use]
    pub fn with_capacity(command_cap: usize, path_cmd_cap: usize) -> Self {
        Self {
            commands: Vec::with_capacity(command_cap),
            path_cmds: Vec::with_capacity(path_cmd_cap),
            geo_cmds: Vec::with_capacity(path_cmd_cap),
            trimmed_cmds: Vec::with_capacity(path_cmd_cap),
            trim_segs: Vec::with_capacity(path_cmd_cap),
            trim_subpaths: Vec::with_capacity(32),
            child_indices: Vec::with_capacity(64),
        }
    }

    /// Evaluated draw commands for the most recent frame in painter's order (back-to-front).
    #[inline]
    #[must_use]
    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    /// Slice of [`PathCmd`]s belonging to `cmd`.
    #[inline]
    #[must_use]
    pub fn path_cmds_for(&self, cmd: &DrawCommand) -> &[PathCmd] {
        &self.path_cmds[cmd.cmd_start..cmd.cmd_end]
    }

    /// Clears output buffers while preserving all heap allocations.
    #[inline]
    pub fn clear(&mut self) {
        self.commands.clear();
        self.path_cmds.clear();
        self.geo_cmds.clear();
        self.trimmed_cmds.clear();
        self.trim_segs.clear();
        self.trim_subpaths.clear();
        self.child_indices.clear();
    }

    /// Evaluates `asset` at normalized progress `progress` (`0.0..=1.0`) across `[in_frame, out_frame]`.
    pub fn evaluate_progress(&mut self, asset: LottieAssetView<'_>, progress: f32) {
        let h = asset.header();
        let p = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let frame = h.in_frame + p * (h.out_frame - h.in_frame);
        self.evaluate_frame(asset, frame);
    }

    /// Evaluates `asset` at exact frame `frame` into `self.commands()` with zero steady-state
    /// heap allocations.
    pub fn evaluate_frame(&mut self, asset: LottieAssetView<'_>, frame: f32) {
        self.commands.clear();
        self.path_cmds.clear();
        self.geo_cmds.clear();
        let off = asset.offsets();
        let safe_frame = if frame.is_finite() { frame } else { 0.0 };
        self.eval_comp(asset.words(), &off, 0, safe_frame, Affine2D::IDENTITY, 1.0, 0);
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_comp(
        &mut self,
        words: &[u32],
        off: &LottieSectionOffsets,
        comp_idx: usize,
        frame: f32,
        parent_xf: Affine2D,
        parent_opacity: f32,
        depth: usize,
    ) {
        if depth > LOTTIE_MAX_PRECOMP_DEPTH {
            return;
        }
        let cb = off.comps + comp_idx * LOTTIE_COMP_WORDS;
        let first_l = words[cb] as usize;
        let cnt_l = words[cb + 1] as usize;

        // Lottie layers are ordered top-to-bottom: render in reverse so index 0 paints last (on top).
        for local_i in (0..cnt_l).rev() {
            let li = first_l + local_i;
            let lb = off.layers + li * LOTTIE_LAYER_WORDS;
            if (words[lb + 15] & 1) != 0 {
                continue; // hidden
            }
            let ip = f32::from_bits(words[lb + 2]);
            let op = f32::from_bits(words[lb + 3]);
            if frame < ip || frame >= op {
                // Allow exact end frame when frame == comp out_frame and layer ends at op.
                if !(frame == op && (op - ip).abs() > 1e-4 && frame == f32::from_bits(words[8])) {
                    continue;
                }
            }

            let (layer_xf, layer_op) =
                resolve_layer_transform(words, off, li, frame, parent_xf, parent_opacity);
            if layer_op <= 1e-4 {
                continue;
            }

            match words[lb] {
                LOTTIE_LAYER_SOLID => {
                    let sw = f32::from_bits(words[lb + 12]);
                    let sh = f32::from_bits(words[lb + 13]);
                    if sw > 0.0 && sh > 0.0 {
                        let raw = words[lb + 11];
                        let base = ColorRgba::from_u32(raw);
                        let alpha = ((f32::from(base.a) * layer_op).round()).clamp(0.0, 255.0) as u8;
                        if alpha > 0 {
                            let cmd_start = self.path_cmds.len();
                            emit_rect_cmds(
                                [sw * 0.5, sh * 0.5],
                                [sw, sh],
                                0.0,
                                false,
                                layer_xf,
                                &mut self.path_cmds,
                            );
                            let cmd_end = self.path_cmds.len();
                            if cmd_end > cmd_start {
                                self.commands.push(DrawCommand {
                                    cmd_start,
                                    cmd_end,
                                    paint: DrawPaint::Fill {
                                        color: ColorRgba::rgba(base.r, base.g, base.b, alpha),
                                        rule: LottieFillRule::NonZero,
                                    },
                                });
                            }
                        }
                    }
                }
                LOTTIE_LAYER_SHAPE => {
                    let first_s = words[lb + 10] as usize;
                    let cnt_s = words[lb + 11] as usize;
                    let geo_base = self.geo_cmds.len();
                    self.eval_shape_scope(
                        words,
                        off,
                        first_s,
                        first_s + cnt_s,
                        frame,
                        layer_xf,
                        layer_op,
                        None,
                        0,
                    );
                    self.geo_cmds.truncate(geo_base);
                }
                LOTTIE_LAYER_PRECOMP => {
                    let child_comp = words[lb + 10] as usize;
                    let st = f32::from_bits(words[lb + 4]);
                    let sr = f32::from_bits(words[lb + 14]);
                    let child_frame = (frame - st) / sr;
                    self.eval_comp(
                        words,
                        off,
                        child_comp,
                        child_frame,
                        layer_xf,
                        layer_op,
                        depth + 1,
                    );
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_shape_scope(
        &mut self,
        words: &[u32],
        off: &LottieSectionOffsets,
        start_si: usize,
        end_si: usize,
        frame: f32,
        xf: Affine2D,
        opacity: f32,
        inherited_trim: Option<ActiveTrim>,
        depth: usize,
    ) {
        if depth > LOTTIE_MAX_GROUP_DEPTH || start_si >= end_si {
            return;
        }

        // Collect direct child indices of this scope into `self.child_indices` (zero alloc once warm).
        let list_base = self.child_indices.len();
        let mut si = start_si;
        let mut active_trim = inherited_trim;
        while si < end_si {
            let sb = off.shapes + si * LOTTIE_SHAPE_WORDS;
            let kind = words[sb];
            let hidden = (words[sb + 11] & 1) != 0;
            self.child_indices.push(si);
            if kind == LOTTIE_SHAPE_GROUP_START {
                let child_count = words[sb + 8] as usize;
                si += 1 + child_count + 1; // skip children + GroupEnd
            } else {
                if kind == LOTTIE_SHAPE_TRIM && !hidden {
                    let s_val = eval_track_1d(words, off, words[sb + 1], frame, 0.0);
                    let e_val = eval_track_1d(words, off, words[sb + 2], frame, 100.0);
                    let o_val = eval_track_1d(words, off, words[sb + 3], frame, 0.0);
                    let mode = if words[sb + 10] == 2 {
                        LottieTrimMode::Individual
                    } else {
                        LottieTrimMode::Simultaneous
                    };
                    active_trim = Some(ActiveTrim {
                        start: s_val,
                        end: e_val,
                        offset: o_val,
                        mode,
                    });
                }
                si += 1;
            }
        }
        let list_end = self.child_indices.len();

        // Pass 1: append direct geometry in this scope into `self.geo_cmds`.
        let geo_scope_start = self.geo_cmds.len();
        for pos in list_base..list_end {
            let idx = self.child_indices[pos];
            let sb = off.shapes + idx * LOTTIE_SHAPE_WORDS;
            if (words[sb + 11] & 1) != 0 {
                continue;
            }
            match words[sb] {
                LOTTIE_SHAPE_PATH => {
                    let first_pk = words[sb + 8] as usize;
                    let cnt_pk = words[sb + 9] as usize;
                    emit_path_kfs(words, off, first_pk, cnt_pk, frame, xf, &mut self.geo_cmds);
                }
                LOTTIE_SHAPE_RECT => {
                    let p = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0]);
                    let sz = eval_track_2d(words, off, words[sb + 2], frame, [0.0, 0.0]);
                    let r = eval_track_1d(words, off, words[sb + 3], frame, 0.0);
                    let ccw = words[sb + 10] == 3;
                    emit_rect_cmds(p, sz, r, ccw, xf, &mut self.geo_cmds);
                }
                LOTTIE_SHAPE_ELLIPSE => {
                    let p = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0]);
                    let sz = eval_track_2d(words, off, words[sb + 2], frame, [0.0, 0.0]);
                    let ccw = words[sb + 10] == 3;
                    emit_ellipse_cmds(p, sz, ccw, xf, &mut self.geo_cmds);
                }
                LOTTIE_SHAPE_POLYSTAR => {
                    let is_star = words[sb + 10] != 2;
                    let p = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0]);
                    let pts = eval_track_1d(words, off, words[sb + 2], frame, 5.0);
                    let rot = eval_track_1d(words, off, words[sb + 3], frame, 0.0);
                    let ir = eval_track_1d(words, off, words[sb + 4], frame, 25.0);
                    let or = eval_track_1d(words, off, words[sb + 5], frame, 50.0);
                    let is_r = eval_track_1d(words, off, words[sb + 6], frame, 0.0);
                    let os_r = eval_track_1d(words, off, words[sb + 7], frame, 0.0);
                    emit_polystar_cmds(is_star, p, pts, rot, ir, or, is_r, os_r, xf, &mut self.geo_cmds);
                }
                _ => {}
            }
        }
        let geo_scope_end = self.geo_cmds.len();

        // Pass 2: walk children in reverse (bottom-to-top painter's order in Lottie).
        // First recurse into nested groups and emit paints for this scope's geometry.
        for pos in (list_base..list_end).rev() {
            let idx = self.child_indices[pos];
            let sb = off.shapes + idx * LOTTIE_SHAPE_WORDS;
            if (words[sb + 11] & 1) != 0 {
                continue;
            }
            match words[sb] {
                LOTTIE_SHAPE_GROUP_START => {
                    let child_count = words[sb + 8] as usize;
                    let anchor = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0]);
                    let gpos = eval_track_2d(words, off, words[sb + 2], frame, [0.0, 0.0]);
                    let scale = eval_track_2d(words, off, words[sb + 3], frame, [100.0, 100.0]);
                    let rot = eval_track_1d(words, off, words[sb + 4], frame, 0.0);
                    let gop = (eval_track_1d(words, off, words[sb + 5], frame, 100.0) * 0.01)
                        .clamp(0.0, 1.0);
                    let child_xf = xf.mul(Affine2D::from_lottie_transform(anchor, gpos, scale, rot));
                    let child_op = opacity * gop;
                    if child_op > 1e-4 {
                        self.eval_shape_scope(
                            words,
                            off,
                            idx + 1,
                            idx + 1 + child_count,
                            frame,
                            child_xf,
                            child_op,
                            active_trim,
                            depth + 1,
                        );
                    }
                }
                LOTTIE_SHAPE_FILL => {
                    if geo_scope_end > geo_scope_start {
                        let rgb = eval_track_3d(words, off, words[sb + 1], frame, [0.0, 0.0, 0.0]);
                        let fo = (eval_track_1d(words, off, words[sb + 2], frame, 100.0) * 0.01)
                            .clamp(0.0, 1.0);
                        let alpha = ((opacity * fo * 255.0).round()).clamp(0.0, 255.0) as u8;
                        if alpha > 0 {
                            let color = ColorRgba::rgba(
                                (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                alpha,
                            );
                            let rule = if words[sb + 10] == 2 {
                                LottieFillRule::EvenOdd
                            } else {
                                LottieFillRule::NonZero
                            };
                            self.emit_paint_cmd(
                                geo_scope_start,
                                geo_scope_end,
                                active_trim,
                                DrawPaint::Fill { color, rule },
                            );
                        }
                    }
                }
                LOTTIE_SHAPE_STROKE => {
                    if geo_scope_end > geo_scope_start {
                        let rgb = eval_track_3d(words, off, words[sb + 1], frame, [0.0, 0.0, 0.0]);
                        let so = (eval_track_1d(words, off, words[sb + 2], frame, 100.0) * 0.01)
                            .clamp(0.0, 1.0);
                        let width =
                            eval_track_1d(words, off, words[sb + 3], frame, 1.0).max(0.0)
                                * xf.approx_scale();
                        let alpha = ((opacity * so * 255.0).round()).clamp(0.0, 255.0) as u8;
                        if alpha > 0 && width > 1e-4 {
                            let color = ColorRgba::rgba(
                                (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                alpha,
                            );
                            let (cap, join, miter_limit) = unpack_stroke_style(words[sb + 10]);
                            self.emit_paint_cmd(
                                geo_scope_start,
                                geo_scope_end,
                                active_trim,
                                DrawPaint::Stroke {
                                    color,
                                    width,
                                    cap,
                                    join,
                                    miter_limit,
                                },
                            );
                        }
                    }
                }
                LOTTIE_SHAPE_GROUP_END => {}
                _ => {}
            }
        }

        // Pop this scope's child list and geometry (preserving capacities).
        self.child_indices.truncate(list_base);
        self.geo_cmds.truncate(geo_scope_start);
    }

    fn emit_paint_cmd(
        &mut self,
        geo_start: usize,
        geo_end: usize,
        trim: Option<ActiveTrim>,
        paint: DrawPaint,
    ) {
        let cmd_start = self.path_cmds.len();
        if let Some(tr) = trim {
            apply_trim_path(
                &self.geo_cmds[geo_start..geo_end],
                tr.start,
                tr.end,
                tr.offset,
                tr.mode,
                &mut self.trim_segs,
                &mut self.trim_subpaths,
                &mut self.trimmed_cmds,
            );
            self.path_cmds.extend_from_slice(&self.trimmed_cmds);
        } else {
            self.path_cmds
                .extend_from_slice(&self.geo_cmds[geo_start..geo_end]);
        }
        let cmd_end = self.path_cmds.len();
        if cmd_end > cmd_start {
            self.commands.push(DrawCommand {
                cmd_start,
                cmd_end,
                paint,
            });
        }
    }
}
