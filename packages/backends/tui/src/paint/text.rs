//! Plain-text and multi-run paragraph painting onto a [`CellGrid`] sharing
//! [`crate::text::for_each_cell_line`] and [`crate::text::align_offset`] with
//! [`crate::text::CellTextMeasurer`].

use nativeview_abi::ColorRgba;
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::TextAlign;
use unicode_segmentation::UnicodeSegmentation;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::text::{align_offset, for_each_cell_line, grapheme_width, WrapOptions};
use crate::units::{CellMetrics, CellRect};

use super::helpers::{advance_run_cursor, attrs_from_run, is_run_focused};

/// Writes a single grapheme of display width `w` (`1` or `2`) at `(cx, uy)` strictly within
/// `clip`, replacing a width-2 glyph straddling `clip.right() - 1` with a single-column space so
/// it never writes past the clip boundary.
#[allow(clippy::too_many_arguments)]
#[inline]
fn write_clipped_grapheme(
    grid: &mut CellGrid,
    clip: CellRect,
    cx: i32,
    uy: u16,
    g: &str,
    w: u8,
    fg: TermColor,
    bg: TermColor,
    attrs: CellAttrs,
) {
    let clip_left = i32::from(clip.x);
    let clip_right = i32::from(clip.right());
    if cx < clip_left || cx >= clip_right {
        return;
    }
    let ux = cx as u16;
    if cx + i32::from(w) <= clip_right {
        grid.set_grapheme(ux, uy, g, w, fg, bg, attrs, 0);
    } else {
        // Width-2 glyph at `clip.right() - 1` would spill outside `clip`; blank the single cell.
        grid.set_char(ux, uy, ' ', fg, bg, attrs);
    }
}

