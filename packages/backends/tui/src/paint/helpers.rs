//! Stateless color-fill, contrast, and text-run attribute helpers for [`super::CellReplaySink`].

use nativeview_abi::{ColorRgba, NodeId, NvTextRun};
use nativeview_compositor::{PluginPaintPhase, SceneParagraph};
use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_store::NodeStore;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{FontStyle, TextDecoration, TextDecorationStyle};
use nativeview_tables::InteractionState;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::table_system::{TuiPainter, TuiTableRegistry};
use crate::units::{CellMetrics, CellRect};

#[inline]
pub(super) fn transform_world_rect(
    transform: [f32; 6],
    local_rect: LayoutRect,
    wx: f32,
    wy: f32,
) -> LayoutRect {
    let rx0 = wx + local_rect.x;
    let ry0 = wy + local_rect.y;
    let rx1 = rx0 + local_rect.width;
    let ry1 = ry0 + local_rect.height;
    let [a, b, c, d, tx, ty] = transform;
    let p0x = a * rx0 + c * ry0 + tx;
    let p0y = b * rx0 + d * ry0 + ty;
    let p1x = a * rx1 + c * ry0 + tx;
    let p1y = b * rx1 + d * ry0 + ty;
    let p2x = a * rx0 + c * ry1 + tx;
    let p2y = b * rx0 + d * ry1 + ty;
    let p3x = a * rx1 + c * ry1 + tx;
    let p3y = b * rx1 + d * ry1 + ty;
    let min_x = p0x.min(p1x).min(p2x).min(p3x);
    let max_x = p0x.max(p1x).max(p2x).max(p3x);
    let min_y = p0y.min(p1y).min(p2y).min(p3y);
    let max_y = p0y.max(p1y).max(p2y).max(p3y);
    LayoutRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    }
}

#[inline]
pub(super) fn clamp_rounded_clip(
    rect: LayoutRect,
    radius: f32,
    metrics: CellMetrics,
) -> Option<(LayoutRect, f32)> {
    let min_cell_r = metrics.cell_width.max(metrics.cell_height);
    if !radius.is_finite() || radius < min_cell_r || rect.width <= 0.0 || rect.height <= 0.0 {
        return None;
    }
    let clamped = radius.min(rect.width * 0.5).min(rect.height * 0.5);
    (clamped >= min_cell_r).then_some((rect, clamped))
}

#[inline]
pub(super) fn is_cell_clipped_by_rounded(
    ux: u16,
    uy: u16,
    metrics: CellMetrics,
    stack: &[Option<(LayoutRect, f32)>],
) -> bool {
    let cw = metrics.cell_width;
    let ch = metrics.cell_height;
    let cx0 = f32::from(ux) * cw;
    let cx1 = cx0 + cw;
    let cy0 = f32::from(uy) * ch;
    let cy1 = cy0 + ch;
    let mid_x = 0.5 * (cx0 + cx1);
    let mid_y = 0.5 * (cy0 + cy1);
    for entry in stack {
        let Some((rect, r)) = *entry else {
            continue;
        };
        let rx0 = rect.x;
        let ry0 = rect.y;
        let rx1 = rect.x + rect.width;
        let ry1 = rect.y + rect.height;
        let dx = if mid_x < rx0 + r {
            (rx0 + r) - cx0.max(rx0)
        } else if mid_x > rx1 - r {
            cx1.min(rx1) - (rx1 - r)
        } else {
            0.0
        };
        if dx <= 0.0 {
            continue;
        }
        let dy = if mid_y < ry0 + r {
            (ry0 + r) - cy0.max(ry0)
        } else if mid_y > ry1 - r {
            cy1.min(ry1) - (ry1 - r)
        } else {
            0.0
        };
        if dy > 0.0 && dx * dx + dy * dy > r * r {
            return true;
        }
    }
    false
}

#[inline]
pub(super) fn first_fill_color(fill: &BackgroundFill) -> Option<ColorRgba> {
    match fill {
        BackgroundFill::Solid(c) => Some(*c),
        BackgroundFill::WideSolid(w) => Some(w.to_srgb_gamut_mapped()),
        BackgroundFill::Linear(g) => g.stops.first().map(|s| s.color),
        BackgroundFill::Radial(g) => g.stops.first().map(|s| s.color),
        BackgroundFill::Conic(g) => g.stops.first().map(|s| s.color),
    }
}

