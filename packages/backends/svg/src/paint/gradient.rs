//! Linear and radial gradient `<defs>` emission matching Skia and CSS Images 3/4 geometry,
//! with premultiplied-alpha-safe transparent stop handling and cross-box deduplication.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{
    normalize_stops_in_place, sample_normalized_stops, stops_are_normalized, BackgroundFill,
    ConicGradient, GradientStop,
};

use super::defs::{DefId, DefKind, DefRegistry};
use super::writer::{write_alpha, write_hex_rgb, write_num, write_scale};

/// Resolved fill style ready to be written onto an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolvedFill {
    None,
    Solid(ColorRgba),
    Gradient(DefId),
    /// Multi-wedge clipped conic sweep rendered inline by the shape/rrect caller.
    Conic,
}

/// Resolves `fill` over `rect` into a solid color or deduplicated gradient [`DefId`].
///
/// When `use_bbox_units` is `true` (exact rounded rects whose geometry matches `rect`), axis-
/// aligned linear gradients (`0°/90°/180°/270°`) and all radial gradients emit in
/// `objectBoundingBox` units so identical gradients across tiles share one `<defs>` entry.
pub(crate) fn resolve_background_fill(
    defs: &mut DefRegistry,
    stop_scratch: &mut Vec<GradientStop>,
    rect: LayoutRect,
    fill: &BackgroundFill,
    use_bbox_units: bool,
) -> ResolvedFill {
    if !rect.is_finite_non_empty() {
        return ResolvedFill::None;
    }
    match fill {
        BackgroundFill::Solid(c) => {
            if c.a == 0 {
                ResolvedFill::None
            } else {
                ResolvedFill::Solid(*c)
            }
        }
        BackgroundFill::WideSolid(c) => {
            if !c.a.is_finite() || c.a <= 0.0 {
                return ResolvedFill::None;
            }
            let srgb = c.to_srgb_gamut_mapped();
            if srgb.a == 0 {
                ResolvedFill::None
            } else {
                ResolvedFill::Solid(srgb)
            }
        }
        BackgroundFill::Linear(lg) => {
            if lg.stops.is_empty() {
                return ResolvedFill::None;
            }
            if lg.stops.len() == 1 {
                let c = lg.stops[0].color;
                return if c.a == 0 {
                    ResolvedFill::None
                } else {
                    ResolvedFill::Solid(c)
                };
            }
            let stops = prepare_stops(&lg.stops, stop_scratch);
            if use_bbox_units && let Some((x1, y1, x2, y2)) = axis_aligned_bbox_endpoints(lg.angle_deg) {
                let id = defs.intern(DefKind::Gradient, "<linearGradient", |out| {
                    out.push_str(" x1=\"");
                    write_num(out, x1);
                    out.push_str("\" y1=\"");
                    write_num(out, y1);
                    out.push_str("\" x2=\"");
                    write_num(out, x2);
                    out.push_str("\" y2=\"");
                    write_num(out, y2);
                    out.push_str("\">");
                    write_gradient_stops(out, stops);
                    out.push_str("</linearGradient>");
                });
                return ResolvedFill::Gradient(id);
            }
            let (p0, p1) = lg.endpoints(rect.x, rect.y, rect.width, rect.height);
            let id = defs.intern(DefKind::Gradient, "<linearGradient", |out| {
                out.push_str(" gradientUnits=\"userSpaceOnUse\" x1=\"");
                write_num(out, p0.0);
                out.push_str("\" y1=\"");
                write_num(out, p0.1);
                out.push_str("\" x2=\"");
                write_num(out, p1.0);
                out.push_str("\" y2=\"");
                write_num(out, p1.1);
                out.push_str("\">");
                write_gradient_stops(out, stops);
                out.push_str("</linearGradient>");
            });
            ResolvedFill::Gradient(id)
        }
        BackgroundFill::Radial(rg) => {
            if rg.stops.is_empty() {
                return ResolvedFill::None;
            }
            if rg.stops.len() == 1 {
                let c = rg.stops[0].color;
                return if c.a == 0 {
                    ResolvedFill::None
                } else {
                    ResolvedFill::Solid(c)
                };
            }
            let (cx, cy, rx, ry) = rg.geometry(rect.x, rect.y, rect.width, rect.height);
            if rx <= 1e-6 || ry <= 1e-6 {
                let c = rg.stops.last().map_or(ColorRgba::TRANSPARENT, |s| s.color);
                return if c.a == 0 {
                    ResolvedFill::None
                } else {
                    ResolvedFill::Solid(c)
                };
            }
            let stops = prepare_stops(&rg.stops, stop_scratch);
            if use_bbox_units {
                let ncx = if rg.center_x.is_finite() { rg.center_x } else { 0.5 };
                let ncy = if rg.center_y.is_finite() { rg.center_y } else { 0.5 };
                let nr = if rg.radius.is_finite() {
                    rg.radius.max(0.0) * 0.5
                } else {
                    0.5
                };
                let id = defs.intern(DefKind::Gradient, "<radialGradient", |out| {
                    out.push_str(" cx=\"");
                    write_num(out, ncx);
                    out.push_str("\" cy=\"");
                    write_num(out, ncy);
                    out.push_str("\" r=\"");
                    write_num(out, nr);
                    out.push_str("\">");
                    write_gradient_stops(out, stops);
                    out.push_str("</radialGradient>");
                });
                return ResolvedFill::Gradient(id);
            }
            let r = rx.max(ry);
            let id = defs.intern(DefKind::Gradient, "<radialGradient", |out| {
                out.push_str(" gradientUnits=\"userSpaceOnUse\" cx=\"");
                write_num(out, cx);
                out.push_str("\" cy=\"");
                write_num(out, cy);
                out.push_str("\" r=\"");
                write_num(out, r);
                out.push('"');
                if (rx - ry).abs() > 1e-4 && r > 0.0 {
                    out.push_str(" gradientTransform=\"translate(");
                    write_num(out, cx);
                    out.push(' ');
                    write_num(out, cy);
                    out.push_str(") scale(");
                    write_scale(out, rx / r);
                    out.push(' ');
                    write_scale(out, ry / r);
                    out.push_str(") translate(");
                    write_num(out, -cx);
                    out.push(' ');
                    write_num(out, -cy);
                    out.push_str(")\"");
                }
                out.push('>');
                write_gradient_stops(out, stops);
                out.push_str("</radialGradient>");
            });
            ResolvedFill::Gradient(id)
        }
        BackgroundFill::Conic(cg) => {
            if cg.stops.is_empty() {
                return ResolvedFill::None;
            }
            if cg.stops.len() == 1 {
                let c = cg.stops[0].color;
                return if c.a == 0 {
                    ResolvedFill::None
                } else {
                    ResolvedFill::Solid(c)
                };
            }
            ResolvedFill::Conic
        }
    }
}

