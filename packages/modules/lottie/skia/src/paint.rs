//! Direct Skia canvas painting for evaluated [`LottieEvalScratch`] commands including linear &
//! radial gradients (with radial focal point), dashed strokes, and alpha/inverted-alpha track
//! mattes.

use nativeview_lottie::{
    compute_fit_transform, DrawPaint, GradientStop, LottieEvalScratch, LottieFillRule, LottieFit,
    LottieGradientKind, LottieStrokeCap, LottieStrokeJoin, PathCmd,
};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::gradient::{
    self, interpolation::InPremul, Colors as GradientColors, Gradient, Interpolation,
};
use skia_safe::paint::{Cap, Join};
use skia_safe::{
    BlendMode, Color, Color4f, Matrix, Paint, PaintStyle, PathBuilder, PathEffect, PathFillType,
    Point, Rect, Shader, TileMode,
};

fn build_gradient_shader(
    kind: LottieGradientKind,
    start: [f32; 2],
    end: [f32; 2],
    focal: [f32; 2],
    stops: &[GradientStop],
) -> Option<Shader> {
    if stops.is_empty() {
        return None;
    }
    let count = stops.len().min(32);
    let mut colors = [Color4f::new(0.0, 0.0, 0.0, 0.0); 32];
    let mut positions = [0.0f32; 32];
    for ((col, pos), &s) in colors
        .iter_mut()
        .zip(positions.iter_mut())
        .zip(stops.iter().take(count))
    {
        *col = Color4f::new(
            f32::from(s.color.r) / 255.0,
            f32::from(s.color.g) / 255.0,
            f32::from(s.color.b) / 255.0,
            f32::from(s.color.a) / 255.0,
        );
        *pos = s.offset.clamp(0.0, 1.0);
    }
    let grad = Gradient::new(
        GradientColors::new(&colors[..count], Some(&positions[..count]), TileMode::Clamp, None),
        Interpolation {
            in_premul: InPremul::Yes,
            ..Default::default()
        },
    );
    match kind {
        LottieGradientKind::Linear => {
            let mut e = end;
            if (e[0] - start[0]).hypot(e[1] - start[1]) <= 1e-4 {
                e = [start[0] + 1.0, start[1]];
            }
            gradient::shaders::linear_gradient(
                (Point::new(start[0], start[1]), Point::new(e[0], e[1])),
                &grad,
                None,
            )
        }
        LottieGradientKind::Radial => {
            let radius = (end[0] - start[0]).hypot(end[1] - start[1]).max(1e-4);
            let focal_dist = (focal[0] - start[0]).hypot(focal[1] - start[1]);
            if focal_dist > 1e-4 {
                gradient::shaders::two_point_conical_gradient(
                    (Point::new(focal[0], focal[1]), 0.0),
                    (Point::new(start[0], start[1]), radius),
                    &grad,
                    None,
                )
            } else {
                gradient::shaders::radial_gradient(
                    (Point::new(start[0], start[1]), radius),
                    &grad,
                    None,
                )
            }
        }
    }
}

fn configure_stroke(
    paint: &mut Paint,
    width: f32,
    cap: LottieStrokeCap,
    join: LottieStrokeJoin,
    miter_limit: f32,
    dashes: &[f32],
    dash_offset: f32,
) {
    paint.set_style(PaintStyle::Stroke);
    paint.set_stroke_width(width);
    paint.set_stroke_cap(match cap {
        LottieStrokeCap::Butt => Cap::Butt,
        LottieStrokeCap::Round => Cap::Round,
        LottieStrokeCap::Square => Cap::Square,
    });
    paint.set_stroke_join(match join {
        LottieStrokeJoin::Miter => Join::Miter,
        LottieStrokeJoin::Round => Join::Round,
        LottieStrokeJoin::Bevel => Join::Bevel,
    });
    paint.set_stroke_miter(miter_limit);
    if dashes.len() >= 2 {
        paint.set_path_effect(PathEffect::dash(dashes, dash_offset));
    } else {
        paint.set_path_effect(None);
    }
}

