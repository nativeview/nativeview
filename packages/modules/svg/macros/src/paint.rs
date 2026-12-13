//! Paint, gradient, stroke-dash, and transformed path lowering from `usvg` into
//! `nativeview_svg` IR types.

use std::sync::Arc;

use nativeview_svg::{
    Affine2D, ColorRgba, FillRule, Gradient, GradientStop, LinearGradient, Paint, RadialGradient,
    SpreadMethod, StrokeCap, StrokeDash, StrokeJoin, VectorPathCmd, VectorShape,
    MAX_SVG_CMDS, MAX_SVG_DASH_PAIRS, MAX_SVG_GRADIENT_STOPS,
};
use usvg::tiny_skia_path::{Path as TsPath, PathSegment};
use usvg::{
    Fill, LineCap, LineJoin, Paint as UsvgPaint, SpreadMethod as UsvgSpread, Stroke, Transform,
};

pub(crate) const SENTINEL_A_RGB: (u8, u8, u8) = (0x01, 0xFE, 0x02);
pub(crate) const SENTINEL_B_RGB: (u8, u8, u8) = (0xFE, 0x01, 0xFD);

pub(crate) enum LoweredPaint {
    None,
    Solid(Paint),
    Gradient(Gradient),
}

impl LoweredPaint {
    pub(crate) fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

pub(crate) struct LoweredFill {
    pub(crate) paint: LoweredPaint,
    pub(crate) rule: FillRule,
}

pub(crate) struct LoweredStroke {
    pub(crate) paint: LoweredPaint,
    pub(crate) width: f32,
    pub(crate) cap: StrokeCap,
    pub(crate) join: StrokeJoin,
    pub(crate) dash: Option<StrokeDash>,
}

pub(crate) fn build_shape(
    path: Arc<[VectorPathCmd]>,
    fill: Option<LoweredFill>,
    stroke: Option<LoweredStroke>,
) -> VectorShape {
    let (fill_paint, fill_grad, fill_rule) = match fill {
        Some(f) => match f.paint {
            LoweredPaint::Solid(p) => (Some(p), None, f.rule),
            LoweredPaint::Gradient(g) => (None, Some(g), f.rule),
            LoweredPaint::None => (None, None, FillRule::NonZero),
        },
        None => (None, None, FillRule::NonZero),
    };
    let (stroke_paint, stroke_grad, stroke_width, stroke_cap, stroke_join, stroke_dash) =
        match stroke {
            Some(s) => match s.paint {
                LoweredPaint::Solid(p) => (Some(p), None, s.width, s.cap, s.join, s.dash),
                LoweredPaint::Gradient(g) => (None, Some(g), s.width, s.cap, s.join, s.dash),
                LoweredPaint::None => (None, None, 0.0, StrokeCap::Round, StrokeJoin::Round, None),
            },
            None => (None, None, 0.0, StrokeCap::Round, StrokeJoin::Round, None),
        };
    VectorShape {
        path,
        fill: fill_paint,
        stroke: stroke_paint,
        stroke_width,
        stroke_cap,
        stroke_join,
        fill_rule,
        fill_gradient: fill_grad,
        stroke_gradient: stroke_grad,
        stroke_dash,
    }
}

pub(crate) fn lower_fill(
    fill: &Fill,
    probe_b: Option<&Fill>,
    abs_affine: Affine2D,
) -> Result<LoweredFill, String> {
    let paint = lower_paint(
        fill.paint(),
        probe_b.map(Fill::paint),
        fill.opacity().get(),
        abs_affine,
    )?;
    let rule = match fill.rule() {
        usvg::FillRule::NonZero => FillRule::NonZero,
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
    };
    Ok(LoweredFill { paint, rule })
}

pub(crate) fn lower_stroke(
    stroke: &Stroke,
    probe_b: Option<&Stroke>,
    abs_affine: Affine2D,
) -> Result<Option<LoweredStroke>, String> {
    let scale = abs_affine.similarity_scale().ok_or_else(|| {
        "unsupported anisotropic transform on stroked SVG path (non-uniform scale or skew)"
            .to_owned()
    })?;
    if scale <= 0.0 {
        return Ok(None);
    }
    let width = norm_zero(stroke.width().get() * scale);
    if !width.is_finite() || width <= 0.0 {
        return Ok(None);
    }

    let paint = lower_paint(
        stroke.paint(),
        probe_b.map(Stroke::paint),
        stroke.opacity().get(),
        abs_affine,
    )?;
    if paint.is_none() {
        return Ok(None);
    }

    let cap = match stroke.linecap() {
        LineCap::Butt => StrokeCap::Butt,
        LineCap::Round => StrokeCap::Round,
        LineCap::Square => StrokeCap::Square,
    };
    let join = match stroke.linejoin() {
        LineJoin::Miter | LineJoin::MiterClip => StrokeJoin::Miter,
        LineJoin::Round => StrokeJoin::Round,
        LineJoin::Bevel => StrokeJoin::Bevel,
    };
    let dash = lower_stroke_dash(stroke.dasharray(), stroke.dashoffset(), scale)?;

    Ok(Some(LoweredStroke {
        paint,
        width,
        cap,
        join,
        dash,
    }))
}

fn lower_stroke_dash(
    dasharray: Option<&[f32]>,
    dashoffset: f32,
    scale: f32,
) -> Result<Option<StrokeDash>, String> {
    let Some(raw) = dasharray else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    let mut scaled = Vec::with_capacity(if raw.len() % 2 == 1 {
        raw.len() * 2
    } else {
        raw.len()
    });
    for &v in raw {
        let s = norm_zero(v * scale);
        if !s.is_finite() || s < 0.0 {
            return Err("invalid negative or non-finite value in stroke-dasharray".to_owned());
        }
        scaled.push(s);
    }
    if scaled.len() % 2 == 1 {
        let len = scaled.len();
        scaled.extend_from_within(0..len);
    }
    let mut pairs = Vec::with_capacity(scaled.len() / 2);
    let mut has_positive = false;
    for &[on, off] in scaled.as_chunks::<2>().0 {
        if on > 0.0 || off > 0.0 {
            has_positive = true;
        }
        pairs.push((on, off));
    }
    if !has_positive {
        return Ok(None);
    }
    if pairs.len() > MAX_SVG_DASH_PAIRS {
        return Err(format!(
            "stroke-dasharray pair count ({}) exceeds {MAX_SVG_DASH_PAIRS}",
            pairs.len()
        ));
    }
    let offset = norm_zero(dashoffset * scale);
    if !offset.is_finite() {
        return Err("non-finite stroke-dashoffset".to_owned());
    }
    Ok(Some(StrokeDash::new(pairs, offset)))
}

fn lower_paint(
    paint: &UsvgPaint,
    probe_b: Option<&UsvgPaint>,
    paint_opacity: f32,
    abs_affine: Affine2D,
) -> Result<LoweredPaint, String> {
    match paint {
        UsvgPaint::Color(c) => {
            let alpha = opacity_to_u8(paint_opacity);
            if let Some(UsvgPaint::Color(cb)) = probe_b
                && (c.red, c.green, c.blue) == SENTINEL_A_RGB
                && (cb.red, cb.green, cb.blue) == SENTINEL_B_RGB
            {
                return Ok(LoweredPaint::Solid(Paint::CurrentColor { alpha }));
            }
            Ok(LoweredPaint::Solid(Paint::Color(ColorRgba::rgba(
                c.red, c.green, c.blue, alpha,
            ))))
        }
        UsvgPaint::LinearGradient(g) => {
            let stops_b = match probe_b {
                Some(UsvgPaint::LinearGradient(gb)) => Some(gb.stops()),
                _ => None,
            };
            let stops = lower_stops(g.stops(), stops_b, paint_opacity)?;
            match stops.len() {
                0 => Ok(LoweredPaint::None),
                1 => Ok(LoweredPaint::Solid(Paint::Color(stops[0].color))),
                _ => {
                    let transform = norm_affine(abs_affine * to_affine(g.transform()));
                    let (x1, y1, x2, y2) = (
                        norm_zero(g.x1()),
                        norm_zero(g.y1()),
                        norm_zero(g.x2()),
                        norm_zero(g.y2()),
                    );
                    if !x1.is_finite()
                        || !y1.is_finite()
                        || !x2.is_finite()
                        || !y2.is_finite()
                        || !transform.is_finite()
                    {
                        return Err("non-finite coordinates in <linearGradient>".to_owned());
                    }
                    Ok(LoweredPaint::Gradient(Gradient::Linear(LinearGradient {
                        x1,
                        y1,
                        x2,
                        y2,
                        stops: Arc::from(stops),
                        spread: lower_spread(g.spread_method()),
                        transform,
                    })))
                }
            }
        }
        UsvgPaint::RadialGradient(g) => {
            let stops_b = match probe_b {
                Some(UsvgPaint::RadialGradient(gb)) => Some(gb.stops()),
                _ => None,
            };
            let stops = lower_stops(g.stops(), stops_b, paint_opacity)?;
            match stops.len() {
                0 => Ok(LoweredPaint::None),
                1 => Ok(LoweredPaint::Solid(Paint::Color(stops[0].color))),
                _ => {
                    let transform = norm_affine(abs_affine * to_affine(g.transform()));
                    let (cx, cy, r, fx, fy, fr) = (
                        norm_zero(g.cx()),
                        norm_zero(g.cy()),
                        norm_zero(g.r().get()),
                        norm_zero(g.fx()),
                        norm_zero(g.fy()),
                        norm_zero(g.fr().get()),
                    );
                    if !cx.is_finite()
                        || !cy.is_finite()
                        || !r.is_finite()
                        || r < 0.0
                        || !fx.is_finite()
                        || !fy.is_finite()
                        || !fr.is_finite()
                        || fr < 0.0
                        || !transform.is_finite()
                    {
                        return Err("non-finite coordinates in <radialGradient>".to_owned());
                    }
                    Ok(LoweredPaint::Gradient(Gradient::Radial(RadialGradient {
                        cx,
                        cy,
                        r,
                        fx,
                        fy,
                        fr,
                        stops: Arc::from(stops),
                        spread: lower_spread(g.spread_method()),
                        transform,
                    })))
                }
            }
        }
        UsvgPaint::Pattern(_) => Err("unsupported SVG element <pattern>".to_owned()),
    }
}

fn lower_stops(
    stops: &[usvg::Stop],
    stops_b: Option<&[usvg::Stop]>,
    paint_opacity: f32,
) -> Result<Vec<GradientStop>, String> {
    if stops.len() > MAX_SVG_GRADIENT_STOPS {
        return Err(format!(
            "gradient stop count ({}) exceeds {MAX_SVG_GRADIENT_STOPS}",
            stops.len()
        ));
    }
    let mut out = Vec::with_capacity(stops.len());
    let mut prev_offset = 0.0f32;
    for (idx, stop) in stops.iter().enumerate() {
        let offset = norm_zero(stop.offset().get().clamp(prev_offset, 1.0));
        prev_offset = offset;
        let alpha = opacity_to_u8(stop.opacity().get() * paint_opacity);
        let c = stop.color();
        // If `stop-color="currentColor"` resolved to sentinel A/B, default to black (matches `from_markup`).
        let is_cc = stops_b.and_then(|sb| sb.get(idx)).is_some_and(|sb| {
            let cb = sb.color();
            (c.red, c.green, c.blue) == SENTINEL_A_RGB
                && (cb.red, cb.green, cb.blue) == SENTINEL_B_RGB
        });
        let rgba = if is_cc {
            ColorRgba::rgba(0, 0, 0, alpha)
        } else {
            ColorRgba::rgba(c.red, c.green, c.blue, alpha)
        };
        out.push(GradientStop::new(offset, rgba));
    }
    Ok(out)
}

fn lower_spread(spread: UsvgSpread) -> SpreadMethod {
    match spread {
        UsvgSpread::Pad => SpreadMethod::Pad,
        UsvgSpread::Reflect => SpreadMethod::Reflect,
        UsvgSpread::Repeat => SpreadMethod::Repeat,
    }
}

pub(crate) fn transform_ts_path(
    path: &TsPath,
    tr: Affine2D,
) -> Result<Vec<VectorPathCmd>, String> {
    // Each tiny-skia verb produces one command, including for clip geometry.
    if path.len() > MAX_SVG_CMDS {
        return Err(format!(
            "SVG path command count ({}) exceeds {MAX_SVG_CMDS}",
            path.len()
        ));
    }
    let mut cmds = Vec::with_capacity(path.len());
    for seg in path.segments() {
        let cmd = match seg {
            PathSegment::MoveTo(p) => {
                let (x, y) = tr.transform_point(p.x, p.y);
                check_finite(&[x, y])?;
                VectorPathCmd::MoveTo(norm_zero(x), norm_zero(y))
            }
            PathSegment::LineTo(p) => {
                let (x, y) = tr.transform_point(p.x, p.y);
                check_finite(&[x, y])?;
                VectorPathCmd::LineTo(norm_zero(x), norm_zero(y))
            }
            PathSegment::QuadTo(p1, p2) => {
                let (c1x, c1y) = tr.transform_point(p1.x, p1.y);
                let (x, y) = tr.transform_point(p2.x, p2.y);
                check_finite(&[c1x, c1y, x, y])?;
                VectorPathCmd::QuadTo(norm_zero(c1x), norm_zero(c1y), norm_zero(x), norm_zero(y))
            }
            PathSegment::CubicTo(p1, p2, p3) => {
                let (c1x, c1y) = tr.transform_point(p1.x, p1.y);
                let (c2x, c2y) = tr.transform_point(p2.x, p2.y);
                let (x, y) = tr.transform_point(p3.x, p3.y);
                check_finite(&[c1x, c1y, c2x, c2y, x, y])?;
                VectorPathCmd::CubicTo(
                    norm_zero(c1x),
                    norm_zero(c1y),
                    norm_zero(c2x),
                    norm_zero(c2y),
                    norm_zero(x),
                    norm_zero(y),
                )
            }
            PathSegment::Close => VectorPathCmd::Close,
        };
        cmds.push(cmd);
    }
    Ok(cmds)
}

fn check_finite(vals: &[f32]) -> Result<(), String> {
    if vals.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err("non-finite coordinate in lowered SVG path".to_owned())
    }
}

#[inline]
pub(crate) fn to_affine(ts: Transform) -> Affine2D {
    Affine2D::new(ts.sx, ts.ky, ts.kx, ts.sy, ts.tx, ts.ty)
}

#[inline]
fn norm_affine(a: Affine2D) -> Affine2D {
    Affine2D::new(
        norm_zero(a.a),
        norm_zero(a.b),
        norm_zero(a.c),
        norm_zero(a.d),
        norm_zero(a.e),
        norm_zero(a.f),
    )
}

#[inline]
pub(crate) fn norm_zero(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

#[inline]
fn opacity_to_u8(op: f32) -> u8 {
    (op.clamp(0.0, 1.0) * 255.0).round() as u8
}
