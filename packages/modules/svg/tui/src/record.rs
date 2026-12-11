//! `tiny-skia` flat op-stream replay for [`SvgPictureView`].
//!
//! Replays every `nv.res.svg_picture` op via [`SvgPictureView::visit_ops`] onto a `tiny-skia`
//! [`Pixmap`]: quadratic and cubic Bézier paths, winding/even-odd fill rules, solid and
//! `currentColor` paints, linear and two-point radial gradients with `Affine2D` transforms,
//! stroked dash patterns, nested clip masks, and isolated opacity layers.

use nativeview_abi::ColorRgba;
use nativeview_svg::{
    view_box_transform, Affine2D, FillRule as SvgFillRule, LayerEffect, Paint as SvgPaint,
    SpreadMethod, StrokeCap, StrokeJoin, SvgOpVisitor, SvgPictureView, SvgStreamOp,
    GRADIENT_SLOT_FILL, MAX_SVG_DASH_PAIRS, MAX_SVG_GRADIENT_STOPS, MAX_SVG_SCOPE_DEPTH,
};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient,
    Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Point, PremultipliedColorU8, RadialGradient,
    Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

/// Upper pixel edge cap for a single terminal SVG surface.
pub(crate) const MAX_TUI_SVG_EDGE: u32 = 2048;

#[inline]
fn to_skia_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

#[inline]
fn to_spread_mode(spread: SpreadMethod) -> SpreadMode {
    match spread {
        SpreadMethod::Pad => SpreadMode::Pad,
        SpreadMethod::Reflect => SpreadMode::Reflect,
        SpreadMethod::Repeat => SpreadMode::Repeat,
    }
}

#[inline]
fn to_fill_rule(rule: SvgFillRule) -> FillRule {
    match rule {
        SvgFillRule::NonZero => FillRule::Winding,
        SvgFillRule::EvenOdd => FillRule::EvenOdd,
    }
}

#[inline]
fn to_line_cap(cap: StrokeCap) -> LineCap {
    match cap {
        StrokeCap::Butt => LineCap::Butt,
        StrokeCap::Round => LineCap::Round,
        StrokeCap::Square => LineCap::Square,
    }
}

#[inline]
fn to_line_join(join: StrokeJoin) -> LineJoin {
    match join {
        StrokeJoin::Miter => LineJoin::Miter,
        StrokeJoin::Round => LineJoin::Round,
        StrokeJoin::Bevel => LineJoin::Bevel,
    }
}

#[inline]
fn to_transform(tr: Affine2D) -> Transform {
    Transform::from_row(tr.a, tr.b, tr.c, tr.d, tr.e, tr.f)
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
    stops: [GradientStop; MAX_SVG_GRADIENT_STOPS],
    last_color: ColorRgba,
    len: usize,
}

impl OpenGradient {
    fn new(slot: u32, spec: GradientSpec) -> Self {
        Self {
            slot,
            spec,
            stops: [GradientStop::new(0.0, Color::TRANSPARENT); MAX_SVG_GRADIENT_STOPS],
            last_color: ColorRgba::TRANSPARENT,
            len: 0,
        }
    }

    fn push_stop(&mut self, offset: f32, color: ColorRgba) {
        if self.len < MAX_SVG_GRADIENT_STOPS {
            self.stops[self.len] =
                GradientStop::new(offset.clamp(0.0, 1.0), to_skia_color(color));
            self.last_color = color;
            self.len += 1;
        }
    }