/// Emits a 72-wedge angular sweep fan matching CSS `conic-gradient` clockwise from 12 o'clock.
/// Caller must wrap the emitted paths inside a `<g clip-path="...">` for the target box/shape.
pub(crate) fn write_conic_wedges(
    body: &mut String,
    stop_scratch: &mut Vec<GradientStop>,
    rect: LayoutRect,
    cg: &ConicGradient,
) {
    let (cx, cy, start_rad) = cg.geometry(rect.x, rect.y, rect.width, rect.height);
    write_conic_wedges_from(body, stop_scratch, rect, cx, cy, start_rad, &cg.stops);
}

pub(crate) fn write_conic_wedges_from(
    body: &mut String,
    stop_scratch: &mut Vec<GradientStop>,
    rect: LayoutRect,
    cx: f32,
    cy: f32,
    start_rad: f32,
    raw_stops: &[GradientStop],
) {
    const SEGMENTS: usize = 72;
    let stops = prepare_stops(raw_stops, stop_scratch);
    let max_dx = (cx - rect.x).abs().max((rect.x + rect.width - cx).abs());
    let max_dy = (cy - rect.y).abs().max((rect.y + rect.height - cy).abs());
    let radius = max_dx.hypot(max_dy) + 2.0;
    if !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let step = core::f32::consts::TAU / (SEGMENTS as f32);
    for i in 0..SEGMENTS {
        let t = (i as f32 + 0.5) / (SEGMENTS as f32);
        let color = sample_normalized_stops(stops, t);
        if color.a == 0 {
            continue;
        }
        // Slight angular overlap (0.004 rad) prevents hairline anti-aliasing seams on opaque wedges,
        // while translucent wedges use exact non-overlapping boundaries to avoid 72 dark radial seams.
        let overlap = if color.a == 255 { 0.004f32 } else { 0.0f32 };
        // CSS 0 rad = 12 o'clock (0, -1), sweeping clockwise: x = cx + r*sin(a), y = cy - r*cos(a).
        let a0 = start_rad + (i as f32) * step;
        let a1 = start_rad + ((i + 1) as f32) * step + overlap;
        let x0 = cx + radius * a0.sin();
        let y0 = cy - radius * a0.cos();
        let x1 = cx + radius * a1.sin();
        let y1 = cy - radius * a1.cos();
        body.push_str("<path d=\"M");
        write_num(body, cx);
        body.push(' ');
        write_num(body, cy);
        body.push('L');
        write_num(body, x0);
        body.push(' ');
        write_num(body, y0);
        body.push('L');
        write_num(body, x1);
        body.push(' ');
        write_num(body, y1);
        body.push_str("Z\"");
        super::writer::write_fill_attrs(body, color);
        body.push_str("/>");
    }
}

