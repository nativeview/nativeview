//! Zero-allocation per-frame evaluator walking a validated flat `NVLT` v2 [`LottieAssetView`]
//! into reusable [`LottieEvalScratch`] draw-command, path, gradient-stop, and dash buffers.

pub mod geometry;
mod scope;
mod tracks;
pub mod trim;

use nativeview_abi::ColorRgba;

use crate::builder::{
    LottieFillRule, LottieGradientKind, LottieStrokeCap, LottieStrokeJoin, LottieTrimMode,
};
use crate::format::{LottieAssetView, LottieSectionOffsets, LottieSlotOverridesView};
use crate::policy::{
    LOTTIE_COMP_WORDS, LOTTIE_LAYER_FLAG_HIDDEN, LOTTIE_LAYER_FLAG_MATTE_SOURCE,
    LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_SHAPE, LOTTIE_LAYER_SOLID, LOTTIE_LAYER_WORDS,
    LOTTIE_MATTE_ALPHA_INVERTED, LOTTIE_MATTE_LUMA_INVERTED, LOTTIE_MATTE_NONE,
    LOTTIE_MAX_EXPANDED_LAYERS, LOTTIE_MAX_MATTE_DEPTH, LOTTIE_MAX_PRECOMP_DEPTH,
    LOTTIE_NONE_INDEX,
};

pub use self::geometry::{compute_fit_transform, solve_cubic_bezier_easing, Affine2D, PathCmd};
use self::geometry::emit_rect_cmds;
use self::tracks::resolve_layer_transform;
use self::trim::{apply_trim_path, TrimSeg};

/// One evaluated gradient stop inside [`LottieEvalScratch::gradient_stops_for`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    /// Normalized stop offset (`0.0..=1.0`).
    pub offset: f32,
    /// Evaluated RGBA8888 color (already incorporating layer/group/shape opacity).
    pub color: ColorRgba,
}

/// Dynamic per-frame evaluation options: property slot overrides, fallback `"color.primary"`,
/// and RTL horizontal mirroring.
#[derive(Debug, Clone, Copy, Default)]
pub struct LottieEvalOptions<'a> {
    /// Optional semantic Lottie 2.0 property slot overrides (`nv.res.lottie_slots`).
    pub slots: Option<LottieSlotOverridesView<'a>>,
    /// Fallback override for `Key64::of("color.primary")` when not explicitly overridden in `slots`
    /// (resolved from `Lottie::tint` or inherited `Typography::color`).
    pub primary_color: Option<ColorRgba>,
    /// When `true`, flips geometry horizontally around composition center (`x' = width - x`).
    pub mirror_x: bool,
}