/// Snaps a clip rect, insetting by 1 cell when it matches the owning 4-sided box border at
/// the current clip depth so scrolled/clipped children never overwrite the border frame.
/// Returns `(snapped_clip, border_inset_top_world)` where `border_inset_top_world` is
/// `Some(world.y)` only when the top edge was inflated inward to protect the border row.
pub(super) fn snap_clip_rect(
    metrics: CellMetrics,
    active_border: Option<(LayoutRect, (i32, i32, i32, i32))>,
    world: LayoutRect,
) -> (CellRect, Option<f32>) {
    let mut snapped = metrics.snap_rect(world);
    let orig_y = snapped.y;
    let mut border_inset_top_world = None;
    if let Some((b_world, (bx0, by0, bx1, by1))) = active_border {
        let tol = 2.0;
        let owns_box = (world.x - b_world.x).abs() <= tol
            && (world.y - b_world.y).abs() <= tol
            && ((world.x + world.width) - (b_world.x + b_world.width)).abs() <= tol
            && ((world.y + world.height) - (b_world.y + b_world.height)).abs() <= tol;
        if owns_box {
            let ix0 = (bx0 + 1).max(0) as u16;
            let iy0 = (by0 + 1).max(0) as u16;
            let ix1 = (bx1 - 1).max(0) as u16;
            let iy1 = (by1 - 1).max(0) as u16;
            let inner = CellRect::new(ix0, iy0, ix1.saturating_sub(ix0), iy1.saturating_sub(iy0));
            snapped = snapped.intersect(inner);
            if snapped.y > orig_y {
                border_inset_top_world = Some(world.y);
            }
        }
    }
    (snapped, border_inset_top_world)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_cell_rect(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    rounded_clips: &[Option<(LayoutRect, f32)>],
    rect: LayoutRect,
    radius: f32,
    effective: ColorRgba,
    sx: i32,
    sy: i32,
    ex: i32,
    ey: i32,
) {
    let self_rounded = clamp_rounded_clip(rect, radius, metrics);
    let has_rounded = !rounded_clips.is_empty() || self_rounded.is_some();
    let solid = TermColor::from_rgba(effective);

    if effective.a == 255 && !has_rounded {
        for cy in sy..ey {
            let uy = cy as u16;
            for cx in sx..ex {
                grid.fill_cell_bg(cx as u16, uy, solid);
            }
        }
        return;
    }

    for cy in sy..ey {
        let uy = cy as u16;
        for cx in sx..ex {
            let ux = cx as u16;
            if has_rounded
                && ((!rounded_clips.is_empty()
                    && is_cell_clipped_by_rounded(ux, uy, metrics, rounded_clips))
                    || (self_rounded.is_some()
                        && is_cell_clipped_by_rounded(ux, uy, metrics, &[self_rounded])))
            {
                continue;
            }
            let term = if effective.a == 255 {
                solid
            } else {
                TermColor::from_rgba(blend_over(effective, grid.cell_bg_rgba(ux, uy)))
            };
            grid.fill_cell_bg(ux, uy, term);
        }
    }
}

/// Advances `cursor` monotonically over byte-ordered `runs` to locate the run covering `byte`
/// in O(1) amortized time.
#[inline]
pub(super) fn advance_run_cursor<'a>(
    runs: &'a [NvTextRun],
    cursor: &mut usize,
    byte: usize,
) -> (Option<usize>, Option<&'a NvTextRun>) {
    if runs.is_empty() {
        return (None, None);
    }
    if *cursor < runs.len() && byte < runs[*cursor].text_off.as_usize() {
        *cursor = 0;
    }
    while *cursor < runs.len() {
        let run = &runs[*cursor];
        let start = run.text_off.as_usize();
        let end = start.saturating_add(run.text_len.as_usize());
        if byte < start {
            return (None, runs.first());
        }
        if byte < end {
            return (Some(*cursor), Some(run));
        }
        *cursor += 1;
    }
    (None, runs.first())
}

