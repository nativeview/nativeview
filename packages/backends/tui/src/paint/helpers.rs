//! Stateless color-fill, contrast, and text-run attribute helpers for [`super::CellReplaySink`].

use nativeview_abi::{ColorRgba, NvTextRun};
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{FontStyle, TextDecoration};

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::units::{CellMetrics, CellRect};

#[inline]
pub(super) fn first_fill_color(fill: &BackgroundFill) -> Option<ColorRgba> {
    match fill {
        BackgroundFill::Solid(c) => Some(*c),
        BackgroundFill::WideSolid(w) => Some(w.to_srgb_gamut_mapped()),
        BackgroundFill::Linear(g) => g.stops.first().map(|s| s.color),
        BackgroundFill::Radial(g) => g.stops.first().map(|s| s.color),
    }
}

/// Linearized sRGB channel luminance (`0.0..=1.0`) for WCAG contrast checks.
#[inline]
fn srgb_channel_lum(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Relative luminance in `[0.0, 1.0]` per WCAG 2.1.
#[inline]
pub(super) fn relative_luminance(c: ColorRgba) -> f32 {
    0.2126 * srgb_channel_lum(c.r)
        + 0.7152 * srgb_channel_lum(c.g)
        + 0.0722 * srgb_channel_lum(c.b)
}

/// WCAG contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
#[inline]
pub(super) fn contrast_ratio(a: ColorRgba, b: ColorRgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Ensures a focus-ring stroke color has at least `3.0:1` contrast against `bg`, brightening it
/// on dark backgrounds or darkening it on light backgrounds when needed.
#[inline]
pub(super) fn ensure_focus_contrast(fg: ColorRgba, bg: ColorRgba) -> ColorRgba {
    if contrast_ratio(fg, bg) >= 3.0 {
        return fg;
    }
    let bg_l = relative_luminance(bg);
    if bg_l < 0.25 {
        ColorRgba::rgba(125, 211, 252, 255)
    } else {
        ColorRgba::rgba(15, 23, 42, 255)
    }
}

#[inline]
pub(super) fn find_run_for_byte(
    runs: &[NvTextRun],
    byte: usize,
) -> (Option<usize>, Option<&NvTextRun>) {
    for (idx, run) in runs.iter().enumerate() {
        let start = run.text_off.as_usize();
        let end = start.saturating_add(run.text_len.as_usize());
        if byte >= start && byte < end {
            return (Some(idx), Some(run));
        }
    }
    (None, runs.first())
}

#[inline]
pub(super) fn attrs_from_run(run: &NvTextRun) -> CellAttrs {
    let mut attrs = CellAttrs::NONE;
    if run.font_weight >= 600 {
        attrs = attrs.union(CellAttrs::BOLD);
    }
    if run.font_style == (FontStyle::Italic as u8) || run.font_style == (FontStyle::Oblique as u8)
    {
        attrs = attrs.union(CellAttrs::ITALIC);
    }
    let deco = TextDecoration::from_bits_truncate(run.text_decoration);
    if deco.contains(TextDecoration::UNDERLINE) {
        attrs = attrs.union(CellAttrs::UNDERLINE);
    }
    if deco.contains(TextDecoration::LINE_THROUGH) {
        attrs = attrs.union(CellAttrs::STRIKE);
    }
    attrs
}

#[inline]
pub(super) fn is_run_focused(para: &SceneParagraph, idx: usize) -> bool {
    if idx < 128 {
        (para.focused_run_bits & (1u128 << idx)) != 0
    } else {
        para.focused_run_extra.binary_search(&(idx as u32)).is_ok()
    }
}

pub(super) fn paint_backdrop_cells(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    effective_opacity: f32,
    clip: CellRect,
    world: LayoutRect,
    color: ColorRgba,
) {
    let effective = apply_opacity(color, effective_opacity);
    if effective.a == 0 || clip.is_empty() {
        return;
    }
    let (x0, y0, x1, y1) = metrics.snap_rect_signed(world);
    let sx = x0.max(i32::from(clip.x));
    let ex = x1.min(i32::from(clip.right()));
    let sy = y0.max(i32::from(clip.y));
    let ey = y1.min(i32::from(clip.bottom()));
    if sx >= ex || sy >= ey {
        return;
    }
    for cy in sy..ey {
        let uy = cy as u16;
        for cx in sx..ex {
            let ux = cx as u16;
            let bg_rgba = grid.cell_bg_rgba(ux, uy);
            let blended = blend_over(effective, bg_rgba);
            if let Some(cell) = grid.get_mut(ux, uy) {
                cell.bg = TermColor::from_rgba(blended);
                cell.attrs = cell.attrs.union(CellAttrs::DIM);
            }
        }
    }
}
