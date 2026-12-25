//! Canvas2D drawing engine for [`LottieEvalScratch`] supporting solid/gradient fills and strokes,
//! dashed strokes, and cached offscreen scratch canvases for track mattes (zero per-frame DOM
//! allocations).

use nativeview_abi::ColorRgba;
use nativeview_lottie::policy::LOTTIE_MAX_MATTE_DEPTH;
use nativeview_lottie::{
    compute_fit_transform, Affine2D, DrawPaint, GradientStop, LottieEvalScratch, LottieFillRule,
    LottieFit, LottieGradientKind, LottieStrokeCap, LottieStrokeJoin, PathCmd,
};
use wasm_bindgen::JsCast;
use web_sys::{CanvasGradient, CanvasRenderingContext2d, CanvasWindingRule, HtmlCanvasElement};

pub(crate) struct MatteScratch {
    content_canvas: HtmlCanvasElement,
    content_ctx: CanvasRenderingContext2d,
    mask_canvas: HtmlCanvasElement,
    mask_ctx: CanvasRenderingContext2d,
    content_had_dash: bool,
    mask_had_dash: bool,
    w: u32,
    h: u32,
}

impl MatteScratch {
    fn create(w: u32, h: u32) -> Option<Self> {
        let doc = web_sys::window()?.document()?;
        let make = |w: u32, h: u32| -> Option<(HtmlCanvasElement, CanvasRenderingContext2d)> {
            let el = doc
                .create_element("canvas")
                .ok()?
                .dyn_into::<HtmlCanvasElement>()
                .ok()?;
            el.set_width(w);
            el.set_height(h);
            let ctx = el
                .get_context("2d")
                .ok()
                .flatten()?
                .dyn_into::<CanvasRenderingContext2d>()
                .ok()?;
            Some((el, ctx))
        };
        let (content_canvas, content_ctx) = make(w, h)?;
        let (mask_canvas, mask_ctx) = make(w, h)?;
        Some(Self {
            content_canvas,
            content_ctx,
            mask_canvas,
            mask_ctx,
            content_had_dash: false,
            mask_had_dash: false,
            w,
            h,
        })
    }

    fn prepare(&mut self, w: u32, h: u32, xf: Affine2D, dpr: f64) {
        if self.w != w || self.h != h {
            self.content_canvas.set_width(w);
            self.content_canvas.set_height(h);
            self.mask_canvas.set_width(w);
            self.mask_canvas.set_height(h);
            self.content_had_dash = false;
            self.mask_had_dash = false;
            self.w = w;
            self.h = h;
        }
        for c in [&self.content_ctx, &self.mask_ctx] {
            let _ = c.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
            let _ = c.set_global_composite_operation("source-over");
            c.clear_rect(0.0, 0.0, f64::from(w), f64::from(h));
            let _ = c.set_transform(
                f64::from(xf.a) * dpr,
                f64::from(xf.b) * dpr,
                f64::from(xf.c) * dpr,
                f64::from(xf.d) * dpr,
                f64::from(xf.tx) * dpr,
                f64::from(xf.ty) * dpr,
            );
        }
    }
}

thread_local! {
    static EMPTY_DASH_ARRAY: js_sys::Array = js_sys::Array::new();
}

#[inline]
fn rgba_css(c: ColorRgba) -> String {
    format!(
        "rgba({},{},{},{:.4})",
        c.r,
        c.g,
        c.b,
        f32::from(c.a) / 255.0
    )
}

fn build_canvas_gradient(
    ctx: &CanvasRenderingContext2d,
    kind: LottieGradientKind,
    start: [f32; 2],
    end: [f32; 2],
    focal: [f32; 2],
    stops: &[GradientStop],
) -> Option<CanvasGradient> {
    if stops.is_empty() {
        return None;
    }
    let grad = match kind {
        LottieGradientKind::Linear => {
            let eff_end = if (end[0] - start[0]).hypot(end[1] - start[1]) <= 1e-4 {
                [start[0] + 1.0, start[1]]
            } else {
                end
            };
            ctx.create_linear_gradient(
                f64::from(start[0]),
                f64::from(start[1]),
                f64::from(eff_end[0]),
                f64::from(eff_end[1]),
            )
        }
        LottieGradientKind::Radial => {
            let radius = (end[0] - start[0]).hypot(end[1] - start[1]).max(1e-4);
            ctx.create_radial_gradient(
                f64::from(focal[0]),
                f64::from(focal[1]),
                0.0,
                f64::from(start[0]),
                f64::from(start[1]),
                f64::from(radius),
            )
            .ok()?
        }
    };
    for stop in stops {
        let _ = grad.add_color_stop(stop.offset.clamp(0.0, 1.0), &rgba_css(stop.color));
    }
    Some(grad)
}

