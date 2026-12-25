//! Shape-scope evaluation helper (`eval_shape_scope`) handling groups, geometry, solid/gradient
//! fills and strokes, dashes, and trim paths with zero steady-state heap allocations.

use nativeview_abi::ColorRgba;

use crate::builder::{unpack_stroke_style, LottieFillRule, LottieGradientKind, LottieTrimMode};
use crate::eval::geometry::{emit_ellipse_cmds, emit_polystar_cmds, emit_rect_cmds, Affine2D};
use crate::eval::tracks::{
    emit_path_kfs, eval_dashes, eval_gradient_stops, eval_track_1d, eval_track_2d,
    eval_track_color,
};
use crate::eval::{ActiveTrim, DrawPaint, LottieEvalOptions, LottieEvalScratch};
use crate::format::LottieSectionOffsets;
use crate::policy::{
    LOTTIE_GRADIENT_RADIAL, LOTTIE_MAX_GROUP_DEPTH, LOTTIE_NONE_INDEX, LOTTIE_SHAPE_ELLIPSE,
    LOTTIE_SHAPE_FILL, LOTTIE_SHAPE_GRADIENT_FILL, LOTTIE_SHAPE_GRADIENT_STROKE,
    LOTTIE_SHAPE_GROUP_END, LOTTIE_SHAPE_GROUP_START, LOTTIE_SHAPE_PATH, LOTTIE_SHAPE_POLYSTAR,
    LOTTIE_SHAPE_RECT, LOTTIE_SHAPE_STROKE, LOTTIE_SHAPE_TRIM, LOTTIE_SHAPE_WORDS,
};

