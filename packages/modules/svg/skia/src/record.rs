//! Full flat op-stream Skia recorder (`record_svg_picture_with_flags`) for [`SvgPictureView`].
//!
//! Replays every `nv.res.svg_picture` op — path geometry, linear & radial gradients with
//! `Affine2D` transforms and spread modes, stroke dash patterns, nonzero/evenodd clip scopes,
//! and isolated opacity / Gaussian blur / drop-shadow layers — into a resolution-independent
//! `skia_safe::Picture` in `viewBox` space.

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{retained_picture_bytes, to_skia_color};
use nativeview_svg::{
    Affine2D, FillRule, LayerEffect, MAX_SVG_DASH_PAIRS, MAX_SVG_GRADIENT_STOPS,
    MAX_SVG_SCOPE_DEPTH, MorphologyOperator, OpenGradientBuilder, Paint as SvgPaint, PathGradients,
    SpreadMethod, StrokeCap, StrokeJoin, SvgOpVisitor, SvgPictureView, SvgStreamOp,
};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::gradient::{self, Colors as GradientColors, Gradient, Interpolation};
use skia_safe::{
    Canvas, ClipOp, Color, Color4f, ImageFilter, Matrix, Paint, PaintCap, PaintJoin, PaintStyle,
    PathBuilder, PathEffect, PathFillType, Picture, PictureRecorder, Point, Rect, Shader, TileMode,
    image_filters,
};

#[inline]
fn skia_tile_mode(spread: SpreadMethod) -> TileMode {
    match spread {
        SpreadMethod::Pad => TileMode::Clamp,
        SpreadMethod::Reflect => TileMode::Mirror,
        SpreadMethod::Repeat => TileMode::Repeat,
    }
}

#[inline]
fn skia_local_matrix(tr: Affine2D) -> Option<Matrix> {
    if tr.is_identity() {
        None
    } else {
        Some(Matrix::from_affine(&[tr.a, tr.b, tr.c, tr.d, tr.e, tr.f]))
    }
}

/// Computes `PictureRecorder` culling bounds covering `viewBox`, max stroke width, and the
/// maximum cumulative blur + drop-shadow outset across nested `PushLayer` scopes.
fn compute_recording_bounds(picture: SvgPictureView<'_>) -> Option<Rect> {
    let (vx, vy, vw, vh) = picture.view_box();
    let mut max_stroke = 0.0f32;
    let mut pad_stack = [(0.0f32, 0.0f32); MAX_SVG_SCOPE_DEPTH];
    let mut depth = 0usize;
    let mut cur_pad_x = 0.0f32;
    let mut cur_pad_y = 0.0f32;
    let mut max_pad_x = 0.0f32;
    let mut max_pad_y = 0.0f32;

    for op in picture.ops() {
        match op {
            SvgStreamOp::PaintPath { stroke_width, .. } => {
                if stroke_width.is_finite() && stroke_width > max_stroke {
                    max_stroke = stroke_width;
                }
            }
            SvgStreamOp::PushLayer { effect } => {
                let blur_pad = if effect.blur_sigma.is_finite() && effect.blur_sigma > 0.0 {
                    effect.blur_sigma * 3.0
                } else {
                    0.0
                };
                let (morph_x, morph_y) = match effect.morphology {
                    Some(m) if m.is_active() => (m.rx.max(0.0), m.ry.max(0.0)),
                    _ => (0.0, 0.0),
                };
                let (sh_x, sh_y) = match effect.drop_shadow {
                    Some(sh) if sh.color.a > 0 => {
                        let s = if sh.sigma.is_finite() && sh.sigma > 0.0 {
                            sh.sigma * 3.0
                        } else {
                            0.0
                        };
                        let sp = if effect.shadow_spread.is_finite() && effect.shadow_spread > 0.0 {
                            effect.shadow_spread
                        } else {
                            0.0
                        };
                        let dx = if sh.dx.is_finite() { sh.dx.abs() } else { 0.0 };
                        let dy = if sh.dy.is_finite() { sh.dy.abs() } else { 0.0 };
                        (dx + s + sp, dy + s + sp)
                    }
                    _ => (0.0, 0.0),
                };
                let px = blur_pad + morph_x + sh_x;
                let py = blur_pad + morph_y + sh_y;
                if depth < MAX_SVG_SCOPE_DEPTH {
                    pad_stack[depth] = (px, py);
                    depth += 1;
                }
                cur_pad_x += px;
                cur_pad_y += py;
                max_pad_x = max_pad_x.max(cur_pad_x);
                max_pad_y = max_pad_y.max(cur_pad_y);
            }
            SvgStreamOp::PopLayer if depth > 0 => {
                depth -= 1;
                let (px, py) = pad_stack[depth];
                cur_pad_x = (cur_pad_x - px).max(0.0);
                cur_pad_y = (cur_pad_y - py).max(0.0);
            }
            _ => {}
        }
    }

    let bounds =
        Rect::from_xywh(vx, vy, vw, vh).with_outset((max_stroke + max_pad_x, max_stroke + max_pad_y));
    (bounds.is_finite() && !bounds.is_empty()).then_some(bounds)
}