/// Paints evaluated [`LottieEvalScratch`] commands onto `canvas` inside `[0, 0, dst_w, dst_h]`.
pub fn paint_scratch_onto_canvas(
    canvas: &skia_safe::Canvas,
    scratch: &LottieEvalScratch,
    comp_w: f32,
    comp_h: f32,
    dst_w: f32,
    dst_h: f32,
    fit: LottieFit,
) -> bool {
    if scratch.commands().is_empty() {
        return false;
    }
    let xf = compute_fit_transform(comp_w, comp_h, dst_w, dst_h, fit);
    canvas.save();
    canvas.clip_rect(Rect::from_xywh(0.0, 0.0, dst_w, dst_h), None, Some(true));
    let mat = Matrix::new_all(xf.a, xf.c, xf.tx, xf.b, xf.d, xf.ty, 0.0, 0.0, 1.0);
    canvas.concat(&mat);

    let comp_bounds = Rect::from_xywh(0.0, 0.0, comp_w, comp_h);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    let mut open_matte_layers: usize = 0;

    for cmd in scratch.commands() {
        match cmd.paint {
            DrawPaint::BeginMatteLayer => {
                canvas.save_layer(&SaveLayerRec::default().bounds(&comp_bounds));
                open_matte_layers += 1;
                continue;
            }
            DrawPaint::BeginMatteMask { inverted } => {
                let mut matte_paint = Paint::default();
                matte_paint.set_blend_mode(if inverted {
                    BlendMode::DstOut
                } else {
                    BlendMode::DstIn
                });
                canvas.save_layer(
                    &SaveLayerRec::default()
                        .bounds(&comp_bounds)
                        .paint(&matte_paint),
                );
                open_matte_layers += 1;
                continue;
            }
            DrawPaint::EndMatteLayer => {
                if open_matte_layers >= 2 {
                    canvas.restore();
                    canvas.restore();
                    open_matte_layers -= 2;
                }
                continue;
            }
            _ => {}
        }

        let mut pb = PathBuilder::new();
        for &pc in scratch.path_cmds_for(cmd) {
            match pc {
                PathCmd::MoveTo(x, y) => {
                    pb.move_to((x, y));
                }
                PathCmd::LineTo(x, y) => {
                    pb.line_to((x, y));
                }
                PathCmd::CubicTo(x1, y1, x2, y2, x3, y3) => {
                    pb.cubic_to((x1, y1), (x2, y2), (x3, y3));
                }
                PathCmd::Close => {
                    pb.close();
                }
            }
        }
        let mut path = pb.detach();

        match cmd.paint {
            DrawPaint::Fill { color, rule } => {
                path.set_fill_type(match rule {
                    LottieFillRule::NonZero => PathFillType::Winding,
                    LottieFillRule::EvenOdd => PathFillType::EvenOdd,
                });
                paint.set_style(PaintStyle::Fill);
                paint.set_shader(None);
                paint.set_path_effect(None);
                paint.set_color(Color::from_argb(color.a, color.r, color.g, color.b));
                canvas.draw_path(&path, &paint);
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
                paint.set_shader(None);
                paint.set_color(Color::from_argb(color.a, color.r, color.g, color.b));
                configure_stroke(
                    &mut paint,
                    width,
                    cap,
                    join,
                    miter_limit,
                    scratch.dashes_for(dash_start, dash_end),
                    dash_offset,
                );
                canvas.draw_path(&path, &paint);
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
                if let Some(shader) = build_gradient_shader(kind, start, end, focal, stops) {
                    path.set_fill_type(match rule {
                        LottieFillRule::NonZero => PathFillType::Winding,
                        LottieFillRule::EvenOdd => PathFillType::EvenOdd,
                    });
                    paint.set_style(PaintStyle::Fill);
                    paint.set_path_effect(None);
                    paint.set_color(Color::WHITE);
                    paint.set_shader(shader);
                    canvas.draw_path(&path, &paint);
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
                if let Some(shader) = build_gradient_shader(kind, start, end, focal, stops) {
                    paint.set_color(Color::WHITE);
                    paint.set_shader(shader);
                    configure_stroke(
                        &mut paint,
                        width,
                        cap,
                        join,
                        miter_limit,
                        scratch.dashes_for(dash_start, dash_end),
                        dash_offset,
                    );
                    canvas.draw_path(&path, &paint);
                }
            }
            DrawPaint::BeginMatteLayer
            | DrawPaint::BeginMatteMask { .. }
            | DrawPaint::EndMatteLayer => {}
        }
    }

    while open_matte_layers > 0 {
        canvas.restore();
        open_matte_layers -= 1;
    }

    canvas.restore();
    true
}
