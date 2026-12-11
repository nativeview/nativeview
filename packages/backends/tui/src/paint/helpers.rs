//! Stateless color-fill, contrast, and text-run attribute helpers for [`super::CellReplaySink`].

use nativeview_abi::{ColorRgba, NodeId, NvTextRun};
use nativeview_compositor::{PluginPaintPhase, SceneParagraph};
use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_store::NodeStore;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{FontStyle, TextDecoration};
use nativeview_tables::InteractionState;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, contrast_ratio, relative_luminance, TermColor};
use crate::table_system::{TuiPainter, TuiTableRegistry};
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

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_plugin_op(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    opacity: f32,
    clip: CellRect,
    world: LayoutRect,
    store: &NodeStore,
    registry: &TuiTableRegistry,
    focused_node: Option<NodeId>,
    interaction: &InteractionTracker,
    node_id: NodeId,
    inherited_text_color: ColorRgba,
    phase: PluginPaintPhase,
    is_dark_color_scheme: bool,
    mut presenter: Option<&mut crate::raster::PixelPresenter>,
) -> Option<(u16, u16)> {
    let mask = registry.active_phase_mask(store, node_id, phase);
    if mask == 0 {
        return None;
    }
    let bounds = metrics.snap_rect(world);
    if bounds.is_empty() || clip.is_empty() || clip.intersect(bounds).is_empty() {
        return None;
    }
    let is_focused = focused_node == Some(node_id);
    let istate = interaction.state(node_id);
    let is_hovered = istate.contains(InteractionState::HOVER);
    let is_active = istate.contains(InteractionState::ACTIVE);
    let mut caret = None;
    registry.for_each_in_mask(mask, |sys| {
        let mut painter = TuiPainter::with_presenter(
            grid,
            bounds,
            clip,
            metrics,
            mode_2027,
            opacity,
            inherited_text_color,
            is_dark_color_scheme,
            is_focused,
            is_hovered,
            is_active,
            presenter.as_deref_mut(),
        );
        let _ = sys.paint(store, node_id, &mut painter);
        if let Some(pos) = painter.caret() {
            caret = Some(pos);
        }
    });
    caret
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_scrollbar_thumb_cells(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    effective_opacity: f32,
    clip: CellRect,
    active_border: Option<(LayoutRect, (i32, i32, i32, i32))>,
    world: LayoutRect,
    color: ColorRgba,
) {
    let effective = apply_opacity(color, effective_opacity);
    if effective.a == 0 || clip.is_empty() {
        return;
    }
    let (x0, y0, x1, y1) = metrics.snap_rect_signed(world);
    let eff_x1 = if x1 <= x0 { x0 + 1 } else { x1 };
    let eff_y1 = if y1 <= y0 { y0 + 1 } else { y1 };
    let vertical = world.height >= world.width;
    let mut sx = x0.max(i32::from(clip.x));
    let mut ex = eff_x1.min(i32::from(clip.right()));
    let mut sy = y0.max(i32::from(clip.y));
    let mut ey = eff_y1.min(i32::from(clip.bottom()));
    if let Some((b_world, (bx0, by0, bx1, by1))) = active_border {
        let tol = 4.0;
        let inside_border = world.x >= b_world.x - tol
            && world.y >= b_world.y - tol
            && world.x + world.width <= b_world.x + b_world.width + tol
            && world.y + world.height <= b_world.y + b_world.height + tol;
        if inside_border {
            if vertical && bx1 - bx0 >= 4 && sx >= bx1 - 1 {
                sx = (bx1 - 2).max(i32::from(clip.x));
                ex = (sx + 1).min(i32::from(clip.right()));
                let inner_top = (by0 + 1).max(i32::from(clip.y));
                let inner_bot = (by1 - 1).min(i32::from(clip.bottom()));
                sy = sy.max(inner_top);
                ey = ey.min(inner_bot);
                if sy >= ey && inner_bot > inner_top {
                    sy = inner_bot - 1;
                    ey = inner_bot;
                }
            } else if !vertical && by1 - by0 >= 4 && sy >= by1 - 1 {
                sy = (by1 - 2).max(i32::from(clip.y));
                ey = (sy + 1).min(i32::from(clip.bottom()));
                let inner_left = (bx0 + 1).max(i32::from(clip.x));
                let inner_right = (bx1 - 1).min(i32::from(clip.right()));
                sx = sx.max(inner_left);
                ex = ex.min(inner_right);
                if sx >= ex && inner_right > inner_left {
                    sx = inner_right - 1;
                    ex = inner_right;
                }
            }
        }
    }
    if sx >= ex || sy >= ey {
        return;
    }
    let glyph = if vertical { '┃' } else { '━' };
    for cy in sy..ey {
        let uy = cy as u16;
        for cx in sx..ex {
            let ux = cx as u16;
            let existing_bg = grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
            let bg_rgba = grid.cell_bg_rgba(ux, uy);
            let fg_rgba = blend_over(effective, bg_rgba);
            grid.set_char(
                ux,
                uy,
                glyph,
                TermColor::from_rgba(fg_rgba),
                existing_bg,
                CellAttrs::NONE,
            );
        }
    }
}