/// Nudges a single-row text box down into `clip.y` only when a 1-cell border-inset clip pushed
/// the top edge inward (`border_inset_top_world = Some(top_world)`), the text box starts inside
/// the uninflated container (`world.y >= top_world - 0.5`), and its logical bottom extends past
/// `clip.y` yet cell rounding placed it on the border row `clip.y - 1` (e.g. the first option in
/// a bordered `overflow-y: auto` popover whose 1px border inflated to a full cell row).
#[inline]
pub(super) fn nudge_clipped_text_rows(
    world: LayoutRect,
    snapped: (i32, i32, i32, i32),
    clip: CellRect,
    border_inset_top_world: Option<f32>,
    metrics: CellMetrics,
) -> (i32, i32, i32, i32) {
    let (x0, mut y0, x1, mut y1) = snapped;
    if let Some(top_world) = border_inset_top_world
        && y1 == y0 + 1
        && y0 + 1 == i32::from(clip.y)
        && clip.height > 0
        && world.y >= top_world - 0.5
        && world.y + world.height > f32::from(clip.y) * metrics.cell_height + 0.5
    {
        y0 = i32::from(clip.y);
        y1 = y0 + 1;
    }
    (x0, y0, x1, y1)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_plain_text(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    effective_opacity: f32,
    clip: CellRect,
    border_inset_top_world: Option<f32>,
    text: &str,
    world: LayoutRect,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) {
    let snapped = nudge_clipped_text_rows(
        world,
        metrics.snap_rect_signed(world),
        clip,
        border_inset_top_world,
        metrics,
    );
    let _ = paint_plain_text_snapped(
        grid,
        metrics,
        mode_2027,
        effective_opacity,
        clip,
        text,
        world,
        snapped,
        None,
        font_weight,
        text_align,
        color,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_plain_text_snapped(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    effective_opacity: f32,
    clip: CellRect,
    text: &str,
    world: LayoutRect,
    snapped: (i32, i32, i32, i32),
    max_cols_cap: Option<usize>,
    font_weight: u16,
    text_align: TextAlign,
    color: ColorRgba,
) -> bool {
    if text.is_empty() || clip.is_empty() {
        return false;
    }
    let effective = apply_opacity(color, effective_opacity);
    if effective.a == 0 {
        return false;
    }

    let (x0, y0, _x1, y1) = snapped;
    // Use `width_to_cols(world.width)` to match `CellTextMeasurer::max_cols_opt` exactly; when
    // inside an enclosing border, cap `box_cols` only against the right border interior.
    let raw_cols = if world.width.is_finite() && world.width > 0.0 {
        metrics.width_to_cols(world.width).max(1)
    } else {
        0
    };
    let box_cols = match max_cols_cap {
        Some(cap) if raw_cols > 0 => raw_cols.min(cap.max(1)),
        _ => raw_cols,
    };
    let max_cols = if box_cols > 0 { Some(box_cols) } else { None };
    let attrs = if font_weight >= 600 {
        CellAttrs::BOLD
    } else {
        CellAttrs::NONE
    };

    let opts = WrapOptions {
        max_cols,
        max_lines: 0,
        wrap: true,
        break_all: false,
        break_word: true,
        mode_2027,
    };

    let mut painted = false;
    let mut row_idx = 0i32;
    for_each_cell_line(text, opts, |line| {
        let cy = y0 + row_idx;
        row_idx += 1;
        if cy < i32::from(clip.y) || cy >= i32::from(clip.bottom()) || cy >= y1 {
            return;
        }
        let align_shift = align_offset(text_align, box_cols, line.cols) as i32;
        let mut cx = x0 + align_shift;
        let uy = cy as u16;

        for g in line.text.graphemes(true) {
            let w = grapheme_width(g, mode_2027);
            if w == 0 {
                continue;
            }
            if cx >= i32::from(clip.x) && cx < i32::from(clip.right()) {
                let ux = cx as u16;
                let existing_bg = grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
                let bg_rgba = grid.cell_bg_rgba(ux, uy);
                let fg_rgba = blend_over(effective, bg_rgba);
                write_clipped_grapheme(
                    grid,
                    clip,
                    cx,
                    uy,
                    g,
                    w,
                    TermColor::from_rgba(fg_rgba),
                    existing_bg,
                    attrs,
                );
                painted = true;
            }
            cx += i32::from(w);
        }
    });
    painted
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_paragraph(
    grid: &mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    effective_opacity: f32,
    clip: CellRect,
    para: &SceneParagraph,
    world: LayoutRect,
    snapped: (i32, i32, i32, i32),
    max_cols_cap: Option<usize>,
) -> bool {
    if para.text.is_empty() || clip.is_empty() {
        return false;
    }
    let (x0, y0, _x1, y1) = snapped;
    let raw_cols = if world.width.is_finite() && world.width > 0.0 {
        metrics.width_to_cols(world.width).max(1)
    } else {
        0
    };
    let box_cols = match max_cols_cap {
        Some(cap) if raw_cols > 0 => raw_cols.min(cap.max(1)),
        _ => raw_cols,
    };
    let max_cols = if box_cols > 0 { Some(box_cols) } else { None };
    let view = para.as_view();
    let opts = WrapOptions::from_paragraph(&view, max_cols, mode_2027);
    let text_align = TextAlign::from_word(u32::from(para.span.text_align));

    let mut painted = false;
    let mut row_idx = 0i32;
    let mut run_cursor = 0usize;
    for_each_cell_line(&para.text, opts, |line| {
        let cy = y0 + row_idx;
        row_idx += 1;
        if cy < i32::from(clip.y) || cy >= i32::from(clip.bottom()) || cy >= y1 {
            return;
        }
        let align_shift = align_offset(text_align, box_cols, line.cols) as i32;
        let mut cx = x0 + align_shift;
        let uy = cy as u16;

        for (gi, g) in line.text.grapheme_indices(true) {
            let w = grapheme_width(g, mode_2027);
            if w == 0 {
                continue;
            }
            let byte = line.byte_start + gi;
            if cx >= i32::from(clip.x) && cx < i32::from(clip.right()) {
                let (run_idx, run) = advance_run_cursor(&para.runs, &mut run_cursor, byte);
                let ux = cx as u16;
                let existing_bg = grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
                let bg_rgba = grid.cell_bg_rgba(ux, uy);

                let (fg_color, bg_color, mut attrs) = if let Some(r) = run {
                    let r_bg = ColorRgba::from_u32(r.background);
                    let eff_bg = apply_opacity(r_bg, effective_opacity);
                    let (cell_bg_term, cell_bg_rgba) = if eff_bg.a > 0 {
                        let blended_bg = blend_over(eff_bg, bg_rgba);
                        (TermColor::from_rgba(blended_bg), blended_bg)
                    } else {
                        (existing_bg, bg_rgba)
                    };
                    let r_fg = apply_opacity(ColorRgba::from_u32(r.color), effective_opacity);
                    let fg_blended = blend_over(r_fg, cell_bg_rgba);
                    (
                        TermColor::from_rgba(fg_blended),
                        cell_bg_term,
                        attrs_from_run(r),
                    )
                } else {
                    (TermColor::Reset, existing_bg, CellAttrs::NONE)
                };

                if let Some(ri) = run_idx
                    && is_run_focused(para, ri)
                {
                    attrs = attrs.union(CellAttrs::REVERSE);
                }

                write_clipped_grapheme(grid, clip, cx, uy, g, w, fg_color, bg_color, attrs);
                painted = true;
            }
            cx += i32::from(w);
        }
    });
    painted
}