impl LottieEvalScratch {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_shape_scope(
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
        opts: LottieEvalOptions<'_>,
    ) {
        if depth > LOTTIE_MAX_GROUP_DEPTH || start_si >= end_si {
            return;
        }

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
                let Some(next_si) = si
                    .checked_add(1)
                    .and_then(|s| s.checked_add(child_count))
                    .and_then(|s| s.checked_add(1))
                    .filter(|&next| next <= end_si)
                else {
                    break;
                };
                si = next_si;
            } else {
                if kind == LOTTIE_SHAPE_TRIM && !hidden {
                    let s_val = eval_track_1d(words, off, words[sb + 1], frame, 0.0, opts);
                    let e_val = eval_track_1d(words, off, words[sb + 2], frame, 100.0, opts);
                    let o_val = eval_track_1d(words, off, words[sb + 3], frame, 0.0, opts);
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
                    let p = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0], opts);
                    let sz = eval_track_2d(words, off, words[sb + 2], frame, [0.0, 0.0], opts);
                    let r = eval_track_1d(words, off, words[sb + 3], frame, 0.0, opts);
                    let ccw = words[sb + 10] == 3;
                    emit_rect_cmds(p, sz, r, ccw, xf, &mut self.geo_cmds);
                }
                LOTTIE_SHAPE_ELLIPSE => {
                    let p = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0], opts);
                    let sz = eval_track_2d(words, off, words[sb + 2], frame, [0.0, 0.0], opts);
                    let ccw = words[sb + 10] == 3;
                    emit_ellipse_cmds(p, sz, ccw, xf, &mut self.geo_cmds);
                }
                LOTTIE_SHAPE_POLYSTAR => {
                    let is_star = words[sb + 10] != 2;
                    let p = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0], opts);
                    let pts = eval_track_1d(words, off, words[sb + 2], frame, 5.0, opts);
                    let rot = eval_track_1d(words, off, words[sb + 3], frame, 0.0, opts);
                    let ir = eval_track_1d(words, off, words[sb + 4], frame, 25.0, opts);
                    let or = eval_track_1d(words, off, words[sb + 5], frame, 50.0, opts);
                    let is_r = eval_track_1d(words, off, words[sb + 6], frame, 0.0, opts);
                    let os_r = eval_track_1d(words, off, words[sb + 7], frame, 0.0, opts);
                    emit_polystar_cmds(
                        is_star,
                        p,
                        pts,
                        rot,
                        ir,
                        or,
                        is_r,
                        os_r,
                        xf,
                        &mut self.geo_cmds,
                    );
                }
                _ => {}
            }
        }
        let geo_scope_end = self.geo_cmds.len();

        // Pass 2: walk children in reverse (bottom-to-top painter's order in Lottie).
        for pos in (list_base..list_end).rev() {
            let idx = self.child_indices[pos];
            let sb = off.shapes + idx * LOTTIE_SHAPE_WORDS;
            if (words[sb + 11] & 1) != 0 {
                continue;
            }
            match words[sb] {
                LOTTIE_SHAPE_GROUP_START => {
                    let child_count = words[sb + 8] as usize;
                    let Some(child_end) = idx
                        .checked_add(1)
                        .and_then(|s| s.checked_add(child_count))
                        .filter(|&e| e < end_si)
                    else {
                        continue;
                    };
                    let anchor = eval_track_2d(words, off, words[sb + 1], frame, [0.0, 0.0], opts);
                    let gpos = eval_track_2d(words, off, words[sb + 2], frame, [0.0, 0.0], opts);
                    let scale =
                        eval_track_2d(words, off, words[sb + 3], frame, [100.0, 100.0], opts);
                    let rot = eval_track_1d(words, off, words[sb + 4], frame, 0.0, opts);
                    let gop = (eval_track_1d(words, off, words[sb + 5], frame, 100.0, opts) * 0.01)
                        .clamp(0.0, 1.0);
                    let child_xf =
                        xf.mul(Affine2D::from_lottie_transform(anchor, gpos, scale, rot));
                    let child_op = opacity * gop;
                    if child_op > 1e-4 {
                        self.eval_shape_scope(
                            words,
                            off,
                            idx + 1,
                            child_end,
                            frame,
                            child_xf,
                            child_op,
                            active_trim,
                            depth + 1,
                            opts,
                        );
                    }
                }
                LOTTIE_SHAPE_FILL => {
                    if geo_scope_end > geo_scope_start {
                        let rgba = eval_track_color(
                            words,
                            off,
                            words[sb + 1],
                            frame,
                            [0.0, 0.0, 0.0, 1.0],
                            opts,
                        );
                        let fo = (eval_track_1d(words, off, words[sb + 2], frame, 100.0, opts)
                            * 0.01)
                            .clamp(0.0, 1.0);
                        let alpha = ((opacity * fo * rgba[3].clamp(0.0, 1.0) * 255.0).round())
                            .clamp(0.0, 255.0) as u8;
                        if alpha > 0 {
                            let color = ColorRgba::rgba(
                                (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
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
                        let rgba = eval_track_color(
                            words,
                            off,
                            words[sb + 1],
                            frame,
                            [0.0, 0.0, 0.0, 1.0],
                            opts,
                        );
                        let so = (eval_track_1d(words, off, words[sb + 2], frame, 100.0, opts)
                            * 0.01)
                            .clamp(0.0, 1.0);
                        let scale = xf.approx_scale();
                        let width =
                            eval_track_1d(words, off, words[sb + 3], frame, 1.0, opts).max(0.0)
                                * scale;
                        let alpha = ((opacity * so * rgba[3].clamp(0.0, 1.0) * 255.0).round())
                            .clamp(0.0, 255.0) as u8;
                        if alpha > 0 && width > 1e-4 {
                            let color = ColorRgba::rgba(
                                (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                alpha,
                            );
                            let (dash_start, dash_end, dash_offset) = eval_dashes(
                                words,
                                off,
                                words[sb + 8] as usize,
                                words[sb + 9] as usize,
                                words[sb + 4],
                                frame,
                                scale,
                                opts,
                                &mut self.dash_floats,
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
                                    dash_start,
                                    dash_end,
                                    dash_offset,
                                },
                            );
                        }
                    }
                }
                LOTTIE_SHAPE_GRADIENT_FILL => {
                    if geo_scope_end > geo_scope_start {
                        let go = (eval_track_1d(words, off, words[sb + 3], frame, 100.0, opts)
                            * 0.01)
                            .clamp(0.0, 1.0);
                        let eff_op = opacity * go;
                        if eff_op > 1e-4 {
                            let kind = if words[sb + 9] == LOTTIE_GRADIENT_RADIAL {
                                LottieGradientKind::Radial
                            } else {
                                LottieGradientKind::Linear
                            };
                            let (start, end, focal) = eval_gradient_geometry(
                                words,
                                off,
                                kind,
                                words[sb + 1],
                                words[sb + 2],
                                words[sb + 4],
                                words[sb + 5],
                                frame,
                                xf,
                                opts,
                            );
                            let (stop_start, stop_end) = eval_gradient_stops(
                                words,
                                off,
                                words[sb + 8] as usize,
                                frame,
                                eff_op,
                                &mut self.gradient_stops,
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
                                DrawPaint::GradientFill {
                                    kind,
                                    start,
                                    end,
                                    focal,
                                    stop_start,
                                    stop_end,
                                    rule,
                                },
                            );
                        }
                    }
                }
                LOTTIE_SHAPE_GRADIENT_STROKE => {
                    if geo_scope_end > geo_scope_start {
                        let go = (eval_track_1d(words, off, words[sb + 3], frame, 100.0, opts)
                            * 0.01)
                            .clamp(0.0, 1.0);
                        let scale = xf.approx_scale();
                        let width =
                            eval_track_1d(words, off, words[sb + 4], frame, 1.0, opts).max(0.0)
                                * scale;
                        let eff_op = opacity * go;
                        if eff_op > 1e-4 && width > 1e-4 {
                            let flags = words[sb + 11];
                            let kind = if (flags & 2) != 0 {
                                LottieGradientKind::Radial
                            } else {
                                LottieGradientKind::Linear
                            };
                            let (start, end, focal) = eval_gradient_geometry(
                                words,
                                off,
                                kind,
                                words[sb + 1],
                                words[sb + 2],
                                words[sb + 6],
                                words[sb + 7],
                                frame,
                                xf,
                                opts,
                            );
                            let (stop_start, stop_end) = eval_gradient_stops(
                                words,
                                off,
                                words[sb + 8] as usize,
                                frame,
                                eff_op,
                                &mut self.gradient_stops,
                            );
                            let dash_count = ((flags >> 8) & 0xFF) as usize;
                            let (dash_start, dash_end, dash_offset) = eval_dashes(
                                words,
                                off,
                                words[sb + 9] as usize,
                                dash_count,
                                words[sb + 5],
                                frame,
                                scale,
                                opts,
                                &mut self.dash_floats,
                            );
                            let (cap, join, miter_limit) = unpack_stroke_style(words[sb + 10]);
                            self.emit_paint_cmd(
                                geo_scope_start,
                                geo_scope_end,
                                active_trim,
                                DrawPaint::GradientStroke {
                                    kind,
                                    start,
                                    end,
                                    focal,
                                    stop_start,
                                    stop_end,
                                    width,
                                    cap,
                                    join,
                                    miter_limit,
                                    dash_start,
                                    dash_end,
                                    dash_offset,
                                },
                            );
                        }
                    }
                }
                LOTTIE_SHAPE_GROUP_END => {}
                _ => {}
            }
        }

        self.child_indices.truncate(list_base);
        self.geo_cmds.truncate(geo_scope_start);
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_gradient_geometry(
    words: &[u32],
    off: &LottieSectionOffsets,
    kind: LottieGradientKind,
    start_track: u32,
    end_track: u32,
    hl_len_track: u32,
    hl_angle_track: u32,
    frame: f32,
    xf: Affine2D,
    opts: LottieEvalOptions<'_>,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let s_local = eval_track_2d(words, off, start_track, frame, [0.0, 0.0], opts);
    let e_local = eval_track_2d(words, off, end_track, frame, [100.0, 0.0], opts);
    let f_local = if kind == LottieGradientKind::Radial && hl_len_track != LOTTIE_NONE_INDEX {
        let dx = e_local[0] - s_local[0];
        let dy = e_local[1] - s_local[1];
        let radius = (dx * dx + dy * dy).sqrt();
        let hl_pct = eval_track_1d(words, off, hl_len_track, frame, 0.0, opts).clamp(-99.0, 99.0)
            * 0.01;
        if radius > 1e-5 && hl_pct.abs() > 1e-5 {
            let ha_rad = eval_track_1d(words, off, hl_angle_track, frame, 0.0, opts).to_radians();
            let ang = dy.atan2(dx) + ha_rad;
            let (sin, cos) = ang.sin_cos();
            [
                s_local[0] + cos * radius * hl_pct,
                s_local[1] + sin * radius * hl_pct,
            ]
        } else {
            s_local
        }
    } else {
        s_local
    };
    let start = xf.transform_point(s_local[0], s_local[1]);
    let end = xf.transform_point(e_local[0], e_local[1]);
    let mut focal = xf.transform_point(f_local[0], f_local[1]);
    if kind == LottieGradientKind::Radial {
        let radius = (end[0] - start[0]).hypot(end[1] - start[1]);
        let max_focal = radius * 0.99;
        let fx = focal[0] - start[0];
        let fy = focal[1] - start[1];
        let fdist = fx.hypot(fy);
        if fdist > max_focal {
            if fdist > 1e-6 && max_focal > 0.0 {
                let s = max_focal / fdist;
                focal = [start[0] + fx * s, start[1] + fy * s];
            } else {
                focal = start;
            }
        }
    }
    (start, end, focal)
}