#[allow(clippy::too_many_arguments)]
fn apply_stroke_style(
    ctx: &CanvasRenderingContext2d,
    width: f32,
    cap: LottieStrokeCap,
    join: LottieStrokeJoin,
    miter_limit: f32,
    dashes: &[f32],
    dash_offset: f32,
    last_had_dash: &mut bool,
) {
    ctx.set_line_width(f64::from(width));
    ctx.set_line_cap(match cap {
        LottieStrokeCap::Butt => "butt",
        LottieStrokeCap::Round => "round",
        LottieStrokeCap::Square => "square",
    });
    ctx.set_line_join(match join {
        LottieStrokeJoin::Miter => "miter",
        LottieStrokeJoin::Round => "round",
        LottieStrokeJoin::Bevel => "bevel",
    });
    ctx.set_miter_limit(f64::from(miter_limit));
    if dashes.is_empty() {
        if *last_had_dash {
            EMPTY_DASH_ARRAY.with(|empty| {
                let _ = ctx.set_line_dash(empty);
            });
            ctx.set_line_dash_offset(0.0);
            *last_had_dash = false;
        }
    } else {
        let arr = js_sys::Array::new();
        for &d in dashes {
            arr.push(&wasm_bindgen::JsValue::from_f64(f64::from(d)));
        }
        let _ = ctx.set_line_dash(&arr);
        ctx.set_line_dash_offset(f64::from(dash_offset));
        *last_had_dash = true;
    }
}