    fn finish(self) -> (u32, Option<Shader<'static>>) {
        if self.len < 2 {
            return (self.slot, None);
        }
        let stops = self.stops[..self.len].to_vec();
        let fallback = Some(Shader::SolidColor(to_skia_color(self.last_color)));
        let shader = match self.spec {
            GradientSpec::Linear {
                spread,
                x1,
                y1,
                x2,
                y2,
                transform,
            } => {
                let local = to_transform(transform);
                if local.invert().is_none() {
                    None
                } else if (x2 - x1).hypot(y2 - y1) <= 1e-6 {
                    fallback
                } else {
                    LinearGradient::new(
                        Point::from_xy(x1, y1),
                        Point::from_xy(x2, y2),
                        stops,
                        to_spread_mode(spread),
                        local,
                    )
                    .or(fallback)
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
                let local = to_transform(transform);
                if local.invert().is_none() {
                    None
                } else if (r <= 1e-6 && fr <= 1e-6)
                    || ((fx - cx).abs() <= 1e-6
                        && (fy - cy).abs() <= 1e-6
                        && (fr - r).abs() <= 1e-6)
                {
                    fallback
                } else {
                    RadialGradient::new(
                        Point::from_xy(fx, fy),
                        fr.max(0.0),
                        Point::from_xy(cx, cy),
                        r.max(0.0),
                        stops,
                        to_spread_mode(spread),
                        local,
                    )
                    .or(fallback)
                }
            }
        };
        (self.slot, shader)
    }
}

struct LayerScope {
    pixmap: Pixmap,
    effect: LayerEffect,
}

/// Output of rendering an [`SvgPictureView`] via `tiny-skia`.
pub(crate) struct RenderedSvg {
    pub rgba: Vec<u8>,
    pub has_current_color: bool,
}

/// Renders `picture` into a straight-alpha RGBA8 buffer of `px_w × px_h` pixels using `tiny-skia`.
///
/// Returns `None` when the `viewBox` or target dimensions are degenerate.
pub(crate) fn render_svg_picture_rgba(
    picture: SvgPictureView<'_>,
    px_w: u32,
    px_h: u32,
    tint: Option<ColorRgba>,
    mirror_rtl: bool,
) -> Option<RenderedSvg> {
    let px_w = px_w.clamp(1, MAX_TUI_SVG_EDGE);
    let px_h = px_h.clamp(1, MAX_TUI_SVG_EDGE);
    let (scale, ox, oy) = view_box_transform(
        picture.view_box(),
        0.0,
        0.0,
        px_w as f32,
        px_h as f32,
    )?;

    let mut base_ts = Transform::from_row(scale, 0.0, 0.0, scale, ox, oy);
    if mirror_rtl {
        base_ts = base_ts.post_scale(-1.0, 1.0).post_translate(px_w as f32, 0.0);
    }

    let pixmap = Pixmap::new(px_w, px_h)?;
    let mut visitor = TinySkiaSvgVisitor::new(pixmap, base_ts, tint);
    picture.visit_ops(&mut visitor);
    visitor.unwind_layers();

    let mut rgba = vec![0u8; (px_w as usize) * (px_h as usize) * 4];
    demultiply_into(visitor.root.data(), &mut rgba);
    Some(RenderedSvg {
        rgba,
        has_current_color: visitor.has_current_color,
    })
}

struct TinySkiaSvgVisitor {
    root: Pixmap,
    layers: Vec<LayerScope>,
    clips: Vec<Option<Mask>>,
    transform: Transform,
    tint: Option<ColorRgba>,
    builder: PathBuilder,
    has_cmds: bool,
    open_grad: Option<OpenGradient>,
    fill_grad: Option<Shader<'static>>,
    stroke_grad: Option<Shader<'static>>,
    dash_intervals: [f32; MAX_SVG_DASH_PAIRS * 2],
    dash_len: usize,
    dash_offset: f32,
    has_current_color: bool,
}

impl TinySkiaSvgVisitor {
    fn new(root: Pixmap, transform: Transform, tint: Option<ColorRgba>) -> Self {
        Self {
            root,
            layers: Vec::new(),
            clips: Vec::new(),
            transform,
            tint,
            builder: PathBuilder::new(),
            has_cmds: false,
            open_grad: None,
            fill_grad: None,
            stroke_grad: None,
            dash_intervals: [0.0; MAX_SVG_DASH_PAIRS * 2],
            dash_len: 0,
            dash_offset: 0.0,
            has_current_color: false,
        }
    }

    fn flush_open_gradient(&mut self) {
        if let Some(open) = self.open_grad.take() {
            let (slot, shader) = open.finish();
            if slot == GRADIENT_SLOT_FILL {
                self.fill_grad = shader;
            } else {
                self.stroke_grad = shader;
            }
        }
    }

    fn active_pixmap_mut(&mut self) -> &mut Pixmap {
        match self.layers.last_mut() {
            Some(scope) => &mut scope.pixmap,
            None => &mut self.root,
        }
    }

    fn active_mask(&self) -> Option<&Mask> {
        self.clips.last().and_then(|m| m.as_ref())
    }

    fn unwind_layers(&mut self) {
        while !self.layers.is_empty() {
            self.pop_layer();
        }
    }