#[derive(Clone, Copy)]
enum GradientSpec {
    Linear {
        spread: SpreadMethod,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        transform: Affine2D,
    },
    Radial {
        spread: SpreadMethod,
        cx: f32,
        cy: f32,
        r: f32,
        fx: f32,
        fy: f32,
        fr: f32,
        transform: Affine2D,
    },
}

struct OpenGradient {
    slot: u32,
    spec: GradientSpec,
    colors: [Color4f; MAX_SVG_GRADIENT_STOPS],
    offsets: [f32; MAX_SVG_GRADIENT_STOPS],
    last_color: ColorRgba,
    len: usize,
}

impl OpenGradient {
    fn new(slot: u32, spec: GradientSpec) -> Self {
        Self {
            slot,
            spec,
            colors: [Color4f::new(0.0, 0.0, 0.0, 0.0); MAX_SVG_GRADIENT_STOPS],
            offsets: [0.0; MAX_SVG_GRADIENT_STOPS],
            last_color: ColorRgba::TRANSPARENT,
            len: 0,
        }
    }

    fn push_stop(&mut self, offset: f32, color: ColorRgba) {
        if self.len < MAX_SVG_GRADIENT_STOPS {
            self.colors[self.len] = Color4f::from(to_skia_color(color));
            self.offsets[self.len] = offset.clamp(0.0, 1.0);
            self.last_color = color;
            self.len += 1;
        }
    }
}

impl OpenGradientBuilder for OpenGradient {
    type Finished = ResolvedGradient;

    fn finish(self) -> (u32, Option<ResolvedGradient>) {
        if self.len < 2 {
            return (self.slot, None);
        }
        let colors = &self.colors[..self.len];
        let offsets = &self.offsets[..self.len];
        let resolved = match self.spec {
            GradientSpec::Linear {
                spread,
                x1,
                y1,
                x2,
                y2,
                transform,
            } => {
                let local_matrix = skia_local_matrix(transform);
                if local_matrix.as_ref().is_some_and(|m| m.invert().is_none()) {
                    None
                } else if (x2 - x1).hypot(y2 - y1) <= 1e-6 {
                    Some(ResolvedGradient::SolidFallback(self.last_color))
                } else {
                    let grad = Gradient::new(
                        GradientColors::new(colors, Some(offsets), skia_tile_mode(spread), None),
                        Interpolation::default(),
                    );
                    gradient::shaders::linear_gradient(
                        (Point::new(x1, y1), Point::new(x2, y2)),
                        &grad,
                        local_matrix.as_ref(),
                    )
                    .map(ResolvedGradient::Shader)
                    .or(Some(ResolvedGradient::SolidFallback(self.last_color)))
                }
            }
            GradientSpec::Radial {
                spread,
                cx,
                cy,
                r,
                fx,
                fy,
                fr,
                transform,
            } => {
                let local_matrix = skia_local_matrix(transform);
                if local_matrix.as_ref().is_some_and(|m| m.invert().is_none()) {
                    None
                } else if r <= 1e-6 && fr <= 1e-6 {
                    Some(ResolvedGradient::SolidFallback(self.last_color))
                } else if (fx - cx).abs() <= 1e-6 && (fy - cy).abs() <= 1e-6 && fr <= 1e-6 {
                    let grad = Gradient::new(
                        GradientColors::new(colors, Some(offsets), skia_tile_mode(spread), None),
                        Interpolation::default(),
                    );
                    gradient::shaders::radial_gradient(
                        (Point::new(cx, cy), r),
                        &grad,
                        local_matrix.as_ref(),
                    )
                    .map(ResolvedGradient::Shader)
                    .or(Some(ResolvedGradient::SolidFallback(self.last_color)))
                } else if (fx - cx).abs() <= 1e-6
                    && (fy - cy).abs() <= 1e-6
                    && (fr - r).abs() <= 1e-6
                {
                    Some(ResolvedGradient::SolidFallback(self.last_color))
                } else {
                    let grad = Gradient::new(
                        GradientColors::new(colors, Some(offsets), skia_tile_mode(spread), None),
                        Interpolation::default(),
                    );
                    gradient::shaders::two_point_conical_gradient(
                        (Point::new(fx, fy), fr),
                        (Point::new(cx, cy), r),
                        &grad,
                        local_matrix.as_ref(),
                    )
                    .map(ResolvedGradient::Shader)
                    .or(Some(ResolvedGradient::SolidFallback(self.last_color)))
                }
            }
        };
        (self.slot, resolved)
    }
}