/// Style or compositing directive of a single evaluated [`DrawCommand`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrawPaint {
    /// Solid fill with resolved RGBA (incorporating layer/group/fill/slot opacity) and fill rule.
    Fill {
        /// Final non-premultiplied RGBA8888 fill color.
        color: ColorRgba,
        /// Winding fill rule (`NonZero` or `EvenOdd`).
        rule: LottieFillRule,
    },
    /// Solid stroke with resolved RGBA, scaled stroke width, cap, join, miter limit, and optional
    /// dash pattern slice `scratch.dashes_for(dash_start, dash_end)`.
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
        /// Start index into [`LottieEvalScratch::dashes_for`] (`dash_start == dash_end` => solid).
        dash_start: usize,
        /// Exclusive end index into [`LottieEvalScratch::dashes_for`].
        dash_end: usize,
        /// Scaled dash phase offset.
        dash_offset: f32,
    },
    /// Linear or radial gradient fill referencing `scratch.gradient_stops_for(stop_start, stop_end)`.
    GradientFill {
        /// Linear or radial gradient geometry.
        kind: LottieGradientKind,
        /// Gradient start point (or center for radial) in composition coordinates.
        start: [f32; 2],
        /// Gradient end point (distance from `start` defines radius for radial).
        end: [f32; 2],
        /// Radial focal point (equals `start` for linear or zero highlight length).
        focal: [f32; 2],
        /// Start index into [`LottieEvalScratch::gradient_stops_for`].
        stop_start: usize,
        /// Exclusive end index into [`LottieEvalScratch::gradient_stops_for`].
        stop_end: usize,
        /// Winding fill rule (`NonZero` or `EvenOdd`).
        rule: LottieFillRule,
    },
    /// Linear or radial gradient stroke with optional dashes.
    GradientStroke {
        /// Linear or radial gradient geometry.
        kind: LottieGradientKind,
        /// Gradient start point (or center for radial) in composition coordinates.
        start: [f32; 2],
        /// Gradient end point.
        end: [f32; 2],
        /// Radial focal point.
        focal: [f32; 2],
        /// Start index into [`LottieEvalScratch::gradient_stops_for`].
        stop_start: usize,
        /// Exclusive end index into [`LottieEvalScratch::gradient_stops_for`].
        stop_end: usize,
        /// Scaled stroke width.
        width: f32,
        /// Line cap style.
        cap: LottieStrokeCap,
        /// Line join style.
        join: LottieStrokeJoin,
        /// Miter limit (`>= 1.0`).
        miter_limit: f32,
        /// Start index into [`LottieEvalScratch::dashes_for`].
        dash_start: usize,
        /// Exclusive end index into [`LottieEvalScratch::dashes_for`].
        dash_end: usize,
        /// Scaled dash phase offset.
        dash_offset: f32,
    },
    /// Begins an isolated compositing layer for matted layer content (`cmd_start == cmd_end`).
    BeginMatteLayer,
    /// Switches the active matte layer to draw the matte mask (`DstIn` if `!inverted`, `DstOut` if
    /// `inverted`; `cmd_start == cmd_end`).
    BeginMatteMask {
        /// `false` for Alpha matte (`DstIn`), `true` for Inverted Alpha matte (`DstOut`).
        inverted: bool,
    },
    /// Composites and pops the active matte layer (`cmd_start == cmd_end`).
    EndMatteLayer,
}

/// One flat evaluated draw command referencing `scratch.path_cmds[cmd_start..cmd_end]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawCommand {
    /// Start index into [`LottieEvalScratch::path_cmds`].
    pub cmd_start: usize,
    /// Exclusive end index into [`LottieEvalScratch::path_cmds`].
    pub cmd_end: usize,
    /// Fill, stroke, gradient, or matte compositing directive.
    pub paint: DrawPaint,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ActiveTrim {
    pub(crate) start: f32,
    pub(crate) end: f32,
    pub(crate) offset: f32,
    pub(crate) mode: LottieTrimMode,
}

/// Reusable scratch buffers for zero-allocation per-frame Lottie evaluation.
///
/// Create once per player/renderer node (or reuse across frames), call
/// [`Self::evaluate_frame_with_options`] / [`Self::evaluate_frame`], and draw [`Self::commands`]
/// using [`Self::path_cmds_for`], [`Self::gradient_stops_for`], and [`Self::dashes_for`].
/// Once capacities warm up on the first frame, subsequent frames allocate **0 bytes** on the heap.
#[derive(Debug, Clone)]
pub struct LottieEvalScratch {
    pub(crate) commands: Vec<DrawCommand>,
    pub(crate) path_cmds: Vec<PathCmd>,
    pub(crate) gradient_stops: Vec<GradientStop>,
    pub(crate) dash_floats: Vec<f32>,
    pub(crate) geo_cmds: Vec<PathCmd>,
    pub(crate) trimmed_cmds: Vec<PathCmd>,
    pub(crate) trim_segs: Vec<TrimSeg>,
    pub(crate) trim_subpaths: Vec<(usize, usize, f32)>,
    pub(crate) child_indices: Vec<usize>,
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
            gradient_stops: Vec::with_capacity(64),
            dash_floats: Vec::with_capacity(32),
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