#[derive(Clone, Copy)]
struct MatteFrame {
    pool_idx: usize,
    in_mask: bool,
    inverted: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_scratch_to_canvas(
    main_ctx: &CanvasRenderingContext2d,
    matte_pool: &mut Vec<MatteScratch>,
    scratch: &LottieEvalScratch,
    comp_w: f32,
    comp_h: f32,
    css_w: f32,
    css_h: f32,
    bw: u32,
    bh: u32,
    dpr: f64,
    fit: LottieFit,
) {
    let _ = main_ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    let _ = main_ctx.set_global_composite_operation("source-over");
    main_ctx.clear_rect(0.0, 0.0, f64::from(bw), f64::from(bh));

    if scratch.commands().is_empty() {
        return;
    }

    let xf = compute_fit_transform(comp_w, comp_h, css_w, css_h, fit);
    let _ = main_ctx.set_transform(
        f64::from(xf.a) * dpr,
        f64::from(xf.b) * dpr,
        f64::from(xf.c) * dpr,
        f64::from(xf.d) * dpr,
        f64::from(xf.tx) * dpr,
        f64::from(xf.ty) * dpr,
    );

    let mut active_mattes = [MatteFrame {
        pool_idx: 0,
        in_mask: false,
        inverted: false,
    }; LOTTIE_MAX_MATTE_DEPTH];
    let mut active_len: usize = 0;
    let mut skip_depth: usize = 0;
    let mut skip_mask_depth: usize = 0;
    let mut main_had_dash = false;

    for cmd in scratch.commands() {
        match cmd.paint {
            DrawPaint::BeginMatteLayer => {
                if skip_depth > 0 || active_len >= LOTTIE_MAX_MATTE_DEPTH {
                    skip_depth += 1;
                    continue;
                }
                let pool_idx = active_len;
                if pool_idx >= matte_pool.len() {
                    if let Some(m) = MatteScratch::create(bw, bh) {
                        matte_pool.push(m);
                    } else {
                        skip_depth = 1;
                        continue;
                    }
                }
                matte_pool[pool_idx].prepare(bw, bh, xf, dpr);
                active_mattes[active_len] = MatteFrame {
                    pool_idx,
                    in_mask: false,
                    inverted: false,
                };
                active_len += 1;
                continue;
            }
            DrawPaint::BeginMatteMask { inverted } => {
                if skip_depth > 0 {
                    if skip_mask_depth == 0 {
                        skip_mask_depth = skip_depth;
                    }
                    continue;
                }
                if active_len > 0 {
                    let top = &mut active_mattes[active_len - 1];
                    top.in_mask = true;
                    top.inverted = inverted;
                }
                continue;
            }
            DrawPaint::EndMatteLayer => {
                if skip_depth > 0 {
                    if skip_depth == skip_mask_depth {
                        skip_mask_depth = 0;
                    }
                    skip_depth -= 1;
                    continue;
                }
                if active_len > 0 {
                    active_len -= 1;
                    let top = active_mattes[active_len];
                    let scratch_layer = &matte_pool[top.pool_idx];
                    scratch_layer.content_ctx.save();
                    let _ = scratch_layer
                        .content_ctx
                        .set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
                    let op = if top.inverted {
                        "destination-out"
                    } else {
                        "destination-in"
                    };
                    let _ = scratch_layer.content_ctx.set_global_composite_operation(op);
                    let _ = scratch_layer
                        .content_ctx
                        .draw_image_with_html_canvas_element(&scratch_layer.mask_canvas, 0.0, 0.0);
                    scratch_layer.content_ctx.restore();

                    let parent_ctx = if active_len > 0 {
                        let p = active_mattes[active_len - 1];
                        if p.in_mask {
                            &matte_pool[p.pool_idx].mask_ctx
                        } else {
                            &matte_pool[p.pool_idx].content_ctx
                        }
                    } else {
                        main_ctx
                    };
                    parent_ctx.save();
                    let _ = parent_ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
                    let _ = parent_ctx.set_global_composite_operation("source-over");
                    let _ = parent_ctx.draw_image_with_html_canvas_element(
                        &scratch_layer.content_canvas,
                        0.0,
                        0.0,
                    );
                    parent_ctx.restore();
                }
                continue;
            }
            _ => {}
        }

        if skip_mask_depth > 0 {
            continue;
        }

        let (ctx, had_dash): (&CanvasRenderingContext2d, &mut bool) = if active_len > 0 {
            let top = active_mattes[active_len - 1];
            let layer = &mut matte_pool[top.pool_idx];
            if top.in_mask {
                (&layer.mask_ctx, &mut layer.mask_had_dash)
            } else {
                (&layer.content_ctx, &mut layer.content_had_dash)
            }
        } else {
            (main_ctx, &mut main_had_dash)
        };

        ctx.begin_path();
        for &pc in scratch.path_cmds_for(cmd) {
            match pc {
                PathCmd::MoveTo(x, y) => ctx.move_to(f64::from(x), f64::from(y)),
                PathCmd::LineTo(x, y) => ctx.line_to(f64::from(x), f64::from(y)),
                PathCmd::CubicTo(x1, y1, x2, y2, x3, y3) => ctx.bezier_curve_to(
                    f64::from(x1),
                    f64::from(y1),
                    f64::from(x2),
                    f64::from(y2),
                    f64::from(x3),
                    f64::from(y3),
                ),
                PathCmd::Close => ctx.close_path(),
            }
        }

        match cmd.paint {
            DrawPaint::Fill { color, rule } => {
                ctx.set_fill_style_str(&rgba_css(color));
                let wr = match rule {
                    LottieFillRule::NonZero => CanvasWindingRule::Nonzero,
                    LottieFillRule::EvenOdd => CanvasWindingRule::Evenodd,
                };
                ctx.fill_with_canvas_winding_rule(wr);
            }
            DrawPaint::Stroke {
                color,
                width,
                cap,
                join,
                miter_limit,
                dash_start,
                dash_end,
                dash_offset,
            } => {
                ctx.set_stroke_style_str(&rgba_css(color));
                apply_stroke_style(
                    ctx,
                    width,
                    cap,
                    join,
                    miter_limit,
                    scratch.dashes_for(dash_start, dash_end),
                    dash_offset,
                    had_dash,
                );
                ctx.stroke();
            }
            DrawPaint::GradientFill {
                kind,
                start,
                end,
                focal,
                stop_start,
                stop_end,
                rule,
            } => {
                let stops = scratch.gradient_stops_for(stop_start, stop_end);
                if let Some(grad) = build_canvas_gradient(ctx, kind, start, end, focal, stops) {
                    ctx.set_fill_style_canvas_gradient(&grad);
                    let wr = match rule {
                        LottieFillRule::NonZero => CanvasWindingRule::Nonzero,
                        LottieFillRule::EvenOdd => CanvasWindingRule::Evenodd,
                    };
                    ctx.fill_with_canvas_winding_rule(wr);
                }
            }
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
            } => {
                let stops = scratch.gradient_stops_for(stop_start, stop_end);
                if let Some(grad) = build_canvas_gradient(ctx, kind, start, end, focal, stops) {
                    ctx.set_stroke_style_canvas_gradient(&grad);
                    apply_stroke_style(
                        ctx,
                        width,
                        cap,
                        join,
                        miter_limit,
                        scratch.dashes_for(dash_start, dash_end),
                        dash_offset,
                        had_dash,
                    );
                    ctx.stroke();
                }
            }
            DrawPaint::BeginMatteLayer
            | DrawPaint::BeginMatteMask { .. }
            | DrawPaint::EndMatteLayer => {}
        }
    }

    if main_had_dash {
        EMPTY_DASH_ARRAY.with(|empty| {
            let _ = main_ctx.set_line_dash(empty);
        });
        main_ctx.set_line_dash_offset(0.0);
    }
}