enum ResolvedGradient {
    Shader(Shader),
    SolidFallback(ColorRgba),
}

fn build_layer_image_filter(effect: LayerEffect) -> Option<ImageFilter> {
    let mut cur: Option<ImageFilter> = None;
    if let Some(m) = effect.morphology
        && m.is_active()
    {
        let rx = if m.rx.is_finite() { m.rx.max(0.0) } else { 0.0 };
        let ry = if m.ry.is_finite() { m.ry.max(0.0) } else { 0.0 };
        cur = match m.operator {
            MorphologyOperator::Dilate => image_filters::dilate((rx, ry), cur, None),
            MorphologyOperator::Erode => image_filters::erode((rx, ry), cur, None),
        };
    }
    if effect.blur_sigma.is_finite() && effect.blur_sigma > 0.0 {
        cur = image_filters::blur(
            (effect.blur_sigma, effect.blur_sigma),
            TileMode::Decal,
            cur,
            None,
        );
    }
    if let Some(sh) = effect.drop_shadow
        && sh.color.a > 0
    {
        let sigma = if sh.sigma.is_finite() && sh.sigma > 0.0 {
            sh.sigma
        } else {
            0.0
        };
        let dx = if sh.dx.is_finite() { sh.dx } else { 0.0 };
        let dy = if sh.dy.is_finite() { sh.dy } else { 0.0 };
        if effect.shadow_spread.is_finite() && effect.shadow_spread != 0.0 {
            let sp = effect.shadow_spread.abs();
            let morphed = if effect.shadow_spread > 0.0 {
                image_filters::dilate((sp, sp), cur.clone(), None)
            } else {
                image_filters::erode((sp, sp), cur.clone(), None)
            };
            let shadow_only = image_filters::drop_shadow_only(
                (dx, dy),
                (sigma, sigma),
                Color4f::from(to_skia_color(sh.color)),
                None,
                morphed,
                None,
            );
            image_filters::merge([shadow_only, cur], None)
        } else {
            image_filters::drop_shadow(
                (dx, dy),
                (sigma, sigma),
                Color4f::from(to_skia_color(sh.color)),
                None,
                cur,
                None,
            )
        }
    } else {
        cur
    }
}

struct SvgRecorder<'c> {
    canvas: &'c Canvas,
    bounds: Rect,
    tint: Option<ColorRgba>,
    fill: Paint,
    stroke: Paint,
    builder: PathBuilder,
    has_cmds: bool,
    grads: PathGradients<OpenGradient>,
    dash_intervals: [f32; MAX_SVG_DASH_PAIRS * 2],
    dash_len: usize,
    dash_offset: f32,
    drew: bool,
    has_current_color: bool,
    path_bytes: usize,
}

impl<'c> SvgRecorder<'c> {
    fn new(canvas: &'c Canvas, bounds: Rect, tint: Option<ColorRgba>) -> Self {
        let mut fill = Paint::default();
        fill.set_anti_alias(true).set_style(PaintStyle::Fill);
        let mut stroke = Paint::default();
        stroke
            .set_anti_alias(true)
            .set_style(PaintStyle::Stroke)
            .set_stroke_cap(PaintCap::Round)
            .set_stroke_join(PaintJoin::Round);
        Self {
            canvas,
            bounds,
            tint,
            fill,
            stroke,
            builder: PathBuilder::new(),
            has_cmds: false,
            grads: PathGradients::default(),
            dash_intervals: [0.0; MAX_SVG_DASH_PAIRS * 2],
            dash_len: 0,
            dash_offset: 0.0,
            drew: false,
            has_current_color: false,
            path_bytes: 0,
        }
    }
}