    fn pop_layer(&mut self) {
        let Some(scope) = self.layers.pop() else {
            return;
        };
        let opacity = if scope.effect.opacity.is_finite() {
            scope.effect.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if opacity <= 0.0 {
            return;
        }
        let target = match self.layers.last_mut() {
            Some(parent) => &mut parent.pixmap,
            None => &mut self.root,
        };
        let mask = self.clips.last().and_then(|m| m.as_ref());

        // Draw optional drop-shadow copy shifted by `(dx, dy)` before the foreground layer.
        if let Some(sh) = scope.effect.drop_shadow
            && sh.color.a > 0
            && let Some(mut shadow_pm) = Pixmap::new(scope.pixmap.width(), scope.pixmap.height())
        {
            tint_pixmap_alpha(&scope.pixmap, sh.color, &mut shadow_pm);
            let dx = if sh.dx.is_finite() {
                (sh.dx * self.transform.sx).round() as i32
            } else {
                0
            };
            let dy = if sh.dy.is_finite() {
                (sh.dy * self.transform.sy).round() as i32
            } else {
                0
            };
            let paint = PixmapPaint {
                opacity,
                blend_mode: BlendMode::SourceOver,
                quality: FilterQuality::Bilinear,
            };
            target.draw_pixmap(
                dx,
                dy,
                shadow_pm.as_ref(),
                &paint,
                Transform::identity(),
                mask,
            );
        }

        let paint = PixmapPaint {
            opacity,
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        target.draw_pixmap(
            0,
            0,
            scope.pixmap.as_ref(),
            &paint,
            Transform::identity(),
            mask,
        );
    }
}

impl SvgOpVisitor for TinySkiaSvgVisitor {
    fn on_op(&mut self, op: SvgStreamOp) {
        if !matches!(op, SvgStreamOp::GradientStop { .. }) {
            self.flush_open_gradient();
        }
        match op {
            SvgStreamOp::MoveTo(x, y) => {
                self.builder.move_to(x, y);
                self.has_cmds = true;
            }
            SvgStreamOp::LineTo(x, y) => {
                self.builder.line_to(x, y);
                self.has_cmds = true;
            }
            SvgStreamOp::QuadTo(cx, cy, x, y) => {
                self.builder.quad_to(cx, cy, x, y);
                self.has_cmds = true;
            }
            SvgStreamOp::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                self.builder.cubic_to(c1x, c1y, c2x, c2y, x, y);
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
                self.open_grad = Some(OpenGradient::new(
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
                self.open_grad = Some(OpenGradient::new(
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
                if let Some(open) = &mut self.open_grad {
                    open.push_stop(offset, color);
                }
            }
            SvgStreamOp::StrokeDashPair { on, off } => {
                if self.dash_len + 2 <= self.dash_intervals.len() {
                    self.dash_intervals[self.dash_len] = on.max(0.0);
                    self.dash_intervals[self.dash_len + 1] = off.max(0.0);
                    self.dash_len += 2;
                }
            }
            SvgStreamOp::StrokeDashOffset(offset) => {
                if offset.is_finite() {
                    self.dash_offset = offset;
                }
            }
            SvgStreamOp::PushClip { fill_rule } => {
                let pb = core::mem::replace(&mut self.builder, PathBuilder::new());
                let had_cmds = core::mem::replace(&mut self.has_cmds, false);
                if self.clips.len() >= MAX_SVG_SCOPE_DEPTH {
                    return;
                }
                let w = self.root.width();
                let h = self.root.height();
                let next_mask = if had_cmds
                    && let Some(path) = pb.finish()
                {
                    if let Some(parent) = self.active_mask() {
                        let mut combined = parent.clone();
                        combined.intersect_path(&path, to_fill_rule(fill_rule), true, self.transform);
                        Some(combined)
                    } else if let Some(mut fresh) = Mask::new(w, h) {
                        fresh.fill_path(&path, to_fill_rule(fill_rule), true, self.transform);
                        Some(fresh)
                    } else {
                        None
                    }
                } else {
                    // Empty clip masks out everything inside the scope.
                    Mask::new(w, h)
                };
                self.clips.push(next_mask);
            }
            SvgStreamOp::PopClip => {
                self.clips.pop();
            }
            SvgStreamOp::PushLayer { effect } => {
                if self.layers.len() >= MAX_SVG_SCOPE_DEPTH {
                    return;
                }
                if let Some(pm) = Pixmap::new(self.root.width(), self.root.height()) {
                    self.layers.push(LayerScope { pixmap: pm, effect });
                }
            }
            SvgStreamOp::PopLayer => {
                self.pop_layer();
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
                let pb = core::mem::replace(&mut self.builder, PathBuilder::new());
                let had_cmds = core::mem::replace(&mut self.has_cmds, false);
                let fill_grad = self.fill_grad.take();
                let stroke_grad = self.stroke_grad.take();
                let dash_len = core::mem::replace(&mut self.dash_len, 0);
                let dash_offset = core::mem::replace(&mut self.dash_offset, 0.0);

                if !had_cmds {
                    return;
                }
                let Some(path) = pb.finish() else {
                    return;
                };

                if let Some(p) = fill
                    && p.is_current_color()
                {
                    self.has_current_color = true;
                }
                if let Some(p) = stroke
                    && p.is_current_color()
                {
                    self.has_current_color = true;
                }

                let fill_shader: Option<Shader<'static>> = if fill_gradient {
                    fill_grad
                } else {
                    fill.and_then(|p| resolve_solid_shader(p, self.tint))
                };
                let stroke_shader: Option<Shader<'static>> = if stroke_gradient {
                    stroke_grad
                } else {
                    stroke.and_then(|p| resolve_solid_shader(p, self.tint))
                };

                let ts = self.transform;
                let rule = to_fill_rule(fill_rule);

                if let Some(shader) = fill_shader {
                    let paint = Paint {
                        shader,
                        blend_mode: BlendMode::SourceOver,
                        anti_alias: true,
                        force_hq_pipeline: false,
                        ..Paint::default()
                    };
                    let mask_clone = self.active_mask().cloned();
                    self.active_pixmap_mut()
                        .fill_path(&path, &paint, rule, ts, mask_clone.as_ref());
                }

                if let Some(shader) = stroke_shader
                    && stroke_width.is_finite()
                    && stroke_width > 0.0
                {
                    let dash = if dash_len >= 2 {
                        let sum: f32 = self.dash_intervals[..dash_len].iter().sum();
                        if sum > 0.0 {
                            StrokeDash::new(self.dash_intervals[..dash_len].to_vec(), dash_offset)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let stroke_style = Stroke {
                        width: stroke_width,
                        miter_limit: 4.0,
                        line_cap: to_line_cap(stroke_cap),
                        line_join: to_line_join(stroke_join),
                        dash,
                    };
                    let paint = Paint {
                        shader,
                        blend_mode: BlendMode::SourceOver,
                        anti_alias: true,
                        force_hq_pipeline: false,
                        ..Paint::default()
                    };
                    let mask_clone = self.active_mask().cloned();
                    self.active_pixmap_mut().stroke_path(
                        &path,
                        &paint,
                        &stroke_style,
                        ts,
                        mask_clone.as_ref(),
                    );
                }
            }
        }
    }
}

#[inline]
fn resolve_solid_shader(paint: SvgPaint, tint: Option<ColorRgba>) -> Option<Shader<'static>> {
    let color = paint.resolve(tint);
    (color.a > 0).then(|| Shader::SolidColor(to_skia_color(color)))
}

fn tint_pixmap_alpha(src: &Pixmap, color: ColorRgba, dst: &mut Pixmap) {
    let (src_px, _) = src.data().as_chunks::<4>();
    let (dst_px, _) = dst.data_mut().as_chunks_mut::<4>();
    for (s, d) in src_px.iter().zip(dst_px.iter_mut()) {
        let alpha = ((u16::from(s[3]) * u16::from(color.a) + 127) / 255) as u8;
        if alpha == 0 {
            *d = [0, 0, 0, 0];
        } else {
            let r = ((u16::from(color.r) * u16::from(alpha) + 127) / 255) as u8;
            let g = ((u16::from(color.g) * u16::from(alpha) + 127) / 255) as u8;
            let b = ((u16::from(color.b) * u16::from(alpha) + 127) / 255) as u8;
            *d = [r, g, b, alpha];
        }
    }
}

fn demultiply_into(src: &[u8], dst: &mut [u8]) {
    let (src_px, _) = src.as_chunks::<4>();
    let (dst_px, _) = dst.as_chunks_mut::<4>();
    for (s, d) in src_px.iter().zip(dst_px.iter_mut()) {
        let a = s[3];
        if a == 0 {
            *d = [0, 0, 0, 0];
        } else if a == 255 {
            *d = *s;
        } else if let Some(pm) = PremultipliedColorU8::from_rgba(s[0], s[1], s[2], a) {
            let c = pm.demultiply();
            *d = [c.red(), c.green(), c.blue(), c.alpha()];
        } else {
            *d = [s[0].min(a), s[1].min(a), s[2].min(a), a];
        }
    }
}