    /// Slice of evaluated [`GradientStop`]s for a `GradientFill` / `GradientStroke`.
    #[inline]
    #[must_use]
    pub fn gradient_stops_for(&self, stop_start: usize, stop_end: usize) -> &[GradientStop] {
        &self.gradient_stops[stop_start..stop_end]
    }

    /// Slice of evaluated stroke dash intervals (`[on, off, ...]`, even length) for a stroked command.
    #[inline]
    #[must_use]
    pub fn dashes_for(&self, dash_start: usize, dash_end: usize) -> &[f32] {
        &self.dash_floats[dash_start..dash_end]
    }

    /// Clears output buffers while preserving all heap allocations.
    #[inline]
    pub fn clear(&mut self) {
        self.commands.clear();
        self.path_cmds.clear();
        self.gradient_stops.clear();
        self.dash_floats.clear();
        self.geo_cmds.clear();
        self.trimmed_cmds.clear();
        self.trim_segs.clear();
        self.trim_subpaths.clear();
        self.child_indices.clear();
    }

    /// Evaluates `asset` at normalized progress `progress` (`0.0..=1.0`) across `[in_frame, out_frame]`.
    pub fn evaluate_progress(&mut self, asset: LottieAssetView<'_>, progress: f32) {
        self.evaluate_progress_with_options(asset, progress, LottieEvalOptions::default());
    }

    /// Evaluates `asset` at normalized progress `progress` (`0.0..=1.0`) with dynamic options.
    pub fn evaluate_progress_with_options(
        &mut self,
        asset: LottieAssetView<'_>,
        progress: f32,
        opts: LottieEvalOptions<'_>,
    ) {
        let h = asset.header();
        let p = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let frame = h.in_frame + p * (h.out_frame - h.in_frame);
        self.evaluate_frame_with_options(asset, frame, opts);
    }

    /// Evaluates `asset` at exact frame `frame` into `self.commands()` with zero steady-state
    /// heap allocations.
    pub fn evaluate_frame(&mut self, asset: LottieAssetView<'_>, frame: f32) {
        self.evaluate_frame_with_options(asset, frame, LottieEvalOptions::default());
    }

