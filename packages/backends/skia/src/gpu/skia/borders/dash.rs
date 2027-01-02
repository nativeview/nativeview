//! Dash-pattern stroke resolution and path-length helpers for Skia borders.

use nativeview_abi::ColorRgba;
use nativeview_engine::resolve_dash_pattern;
use nativeview_tables::tables::{BorderStyle, DashPattern, StrokeCap};
use skia_safe::paint::{Cap, Join};
use skia_safe::{Paint, PaintStyle, Path, PathEffect, PathMeasure};

use super::super::renderer::to_skia_color;

/// Maps NativeView [`StrokeCap`] onto Skia [`Cap`].
#[inline]
pub(crate) const fn to_skia_cap(cap: StrokeCap) -> Cap {
    match cap {
        StrokeCap::Butt => Cap::Butt,
        StrokeCap::Round => Cap::Round,
        StrokeCap::Square => Cap::Square,
    }
}

/// Measures the total arc length of all contours in `path` without heap allocation.
#[inline]
pub(crate) fn path_perimeter(path: &Path) -> f32 {
    if path.is_empty() {
        return 0.0;
    }
    let mut pm = PathMeasure::new(path, false, None);
    let mut total = 0.0f32;
    loop {
        let len = pm.length();
        if len.is_finite() && len > 0.0 {
            total += len;
        }
        if !pm.next_contour() {
            break;
        }
    }
    total
}

/// Builds a Skia stroke [`Paint`] for `style` + optional custom [`DashPattern`] along a contour
/// of length `perimeter_px`, delegating all cap-compensation and even-distribution math to
/// [`resolve_dash_pattern`].
#[inline]
pub(crate) fn stroke_paint_for_dash(
    color: ColorRgba,
    width: f32,
    style: BorderStyle,
    perimeter_px: f32,
    dash: Option<DashPattern>,
) -> Option<Paint> {
    if style == BorderStyle::None || !width.is_finite() || width <= 0.0 || color.a == 0 {
        return None;
    }
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Stroke);
    paint.set_color(to_skia_color(color));
    paint.set_stroke_width(width);
    paint.set_stroke_join(Join::Miter);
    if let Some(resolved) = resolve_dash_pattern(style, width, perimeter_px, dash) {
        paint.set_stroke_cap(to_skia_cap(resolved.cap));
        // Skia can drop zero-length segments on curved paths even with Round/Square caps; keep a
        // tiny positive `on` while preserving the exact period `on + off`.
        let (on, off) = if resolved.on < 1e-3 && resolved.cap != StrokeCap::Butt {
            let eps = 0.01f32.min(resolved.off * 0.5);
            (eps, (resolved.on + resolved.off - eps).max(0.01))
        } else {
            (resolved.on, resolved.off)
        };
        paint.set_path_effect(PathEffect::dash(&[on, off], 0.0));
    } else if let Some(p) = dash {
        paint.set_stroke_cap(to_skia_cap(p.cap));
    }
    Some(paint)
}