impl SvgOpVisitor for SvgRecorder<'_> {
    fn on_op(&mut self, op: SvgStreamOp) {
        if !matches!(op, SvgStreamOp::GradientStop { .. }) {
            self.grads.flush_open();
        }
        match op {
            SvgStreamOp::MoveTo(x, y) => {
                self.builder.move_to((x, y));
                self.has_cmds = true;
            }
            SvgStreamOp::LineTo(x, y) => {
                self.builder.line_to((x, y));
                self.has_cmds = true;
            }
            SvgStreamOp::QuadTo(cx, cy, x, y) => {
                self.builder.quad_to((cx, cy), (x, y));
                self.has_cmds = true;
            }
            SvgStreamOp::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                self.builder.cubic_to((c1x, c1y), (c2x, c2y), (x, y));
                self.has_cmds = true;
            }
            SvgStreamOp::Close => {
                self.builder.close();
                self.has_cmds = true;
            }
            SvgStreamOp::BeginLinearGradient {
                slot,
                spread,
                x1,
                y1,
                x2,
                y2,
                transform,
            } => {
                self.grads.open = Some(OpenGradient::new(
                    slot,
                    GradientSpec::Linear {
                        spread,
                        x1,
                        y1,
                        x2,
                        y2,
                        transform,
                    },
                ));
            }
            SvgStreamOp::BeginRadialGradient {
                slot,
                spread,
                cx,
                cy,
                r,
                fx,
                fy,
                fr,
                transform,
            } => {
                self.grads.open = Some(OpenGradient::new(
                    slot,
                    GradientSpec::Radial {
                        spread,
                        cx,
                        cy,
                        r,
                        fx,
                        fy,
                        fr,
                        transform,
                    },
                ));
            }
            SvgStreamOp::GradientStop { offset, color } => {
                if let Some(open) = &mut self.grads.open {
                    open.push_stop(offset, color);
                }
            }
            SvgStreamOp::StrokeDashPair { on, off } => {
                if self.dash_len + 2 <= MAX_SVG_DASH_PAIRS * 2 {
                    self.dash_intervals[self.dash_len] = on;
                    self.dash_intervals[self.dash_len + 1] = off;
                    self.dash_len += 2;
                }
            }
            SvgStreamOp::StrokeDashOffset(offset) => {
                self.dash_offset = offset;
            }
            SvgStreamOp::PushClip { fill_rule } => {
                let has_cmds = core::mem::take(&mut self.has_cmds);
                self.builder.set_fill_type(match fill_rule {
                    FillRule::NonZero => PathFillType::Winding,
                    FillRule::EvenOdd => PathFillType::EvenOdd,
                });
                let path = self.builder.snapshot();
                self.builder.reset();
                self.canvas.save();
                if has_cmds && path.is_finite() {
                    self.path_bytes = self.path_bytes.saturating_add(path.approximate_bytes_used());
                    self.canvas.clip_path(&path, ClipOp::Intersect, true);
                }
            }
            SvgStreamOp::PopClip => {
                self.canvas.restore();
            }
            SvgStreamOp::PushLayer { effect } => {
                let mut layer_paint = Paint::default();
                layer_paint.set_alpha_f(effect.opacity.clamp(0.0, 1.0));
                if let Some(filter) = build_layer_image_filter(effect) {
                    layer_paint.set_image_filter(filter);
                }
                let rec = SaveLayerRec::default()
                    .bounds(&self.bounds)
                    .paint(&layer_paint);
                self.canvas.save_layer(&rec);
            }
            SvgStreamOp::PopLayer => {
                self.canvas.restore();
            }
            SvgStreamOp::PaintPath {
                fill,
                stroke,
                stroke_width,
                stroke_cap,
                stroke_join,
                fill_rule,
                fill_gradient,
                stroke_gradient,
                ..
            } => {
                let has_cmds = core::mem::take(&mut self.has_cmds);
                let fill_grad = self.grads.fill.take();
                let stroke_grad = self.grads.stroke.take();
                let dash_len = core::mem::take(&mut self.dash_len);
                let dash_offset = core::mem::take(&mut self.dash_offset);

                self.has_current_color |= fill.is_some_and(SvgPaint::is_current_color)
                    || stroke.is_some_and(SvgPaint::is_current_color);

                self.builder.set_fill_type(match fill_rule {
                    FillRule::NonZero => PathFillType::Winding,
                    FillRule::EvenOdd => PathFillType::EvenOdd,
                });
                let path = self.builder.snapshot();
                self.builder.reset();

                if !has_cmds || !path.is_finite() {
                    return;
                }

                let fill_color = (!fill_gradient)
                    .then(|| fill.map(|p| p.resolve(self.tint)).filter(|c| c.a > 0))
                    .flatten();
                let has_fill = fill_color.is_some()
                    || (fill_gradient
                        && matches!(
                            fill_grad,
                            Some(ResolvedGradient::Shader(_))
                                | Some(ResolvedGradient::SolidFallback(ColorRgba { a: 1..=255, .. }))
                        ));

                let valid_stroke_w = stroke_width.is_finite() && stroke_width > 0.0;
                let stroke_color = (valid_stroke_w && !stroke_gradient)
                    .then(|| stroke.map(|p| p.resolve(self.tint)).filter(|c| c.a > 0))
                    .flatten();
                let has_stroke = valid_stroke_w
                    && (stroke_color.is_some()
                        || (stroke_gradient
                            && matches!(
                                stroke_grad,
                                Some(ResolvedGradient::Shader(_))
                                    | Some(ResolvedGradient::SolidFallback(ColorRgba {
                                        a: 1..=255,
                                        ..
                                    }))
                            )));

                if !has_fill && !has_stroke {
                    return;
                }

                self.path_bytes = self.path_bytes.saturating_add(path.approximate_bytes_used());

                if has_fill {
                    if fill_gradient {
                        match fill_grad {
                            Some(ResolvedGradient::Shader(shader)) => {
                                // Reset alpha to opaque so a previous translucent solid fill never dims the shader.
                                self.fill.set_color(Color::WHITE);
                                self.fill.set_shader(shader);
                                self.canvas.draw_path(&path, &self.fill);
                                self.fill.set_shader(None);
                                self.drew = true;
                            }
                            Some(ResolvedGradient::SolidFallback(color)) if color.a > 0 => {
                                self.fill.set_shader(None);
                                self.fill.set_color(to_skia_color(color));
                                self.canvas.draw_path(&path, &self.fill);
                                self.drew = true;
                            }
                            _ => {}
                        }
                    } else if let Some(color) = fill_color {
                        self.fill.set_shader(None);
                        self.fill.set_color(to_skia_color(color));
                        self.canvas.draw_path(&path, &self.fill);
                        self.drew = true;
                    }
                }

                if has_stroke {
                    self.stroke
                        .set_stroke_width(stroke_width)
                        .set_stroke_cap(match stroke_cap {
                            StrokeCap::Round => PaintCap::Round,
                            StrokeCap::Butt => PaintCap::Butt,
                            StrokeCap::Square => PaintCap::Square,
                        })
                        .set_stroke_join(match stroke_join {
                            StrokeJoin::Round => PaintJoin::Round,
                            StrokeJoin::Miter => PaintJoin::Miter,
                            StrokeJoin::Bevel => PaintJoin::Bevel,
                        });
                    if dash_len > 0 {
                        self.stroke.set_path_effect(PathEffect::dash(
                            &self.dash_intervals[..dash_len],
                            dash_offset,
                        ));
                    } else {
                        self.stroke.set_path_effect(None);
                    }
                    if stroke_gradient {
                        match stroke_grad {
                            Some(ResolvedGradient::Shader(shader)) => {
                                self.stroke.set_color(Color::WHITE);
                                self.stroke.set_shader(shader);
                                self.canvas.draw_path(&path, &self.stroke);
                                self.drew = true;
                            }
                            Some(ResolvedGradient::SolidFallback(color)) if color.a > 0 => {
                                self.stroke.set_shader(None);
                                self.stroke.set_color(to_skia_color(color));
                                self.canvas.draw_path(&path, &self.stroke);
                                self.drew = true;
                            }
                            _ => {}
                        }
                    } else if let Some(color) = stroke_color {
                        self.stroke.set_shader(None);
                        self.stroke.set_color(to_skia_color(color));
                        self.canvas.draw_path(&path, &self.stroke);
                        self.drew = true;
                    }
                    // Clear shader and dash effect so state never leaks onto subsequent shapes.
                    self.stroke.set_shader(None);
                    self.stroke.set_path_effect(None);
                }
            }
        }
    }
}

pub(crate) fn record_svg_picture_with_flags(
    picture: SvgPictureView<'_>,
    tint: Option<ColorRgba>,
) -> Option<(Picture, usize, bool)> {
    let bounds = compute_recording_bounds(picture)?;
    let mut recorder = PictureRecorder::new();
    let canvas = recorder.begin_recording(bounds, false);
    let mut visitor = SvgRecorder::new(canvas, bounds, tint);
    picture.visit_ops(&mut visitor);
    let drew = visitor.drew;
    let has_current_color = visitor.has_current_color;
    let path_bytes = visitor.path_bytes;
    let recorded = recorder.finish_recording_as_picture(Some(&bounds))?;
    drew.then(|| {
        let bytes = retained_picture_bytes(&recorded, path_bytes);
        (recorded, bytes, has_current_color)
    })
}