    /// Evaluates `asset` at exact frame `frame` with property slot overrides, fallback primary
    /// color, and optional RTL horizontal mirroring (zero steady-state heap allocations).
    pub fn evaluate_frame_with_options(
        &mut self,
        asset: LottieAssetView<'_>,
        frame: f32,
        opts: LottieEvalOptions<'_>,
    ) {
        self.commands.clear();
        self.path_cmds.clear();
        self.gradient_stops.clear();
        self.dash_floats.clear();
        self.geo_cmds.clear();
        let off = asset.offsets();
        let safe_frame = if frame.is_finite() { frame } else { 0.0 };
        let root_xf = if opts.mirror_x {
            Affine2D {
                a: -1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                tx: asset.header().width,
                ty: 0.0,
            }
        } else {
            Affine2D::IDENTITY
        };
        let mut layer_budget = LOTTIE_MAX_EXPANDED_LAYERS;
        self.eval_comp(asset.words(), &off, 0, safe_frame, root_xf, 1.0, 0, 0, &mut layer_budget, opts);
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
        precomp_depth: usize,
        matte_depth: usize,
        layer_budget: &mut usize,
        opts: LottieEvalOptions<'_>,
    ) {
        if precomp_depth > LOTTIE_MAX_PRECOMP_DEPTH || *layer_budget == 0 {
            return;
        }
        let cb = off.comps + comp_idx * LOTTIE_COMP_WORDS;
        let first_l = words[cb] as usize;
        let cnt_l = words[cb + 1] as usize;

        for local_i in (0..cnt_l).rev() {
            let li = first_l + local_i;
            let lb = off.layers + li * LOTTIE_LAYER_WORDS;
            let flags = words[lb + 15];
            if (flags & (LOTTIE_LAYER_FLAG_HIDDEN | LOTTIE_LAYER_FLAG_MATTE_SOURCE)) != 0 {
                continue;
            }
            if *layer_budget == 0 {
                return;
            }
            self.eval_layer_with_matte(
                words,
                off,
                li,
                frame,
                parent_xf,
                parent_opacity,
                precomp_depth,
                matte_depth,
                layer_budget,
                opts,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_layer_with_matte(
        &mut self,
        words: &[u32],
        off: &LottieSectionOffsets,
        li: usize,
        frame: f32,
        parent_xf: Affine2D,
        parent_opacity: f32,
        precomp_depth: usize,
        matte_depth: usize,
        layer_budget: &mut usize,
        opts: LottieEvalOptions<'_>,
    ) {
        if *layer_budget == 0 {
            return;
        }
        *layer_budget -= 1;
        let lb = off.layers + li * LOTTIE_LAYER_WORDS;
        let matte_mode = words[lb + 16];
        let matte_layer = words[lb + 17];
        let has_matte = matte_mode != LOTTIE_MATTE_NONE
            && matte_layer != LOTTIE_NONE_INDEX
            && matte_depth < LOTTIE_MAX_MATTE_DEPTH;

        if !has_matte {
            self.eval_layer_body(
                words,
                off,
                li,
                frame,
                parent_xf,
                parent_opacity,
                precomp_depth,
                matte_depth,
                layer_budget,
                opts,
            );
            return;
        }

        let begin_idx = self.commands.len();
        self.commands.push(DrawCommand {
            cmd_start: 0,
            cmd_end: 0,
            paint: DrawPaint::BeginMatteLayer,
        });
        let content_start = self.commands.len();

        self.eval_layer_body(
            words,
            off,
            li,
            frame,
            parent_xf,
            parent_opacity,
            precomp_depth,
            matte_depth,
            layer_budget,
            opts,
        );

        if self.commands.len() == content_start {
            self.commands.truncate(begin_idx);
            return;
        }

        let inverted =
            matte_mode == LOTTIE_MATTE_ALPHA_INVERTED || matte_mode == LOTTIE_MATTE_LUMA_INVERTED;
        self.commands.push(DrawCommand {
            cmd_start: 0,
            cmd_end: 0,
            paint: DrawPaint::BeginMatteMask { inverted },
        });

        let ml = matte_layer as usize;
        let mlb = off.layers + ml * LOTTIE_LAYER_WORDS;
        if (words[mlb + 15] & LOTTIE_LAYER_FLAG_HIDDEN) == 0 {
            self.eval_layer_with_matte(
                words,
                off,
                ml,
                frame,
                parent_xf,
                1.0,
                precomp_depth,
                matte_depth + 1,
                layer_budget,
                opts,
            );
        }

        self.commands.push(DrawCommand {
            cmd_start: 0,
            cmd_end: 0,
            paint: DrawPaint::EndMatteLayer,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_layer_body(
        &mut self,
        words: &[u32],
        off: &LottieSectionOffsets,
        li: usize,
        frame: f32,
        parent_xf: Affine2D,
        parent_opacity: f32,
        precomp_depth: usize,
        matte_depth: usize,
        layer_budget: &mut usize,
        opts: LottieEvalOptions<'_>,
    ) {
        let lb = off.layers + li * LOTTIE_LAYER_WORDS;
        let ip = f32::from_bits(words[lb + 2]);
        let op = f32::from_bits(words[lb + 3]);
        if (frame < ip || frame >= op)
            && !(frame == op && (op - ip).abs() > 1e-4 && frame == f32::from_bits(words[8]))
        {
            return;
        }

        let (layer_xf, layer_op) =
            resolve_layer_transform(words, off, li, frame, parent_xf, parent_opacity, opts);
        if layer_op <= 1e-4 {
            return;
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
                    opts,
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
                    precomp_depth + 1,
                    matte_depth,
                    layer_budget,
                    opts,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn emit_paint_cmd(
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
