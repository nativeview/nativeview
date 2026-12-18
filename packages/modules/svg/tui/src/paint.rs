//! Gradient shaders, `tiny-skia` enum conversions, and path fill/stroke helpers for SVG replay.

use nativeview_abi::ColorRgba;
use nativeview_svg::{
    Affine2D, FillRule as SvgFillRule, Paint as SvgPaint, SpreadMethod, StrokeCap, StrokeJoin,
    MAX_SVG_GRADIENT_STOPS, OpenGradientBuilder,
};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path,
    Pixmap, Point, RadialGradient, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

#[inline]
pub(crate) fn to_spread_mode(spread: SpreadMethod) -> SpreadMode {
    match spread {
        SpreadMethod::Pad => SpreadMode::Pad,
        SpreadMethod::Reflect => SpreadMode::Reflect,
        SpreadMethod::Repeat => SpreadMode::Repeat,
    }
}

#[inline]
pub(crate) fn to_fill_rule(rule: SvgFillRule) -> FillRule {
    match rule {
        SvgFillRule::NonZero => FillRule::Winding,
        SvgFillRule::EvenOdd => FillRule::EvenOdd,
    }
}

#[inline]
pub(crate) fn to_line_cap(cap: StrokeCap) -> LineCap {
    match cap {
        StrokeCap::Butt => LineCap::Butt,
        StrokeCap::Round => LineCap::Round,
        StrokeCap::Square => LineCap::Square,
    }
}

#[inline]
pub(crate) fn to_line_join(join: StrokeJoin) -> LineJoin {
    match join {
        StrokeJoin::Miter => LineJoin::Miter,
        StrokeJoin::Round => LineJoin::Round,
        StrokeJoin::Bevel => LineJoin::Bevel,
    }
}

#[inline]
pub(crate) fn to_transform(tr: Affine2D) -> Transform {
    Transform::from_row(tr.a, tr.b, tr.c, tr.d, tr.e, tr.f)
}

#[derive(Clone, Copy)]
pub(crate) enum GradientSpec {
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

pub(crate) struct OpenGradient {
    slot: u32,
    spec: GradientSpec,
    stops: [GradientStop; MAX_SVG_GRADIENT_STOPS],
    last_color: ColorRgba,
    len: usize,
}

impl OpenGradient {
    pub(crate) fn new(slot: u32, spec: GradientSpec) -> Self {
        Self {
            slot,
            spec,
            stops: [GradientStop::new(0.0, Color::TRANSPARENT); MAX_SVG_GRADIENT_STOPS],
            last_color: ColorRgba::TRANSPARENT,
            len: 0,
        }
    }

    pub(crate) fn push_stop(&mut self, offset: f32, color: ColorRgba) {
        if self.len < MAX_SVG_GRADIENT_STOPS {
            self.stops[self.len] = GradientStop::new(
                offset.clamp(0.0, 1.0),
                Color::from_rgba8(color.r, color.g, color.b, color.a),
            );
            self.last_color = color;
            self.len += 1;
        }
    }
}

impl OpenGradientBuilder for OpenGradient {
    type Finished = Shader<'static>;

    fn finish(self) -> (u32, Option<Shader<'static>>) {
        if self.len < 2 {
            return (self.slot, None);
        }
        let stops = self.stops[..self.len].to_vec();
        let lc = self.last_color;
        let fallback = Some(Shader::SolidColor(Color::from_rgba8(
            lc.r, lc.g, lc.b, lc.a,
        )));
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

#[inline]
pub(crate) fn resolve_solid_shader(
    paint: SvgPaint,
    tint: Option<ColorRgba>,
) -> Option<Shader<'static>> {
    let color = paint.resolve(tint);
    (color.a > 0).then(|| Shader::SolidColor(Color::from_rgba8(color.r, color.g, color.b, color.a)))
}

#[inline]
fn make_paint(shader: Shader<'static>) -> Paint<'static> {
    Paint {
        shader,
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        force_hq_pipeline: false,
        ..Paint::default()
    }
}

/// Fills and/or strokes `path` onto `target` with resolved shaders, dash intervals, and clip mask.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_svg_path(
    target: &mut Pixmap,
    path: &Path,
    fill_shader: Option<Shader<'static>>,
    stroke_shader: Option<Shader<'static>>,
    fill_rule: SvgFillRule,
    stroke_width: f32,
    stroke_cap: StrokeCap,
    stroke_join: StrokeJoin,
    dash_intervals: &[f32],
    dash_offset: f32,
    ts: Transform,
    mask: Option<&Mask>,
) {
    if let Some(shader) = fill_shader {
        let paint = make_paint(shader);
        target.fill_path(path, &paint, to_fill_rule(fill_rule), ts, mask);
    }

    if let Some(shader) = stroke_shader
        && stroke_width.is_finite()
        && stroke_width > 0.0
    {
        let dash = if dash_intervals.len() >= 2 {
            let sum: f32 = dash_intervals.iter().sum();
            if sum > 0.0 {
                StrokeDash::new(dash_intervals.to_vec(), dash_offset)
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
        let paint = make_paint(shader);
        target.stroke_path(path, &paint, &stroke_style, ts, mask);
    }
}