pub(crate) fn prepare_stops<'a>(
    stops: &'a [GradientStop],
    scratch: &'a mut Vec<GradientStop>,
) -> &'a [GradientStop] {
    if stops_are_normalized(stops) {
        stops
    } else {
        scratch.clear();
        scratch.extend_from_slice(stops);
        normalize_stops_in_place(scratch);
        scratch.as_slice()
    }
}

/// Returns `(x1, y1, x2, y2)` in `[0, 1]` bbox coordinates for exact multiples of `90°`.
fn axis_aligned_bbox_endpoints(angle_deg: f32) -> Option<(f32, f32, f32, f32)> {
    if !angle_deg.is_finite() {
        return Some((0.0, 0.0, 0.0, 1.0));
    }
    let norm = angle_deg.rem_euclid(360.0);
    if norm < 1e-3 || (360.0 - norm) < 1e-3 {
        Some((0.0, 1.0, 0.0, 0.0))
    } else if (norm - 90.0).abs() < 1e-3 {
        Some((0.0, 0.0, 1.0, 0.0))
    } else if (norm - 180.0).abs() < 1e-3 {
        Some((0.0, 0.0, 0.0, 1.0))
    } else if (norm - 270.0).abs() < 1e-3 {
        Some((1.0, 0.0, 0.0, 0.0))
    } else {
        None
    }
}

/// Emits `<stop>` elements with premultiplied-alpha-safe RGB inheritance on fully transparent
/// stops (`a == 0`), avoiding dark fringes in non-premultiplied SVG gradient interpolation.
pub(crate) fn write_gradient_stops(out: &mut String, stops: &[GradientStop]) {
    for (i, stop) in stops.iter().enumerate() {
        if stop.color.a == 0 {
            let prev_rgb = (i > 0)
                .then(|| stops[i - 1].color)
                .filter(|c| c.a > 0);
            let next_rgb = stops
                .get(i + 1)
                .map(|s| s.color)
                .filter(|c| c.a > 0);
            match (prev_rgb, next_rgb) {
                (Some(p), Some(n)) if (p.r, p.g, p.b) != (n.r, n.g, n.b) => {
                    write_one_stop(out, stop.offset, ColorRgba::rgba(p.r, p.g, p.b, 0));
                    write_one_stop(out, stop.offset, ColorRgba::rgba(n.r, n.g, n.b, 0));
                }
                (Some(c), _) | (None, Some(c)) => {
                    write_one_stop(out, stop.offset, ColorRgba::rgba(c.r, c.g, c.b, 0));
                }
                (None, None) => {
                    write_one_stop(out, stop.offset, stop.color);
                }
            }
        } else {
            write_one_stop(out, stop.offset, stop.color);
        }
    }
}

#[inline]
fn write_one_stop(out: &mut String, offset: f32, color: ColorRgba) {
    out.push_str("<stop offset=\"");
    write_alpha(out, offset);
    out.push_str("\" stop-color=\"");
    write_hex_rgb(out, color);
    out.push('"');
    if color.a < 255 {
        out.push_str(" stop-opacity=\"");
        write_alpha(out, f32::from(color.a) / 255.0);
        out.push('"');
    }
    out.push_str("/>");
}
