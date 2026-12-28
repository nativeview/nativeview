//! `<linearGradient>` / `<radialGradient>` resolution (`href`/`xlink:href` inheritance,
//! `userSpaceOnUse` & `objectBoundingBox`, `gradientTransform`, `spreadMethod`, `<stop>`) and
//! exact Bézier path bounding boxes.

use std::sync::Arc;

use roxmltree::Node;

use super::values::{color, invalid, length_or_pct, opacity, transform};
use super::{is_svg, Builder, SvgMarkupError};
use crate::desc::MAX_SVG_GRADIENT_STOPS;
use crate::gradient::{
    Affine2D, Gradient, GradientStop, LinearGradient, RadialGradient, SpreadMethod,
};
use crate::path_parser::coord_valid;
use crate::shape::VectorPathCmd;
use crate::ColorRgba;

const MAX_HREF_CHAIN: usize = 16;

/// Result of resolving a `url(#id)` gradient paint server.
pub(super) enum ResolvedGradient {
    None,
    Solid(ColorRgba),
    Gradient(Gradient),
}

/// Computes the exact tight bounding box `(min_x, min_y, width, height)` of `cmds` (including
/// exact 1D extrema of quadratic and cubic Bézier segments).
pub(super) fn path_bbox(cmds: &[VectorPathCmd]) -> Option<(f32, f32, f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    let mut any = false;

    let mut include = |x: f32, y: f32| {
        any = true;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };

    for &cmd in cmds {
        match cmd {
            VectorPathCmd::MoveTo(x, y) => {
                cur = (x, y);
                start = (x, y);
                include(x, y);
            }
            VectorPathCmd::LineTo(x, y) => {
                include(cur.0, cur.1);
                include(x, y);
                cur = (x, y);
            }
            VectorPathCmd::QuadTo(cx, cy, x, y) => {
                include(cur.0, cur.1);
                include(x, y);
                let (qx0, qx1) = quad_bounds_1d(cur.0, cx, x);
                let (qy0, qy1) = quad_bounds_1d(cur.1, cy, y);
                include(qx0, qy0);
                include(qx1, qy1);
                cur = (x, y);
            }
            VectorPathCmd::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                include(cur.0, cur.1);
                include(x, y);
                let (bx0, bx1) = cubic_bounds_1d(cur.0, c1x, c2x, x);
                let (by0, by1) = cubic_bounds_1d(cur.1, c1y, c2y, y);
                include(bx0, by0);
                include(bx1, by1);
                cur = (x, y);
            }
            VectorPathCmd::Close => {
                cur = start;
            }
        }
    }
    any.then(|| (min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
}

fn quad_bounds_1d(p0: f32, p1: f32, p2: f32) -> (f32, f32) {
    let mut lo = p0.min(p2);
    let mut hi = p0.max(p2);
    let denom = p0 - 2.0 * p1 + p2;
    if denom.abs() > 1e-12 {
        let t = (p0 - p1) / denom;
        if t > 0.0 && t < 1.0 {
            let mt = 1.0 - t;
            let v = mt * mt * p0 + 2.0 * mt * t * p1 + t * t * p2;
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    (lo, hi)
}

fn cubic_bounds_1d(p0: f32, p1: f32, p2: f32, p3: f32) -> (f32, f32) {
    let mut lo = p0.min(p3);
    let mut hi = p0.max(p3);
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = p0 - 2.0 * p1 + p2;
    let c = p1 - p0;
    let eval = |t: f32| {
        let mt = 1.0 - t;
        mt * mt * mt * p0 + 3.0 * mt * mt * t * p1 + 3.0 * mt * t * t * p2 + t * t * t * p3
    };
    if a.abs() <= 1e-12 {
        if b.abs() > 1e-12 {
            let t = -c / (2.0 * b);
            if t > 0.0 && t < 1.0 {
                let v = eval(t);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    } else {
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let s = disc.sqrt();
            for t in [(-b + s) / a, (-b - s) / a] {
                if t > 0.0 && t < 1.0 {
                    let v = eval(t);
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
    }
    (lo, hi)
}

use super::defs::node_href;

fn collect_gradient_chain<'a>(
    start: Node<'a, 'a>,
    builder: &mut Builder<'a>,
) -> Result<Vec<Node<'a, 'a>>, SvgMarkupError> {
    let mut chain = Vec::new();
    let mut cur = start;
    for _ in 0..MAX_HREF_CHAIN {
        builder.budget.charge_element(cur)?;
        if chain.iter().any(|n: &Node<'_, '_>| n.id() == cur.id()) {
            return Err(invalid("href", node_href(cur).unwrap_or_default()));
        }
        chain.push(cur);
        let Some(href) = node_href(cur) else {
            return Ok(chain);
        };
        let target_id = href
            .trim()
            .strip_prefix('#')
            .filter(|id| !id.is_empty())
            .ok_or_else(|| invalid("href", href))?;
        let target = *builder.by_id.get(target_id).ok_or_else(|| invalid("href", href))?;
        if !is_svg(target, "linearGradient") && !is_svg(target, "radialGradient") {
            return Err(invalid("href", href));
        }
        cur = target;
    }
    Err(SvgMarkupError::TooLarge)
}

fn chain_attr<'a>(chain: &[Node<'a, 'a>], name: &str) -> Option<&'a str> {
    chain.iter().find_map(|n| n.attribute(name))
}

fn parse_stop(
    stop: Node<'_, '_>,
    paint_opacity: f32,
    inherited_color: Option<ColorRgba>,
) -> Result<GradientStop, SvgMarkupError> {
    let offset = match stop.attribute("offset") {
        Some(v) => opacity("offset", v)?,
        None => 0.0,
    };
    let mut stop_color = ColorRgba::BLACK;
    let mut stop_opacity = 1.0f32;

    let mut apply_stop_prop = |name: &str, value: &str| -> Result<(), SvgMarkupError> {
        let v = value.trim();
        match name {
            "stop-color" => {
                if v.eq_ignore_ascii_case("currentColor") {
                    stop_color = inherited_color.unwrap_or(ColorRgba::BLACK);
                } else {
                    stop_color = color(v).ok_or_else(|| invalid("stop-color", value))?;
                }
            }
            "stop-opacity" => stop_opacity = opacity("stop-opacity", value)?,
            _ => {}
        }
        Ok(())
    };

    if let Some(v) = stop.attribute("stop-color") {
        apply_stop_prop("stop-color", v)?;
    }
    if let Some(v) = stop.attribute("stop-opacity") {
        apply_stop_prop("stop-opacity", v)?;
    }
    if let Some(css) = stop.attribute("style") {
        for decl in css.split(';') {
            let Some((prop, val)) = decl.split_once(':') else {
                if decl.trim().is_empty() {
                    continue;
                }
                return Err(invalid("style", css));
            };
            apply_stop_prop(prop.trim(), val.trim())?;
        }
    }

    let alpha = (f32::from(stop_color.a) * stop_opacity * paint_opacity).round() as u8;
    Ok(GradientStop::new(
        offset,
        ColorRgba { a: alpha, ..stop_color },
    ))
}

fn collect_stops<'a>(
    chain: &[Node<'a, 'a>],
    builder: &mut Builder<'a>,
    paint_opacity: f32,
    inherited_color: Option<ColorRgba>,
) -> Result<Vec<GradientStop>, SvgMarkupError> {
    let mut stops = Vec::new();
    for owner in chain {
        let mut prev_offset = 0.0f32;
        for child in owner.children() {
            builder.budget.charge_visit()?;
            if !child.is_element() {
                continue;
            }
            builder.budget.charge_attr_bytes(child)?;
            if !is_svg(child, "stop") {
                continue;
            }
            if stops.len() >= MAX_SVG_GRADIENT_STOPS {
                return Err(SvgMarkupError::TooLarge);
            }
            let mut s = parse_stop(child, paint_opacity, inherited_color)?;
            if s.offset < prev_offset {
                s.offset = prev_offset;
            }
            prev_offset = s.offset;
            stops.push(s);
        }
        if !stops.is_empty() {
            break;
        }
    }
    Ok(stops)
}

/// Resolves `fill="url(#id)"` or `stroke="url(#id)"` against `<defs>`.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_gradient<'a>(
    attr: &str,
    id: &str,
    builder: &mut Builder<'a>,
    local_bbox: Option<(f32, f32, f32, f32)>,
    element_transform: Affine2D,
    paint_opacity: f32,
    inherited_color: Option<ColorRgba>,
) -> Result<ResolvedGradient, SvgMarkupError> {
    let view_box = builder.view_box;
    let target = *builder
        .by_id
        .get(id)
        .ok_or_else(|| invalid(attr, &format!("url(#{id})")))?;
    let is_linear = is_svg(target, "linearGradient");
    let is_radial = is_svg(target, "radialGradient");
    if !is_linear && !is_radial {
        return Err(invalid(attr, &format!("url(#{id})")));
    }

    let chain = collect_gradient_chain(target, builder)?;
    let stops = collect_stops(&chain, builder, paint_opacity, inherited_color)?;
    if stops.is_empty() {
        return Ok(ResolvedGradient::None);
    }
    if stops.len() == 1 {
        return Ok(ResolvedGradient::Solid(stops[0].color));
    }

    let user_space = match chain_attr(&chain, "gradientUnits").map(str::trim) {
        None | Some("objectBoundingBox") => false,
        Some("userSpaceOnUse") => true,
        Some(other) => return Err(invalid("gradientUnits", other)),
    };
    let spread = match chain_attr(&chain, "spreadMethod").map(str::trim) {
        None | Some("pad") => SpreadMethod::Pad,
        Some("reflect") => SpreadMethod::Reflect,
        Some("repeat") => SpreadMethod::Repeat,
        Some(other) => return Err(invalid("spreadMethod", other)),
    };
    let grad_transform = match chain_attr(&chain, "gradientTransform") {
        Some(v) => transform("gradientTransform", v)?,
        None => Affine2D::IDENTITY,
    };

    let (pct_x, pct_y, pct_r) = if user_space {
        let diag = (view_box.2 * view_box.2 + view_box.3 * view_box.3).sqrt()
            / core::f32::consts::SQRT_2;
        (view_box.2, view_box.3, diag)
    } else {
        (1.0, 1.0, 1.0)
    };

    let stops_arc: Arc<[GradientStop]> = Arc::from(stops);
    if is_linear {
        resolve_linear(
            &chain,
            user_space,
            local_bbox,
            element_transform,
            grad_transform,
            pct_x,
            pct_y,
            spread,
            stops_arc,
        )
    } else {
        resolve_radial(
            &chain,
            user_space,
            local_bbox,
            element_transform,
            grad_transform,
            pct_x,
            pct_y,
            pct_r,
            spread,
            stops_arc,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_linear(
    chain: &[Node<'_, '_>],
    user_space: bool,
    local_bbox: Option<(f32, f32, f32, f32)>,
    element_transform: Affine2D,
    grad_transform: Affine2D,
    pct_x: f32,
    pct_y: f32,
    spread: SpreadMethod,
    stops: Arc<[GradientStop]>,
) -> Result<ResolvedGradient, SvgMarkupError> {
    let x1 = match chain_attr(chain, "x1") {
        Some(v) => length_or_pct("x1", v, pct_x)?,
        None => 0.0,
    };
    let y1 = match chain_attr(chain, "y1") {
        Some(v) => length_or_pct("y1", v, pct_y)?,
        None => 0.0,
    };
    let x2 = match chain_attr(chain, "x2") {
        Some(v) => length_or_pct("x2", v, pct_x)?,
        None => pct_x,
    };
    let y2 = match chain_attr(chain, "y2") {
        Some(v) => length_or_pct("y2", v, pct_y)?,
        None => 0.0,
    };
    let (x1, y1, x2, y2, tr) = if user_space {
        (x1, y1, x2, y2, element_transform * grad_transform)
    } else {
        let (bx, by, bw, bh) = local_bbox.unwrap_or((0.0, 0.0, 0.0, 0.0));
        if element_transform.is_identity()
            && grad_transform.is_identity()
            && ((y1 == y2) || (x1 == x2))
        {
            (
                bx + bw * x1,
                by + bh * y1,
                bx + bw * x2,
                by + bh * y2,
                Affine2D::IDENTITY,
            )
        } else {
            let bbox_mat = Affine2D::new(bw, 0.0, 0.0, bh, bx, by);
            (x1, y1, x2, y2, element_transform * bbox_mat * grad_transform)
        }
    };
    if ![x1, y1, x2, y2, tr.a, tr.b, tr.c, tr.d, tr.e, tr.f]
        .iter()
        .all(|v| coord_valid(*v))
    {
        return Err(SvgMarkupError::CoordinateOutOfRange);
    }
    Ok(ResolvedGradient::Gradient(Gradient::Linear(LinearGradient {
        x1,
        y1,
        x2,
        y2,
        stops,
        spread,
        transform: tr,
    })))
}

#[allow(clippy::too_many_arguments)]
fn resolve_radial(
    chain: &[Node<'_, '_>],
    user_space: bool,
    local_bbox: Option<(f32, f32, f32, f32)>,
    element_transform: Affine2D,
    grad_transform: Affine2D,
    pct_x: f32,
    pct_y: f32,
    pct_r: f32,
    spread: SpreadMethod,
    stops: Arc<[GradientStop]>,
) -> Result<ResolvedGradient, SvgMarkupError> {
    let cx = match chain_attr(chain, "cx") {
        Some(v) => length_or_pct("cx", v, pct_x)?,
        None => 0.5 * pct_x,
    };
    let cy = match chain_attr(chain, "cy") {
        Some(v) => length_or_pct("cy", v, pct_y)?,
        None => 0.5 * pct_y,
    };
    let r = match chain_attr(chain, "r") {
        Some(v) => {
            let val = length_or_pct("r", v, pct_r)?;
            if val < 0.0 {
                return Err(invalid("r", v));
            }
            val
        }
        None => 0.5 * pct_r,
    };
    let fx = match chain_attr(chain, "fx") {
        Some(v) => length_or_pct("fx", v, pct_x)?,
        None => cx,
    };
    let fy = match chain_attr(chain, "fy") {
        Some(v) => length_or_pct("fy", v, pct_y)?,
        None => cy,
    };
    let fr = match chain_attr(chain, "fr") {
        Some(v) => {
            let val = length_or_pct("fr", v, pct_r)?;
            if val < 0.0 {
                return Err(invalid("fr", v));
            }
            val
        }
        None => 0.0,
    };
    let (cx, cy, r, fx, fy, fr, tr) = if user_space {
        (cx, cy, r, fx, fy, fr, element_transform * grad_transform)
    } else {
        let (bx, by, bw, bh) = local_bbox.unwrap_or((0.0, 0.0, 0.0, 0.0));
        if element_transform.is_identity()
            && grad_transform.is_identity()
            && bw > 0.0
            && (bw - bh).abs() <= 1e-4 * bw.max(bh)
        {
            (
                bx + bw * cx,
                by + bh * cy,
                bw * r,
                bx + bw * fx,
                by + bh * fy,
                bw * fr,
                Affine2D::IDENTITY,
            )
        } else {
            let bbox_mat = Affine2D::new(bw, 0.0, 0.0, bh, bx, by);
            (
                cx,
                cy,
                r,
                fx,
                fy,
                fr,
                element_transform * bbox_mat * grad_transform,
            )
        }
    };
    if ![cx, cy, r, fx, fy, fr, tr.a, tr.b, tr.c, tr.d, tr.e, tr.f]
        .iter()
        .all(|v| coord_valid(*v))
    {
        return Err(SvgMarkupError::CoordinateOutOfRange);
    }
    Ok(ResolvedGradient::Gradient(Gradient::Radial(RadialGradient {
        cx,
        cy,
        r,
        fx,
        fy,
        fr,
        stops,
        spread,
        transform: tr,
    })))
}