#[inline]
pub(super) fn attrs_from_run(run: &NvTextRun) -> CellAttrs {
    let mut attrs = CellAttrs::NONE;
    if run.font_weight >= 600 {
        attrs = attrs.union(CellAttrs::BOLD);
    }
    if matches!(
        FontStyle::from_word(u32::from(run.font_style)),
        FontStyle::Italic | FontStyle::Oblique
    ) {
        attrs = attrs.union(CellAttrs::ITALIC);
    }
    let deco = TextDecoration::from_bits_truncate(run.text_decoration);
    if deco.contains(TextDecoration::UNDERLINE) {
        let style_attr = match TextDecorationStyle::from_word(u32::from(run.text_decoration_style)) {
            TextDecorationStyle::Solid => CellAttrs::UNDERLINE,
            TextDecorationStyle::Double => CellAttrs::UNDERLINE_DOUBLE,
            TextDecorationStyle::Dotted => CellAttrs::UNDERLINE_DOTTED,
            TextDecorationStyle::Dashed => CellAttrs::UNDERLINE_DASHED,
            TextDecorationStyle::Wavy => CellAttrs::UNDERLINE_WAVY,
        };
        attrs = attrs.union(style_attr);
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

pub(super) fn paint_snapped_caret(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    effective_opacity: f32,
    clip: CellRect,
    world: LayoutRect,
    color: ColorRgba,
) -> Option<((u16, u16), Option<ColorRgba>)> {
    let effective = apply_opacity(color, effective_opacity);
    let (x0, y0, _x1, _y1) = metrics.snap_rect_signed(world);
    if x0 < i32::from(clip.x)
        || x0 >= i32::from(clip.right())
        || y0 < i32::from(clip.y)
        || y0 >= i32::from(clip.bottom())
    {
        return None;
    }
    let mut ux = x0 as u16;
    let uy = y0 as u16;
    if grid.get(ux, uy).is_some_and(|c| c.is_continuation()) && ux > clip.x {
        ux -= 1;
    }
    let bg_rgba = grid.cell_bg_rgba(ux, uy);
    let blended = blend_over(effective, bg_rgba);
    let caret_color = (effective.a > 0).then_some(blended);
    if let Some(cell) = grid.get_mut(ux, uy) {
        cell.attrs = cell.attrs.union(CellAttrs::REVERSE);
        if effective.a > 0 {
            cell.fg = TermColor::from_rgba(blended);
        }
    }
    Some(((ux, uy), caret_color))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_plugin_op(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    opacity: f32,
    clip: CellRect,
    snapped: (i32, i32, i32, i32),
    store: &NodeStore,
    registry: &TuiTableRegistry,
    focused_node: Option<NodeId>,
    interaction: &InteractionTracker,
    node_id: NodeId,
    inherited_text_color: ColorRgba,
    phase: PluginPaintPhase,
    is_dark_color_scheme: bool,
    mut presenter: Option<&mut crate::raster::PixelPresenter>,
) -> Option<((u16, u16), Option<ColorRgba>)> {
    let mask = registry.active_phase_mask(store, node_id, phase);
    if mask == 0 {
        return None;
    }
    let (x0, y0, x1, y1) = snapped;
    if x1 <= x0
        || y1 <= y0
        || clip.is_empty()
        || x1 <= i32::from(clip.x)
        || x0 >= i32::from(clip.right())
        || y1 <= i32::from(clip.y)
        || y0 >= i32::from(clip.bottom())
    {
        return None;
    }
    let bw = (x1 - x0).clamp(0, i32::from(u16::MAX)) as u16;
    let bh = (y1 - y0).clamp(0, i32::from(u16::MAX)) as u16;
    let is_focused = focused_node == Some(node_id);
    let istate = interaction.state(node_id);
    let is_hovered = istate.contains(InteractionState::HOVER);
    let is_active = istate.contains(InteractionState::ACTIVE);
    let mut caret = None;
    registry.for_each_in_mask(mask, |sys| {
        let mut painter = TuiPainter::with_presenter(
            grid,
            x0,
            y0,
            bw,
            bh,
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
        )
        .with_param_overrides(registry.param_overrides_of(node_id));
        let _ = sys.paint(store, node_id, &mut painter);
        if let Some(pos) = painter.caret() {
            caret = Some((pos, painter.caret_color()));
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
) -> Option<(i32, i32, i32, i32)> {
    let effective = apply_opacity(color, effective_opacity);
    if effective.a == 0 || clip.is_empty() {
        return None;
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
        return None;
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
    Some((sx, sy, ex, ey))
}
