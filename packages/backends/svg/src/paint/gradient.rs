//! Linear and radial gradient `<defs>` emission matching Skia and CSS Images 3/4 geometry,
//! with premultiplied-alpha-safe transparent stop handling and cross-box deduplication.

use nativeview_abi::ColorRgba;
use nativeview_abi::num::write_f32;
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::{
    BackgroundFill, ConicGradient, GradientStop, normalize_stops_in_place, sample_normalized_stops,
    stops_are_normalized,
};

use super::defs::{DefId, DefKind, DefRegistry};
use super::writer::{sanitize_rect, write_alpha, write_hex_rgb, write_scale};

/// Resolved fill style ready to be written onto an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolvedFill {
    None,
    Solid(ColorRgba),
    Gradient(DefId),
    /// Multi-wedge clipped conic sweep rendered inline by the shape/rrect caller.
    Conic,
}

fn write_position(out: &mut String, x: f32, y: f32) {
    write_f32(out, x);
    out.push(' ');
    write_f32(out, y);
}

pub(super) fn linear_fill(
    defs: &mut DefRegistry,
    stops: &[GradientStop],
    (x1, y1): (f32, f32),
    (x2, y2): (f32, f32),
    bbox: bool,
) -> ResolvedFill {
    let Some(last) = stops.last() else { return ResolvedFill::None };
    if stops.len() == 1 || (x1 == x2 && y1 == y2) {
        return ResolvedFill::Solid(last.color);
    }
    ResolvedFill::Gradient(defs.intern(DefKind::Gradient, "<linearGradient", |out| {
        if !bbox {
            out.push_str(" gradientUnits=\"userSpaceOnUse\"");
        }
        for (attr, v) in [(" x1", x1), (" y1", y1), (" x2", x2), (" y2", y2)] {
            out.push_str(attr);
            out.push_str("=\"");
            write_f32(out, v);
            out.push('"');
        }
        out.push('>');
        write_gradient_stops(out, stops);
        out.push_str("</linearGradient>");
    }))
}

pub(super) fn radial_fill(
    defs: &mut DefRegistry,
    stops: &[GradientStop],
    (cx, cy, rx, ry): (f32, f32, f32, f32),
    bbox: bool,
) -> ResolvedFill {
    let Some(last) = stops.last() else { return ResolvedFill::None };
    let (min_r, max_r) = (rx.min(ry), rx.max(ry));
    if stops.len() == 1 || !rx.is_finite() || !ry.is_finite() || min_r <= 1e-6 || (min_r / max_r) < 1e-6 {
        return ResolvedFill::Solid(last.color);
    }
    let r = max_r;
    ResolvedFill::Gradient(defs.intern(DefKind::Gradient, "<radialGradient", |out| {
        if !bbox {
            out.push_str(" gradientUnits=\"userSpaceOnUse\"");
        }
        out.push_str(" cx=\"");
        write_f32(out, cx);
        out.push_str("\" cy=\"");
        write_f32(out, cy);
        out.push_str("\" r=\"");
        if r > super::writer::MAX_COORD_ABS { write_f32(out, r); } else { write_scale(out, r); }
        out.push('"');
        if rx != ry {
            out.push_str(" gradientTransform=\"translate(");
            write_position(out, cx, cy);
            out.push_str(") scale(");
            write_scale(out, rx / r);
            out.push(' ');
            write_scale(out, ry / r);
            out.push_str(") translate(");
            write_position(out, -cx, -cy);
            out.push_str(")\"");
        }
        out.push('>');
        write_gradient_stops(out, stops);
        out.push_str("</radialGradient>");
    }))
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
    // A clipped element has a different object bounding box. Keep paint coordinates
    // in the original user space, including centers and endpoints outside the viewport.
    let use_bbox_units = use_bbox_units && rect == sanitize_rect(rect);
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
            if srgb.a == 0 { ResolvedFill::None } else { ResolvedFill::Solid(srgb) }
        }
        BackgroundFill::Linear(lg) => {
            let stops = prepare_stops(&lg.stops, stop_scratch);
            if use_bbox_units && let Some((x1, y1, x2, y2)) = axis_aligned_bbox_endpoints(lg.angle_deg) {
                return linear_fill(defs, stops, (x1, y1), (x2, y2), true);
            }
            let (p0, p1) = lg.endpoints(rect.x, rect.y, rect.width, rect.height);
            linear_fill(defs, stops, p0, p1, false)
        }
        BackgroundFill::Radial(rg) => {
            let geometry = if use_bbox_units {
                rg.geometry(0., 0., 1., 1.)
            } else {
                rg.geometry(rect.x, rect.y, rect.width, rect.height)
            };
            radial_fill(defs, prepare_stops(&rg.stops, stop_scratch), geometry, use_bbox_units)
        }
        BackgroundFill::Conic(cg) => {
            if cg.stops.is_empty() {
                return ResolvedFill::None;
            }
            if cg.stops.len() == 1 {
                let c = cg.stops[0].color;
                return if c.a == 0 { ResolvedFill::None } else { ResolvedFill::Solid(c) };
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
    let start_rad = start_rad % core::f32::consts::TAU;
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
        write_position(body, cx, cy);
        body.push('L');
        write_position(body, x0, y0);
        body.push('L');
        write_position(body, x1, y1);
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
            let prev_rgb = (i > 0).then(|| stops[i - 1].color).filter(|c| c.a > 0);
            let next_rgb = stops.get(i + 1).map(|s| s.color).filter(|c| c.a > 0);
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
