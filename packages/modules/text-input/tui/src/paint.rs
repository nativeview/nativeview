//! Zero-allocation terminal cell rendering for `nv.text_input` (single-line + multiline,
//! horizontal/vertical scroll, selection reverse-video, placeholder dimming, password bullets,
//! IME preedit underline, `nv.res.text_input_spans` styling, and hardware caret anchoring).

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    for_each_cell_line, grapheme_width, CellAttrs, CellRect, TuiPainter, WrapOptions,
};
use nativeview_engine::editing::{clamp_grapheme_boundary, TextFocusState};
use nativeview_store::{NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{Interaction, Layout, TextContent, Visual};
use nativeview_text_input::{
    clamp_span_to_text, effective_multiline, is_password_input, InputKind, TextInput,
    TextInputRef, TextInputSpan, TextInputSpans, TextInputSpansView,
};
use unicode_segmentation::UnicodeSegmentation;

const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(59, 130, 246);
const PLACEHOLDER_DARK: ColorRgba = ColorRgba::rgb(148, 163, 184);
const PLACEHOLDER_LIGHT: ColorRgba = ColorRgba::rgb(100, 116, 139);
const DISABLED_COLOR: ColorRgba = ColorRgba::rgb(120, 128, 140);

#[inline]
fn raw_value<'a>(store: &'a NodeStore, node: NodeId, ti: TextInputRef<'a>) -> &'a str {
    let v = ti.value();
    if !v.is_empty() {
        return v;
    }
    store
        .try_row::<TextContent>(node)
        .map(|t| t.text())
        .unwrap_or("")
}

#[inline]
fn resolve_spans<'a>(
    store: &'a NodeStore,
    ti: TextInputRef<'a>,
    is_secure: bool,
) -> Option<TextInputSpansView<'a>> {
    if is_secure {
        return None;
    }
    let handle = ti.spans();
    if handle == ResourceId::NONE {
        return None;
    }
    store
        .resource::<TextInputSpans>(handle)
        .filter(|v| !v.is_empty())
}

#[inline]
fn inner_rect_for(
    store: &NodeStore,
    node: NodeId,
    painter: &TuiPainter<'_>,
    multiline: bool,
) -> (CellRect, bool) {
    let (w, h) = (painter.width(), painter.height());
    let metrics = painter.metrics();
    let has_border = store
        .try_row::<Visual>(node)
        .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);

    let (pad_l, pad_r, pad_t, pad_b) = store
        .try_row::<Layout>(node)
        .map(|l| {
            let cols = |len: nativeview_store::Length| -> u16 {
                if len.is_points() && len.value() > 0.0 {
                    (len.value() / metrics.cell_width).round() as u16
                } else {
                    0
                }
            };
            let rows = |len: nativeview_store::Length| -> u16 {
                if len.is_points() && len.value() > 0.0 {
                    (len.value() / metrics.cell_height).round() as u16
                } else {
                    0
                }
            };
            (
                cols(l.padding_left()),
                cols(l.padding_right()),
                rows(l.padding_top()),
                rows(l.padding_bottom()),
            )
        })
        .unwrap_or((0, 0, 0, 0));

    let border_x: u16 = if has_border && w >= 3 { 1 } else { 0 };
    let border_y: u16 = if has_border && h >= 3 && w >= 3 { 1 } else { 0 };

    let mut inset_l = pad_l.max(border_x);
    let mut inset_r = pad_r.max(border_x);
    if inset_l.saturating_add(inset_r) >= w {
        inset_l = border_x.min(w.saturating_sub(1));
        inset_r = 0;
    }
    let mut inset_t = pad_t.max(border_y);
    let mut inset_b = pad_b.max(border_y);
    if inset_t.saturating_add(inset_b) >= h {
        inset_t = border_y.min(h.saturating_sub(1));
        inset_b = 0;
    }

    let inner_w = w.saturating_sub(inset_l.saturating_add(inset_r)).max(1);
    let inner_h = h.saturating_sub(inset_t.saturating_add(inset_b)).max(1);
    let inner_y = if !multiline && inner_h > 1 {
        inset_t.saturating_add((inner_h - 1) / 2)
    } else {
        inset_t
    };
    let effective_h = if multiline { inner_h } else { 1 };
    (CellRect::new(inset_l, inner_y, inner_w, effective_h), has_border)
}

#[inline]
fn span_at(
    spans: Option<TextInputSpansView<'_>>,
    text: &str,
    byte: usize,
    cursor: &mut usize,
) -> Option<TextInputSpan> {
    let view = spans?;
    let len = view.len();
    while *cursor < len {
        let s = view.get(*cursor)?;
        let Some((cs, ce)) = clamp_span_to_text(s, text) else {
            *cursor += 1;
            continue;
        };
        if ce <= byte {
            *cursor += 1;
            continue;
        }
        if byte >= cs && byte < ce {
            return Some(s);
        }
        break;
    }
    None
}

#[inline]
fn apply_span_style(
    span: Option<TextInputSpan>,
    base_fg: ColorRgba,
    base_attrs: CellAttrs,
) -> (ColorRgba, Option<ColorRgba>, CellAttrs) {
    let Some(s) = span else {
        return (base_fg, None, base_attrs);
    };
    let fg = s.color().unwrap_or(base_fg);
    let bg = s.background();
    let mut attrs = base_attrs;
    if s.font_weight >= 600 {
        attrs = attrs.union(CellAttrs::BOLD);
    }
    if s.flags.italic() {
        attrs = attrs.union(CellAttrs::ITALIC);
    }
    if s.flags.underline() {
        attrs = attrs.union(CellAttrs::UNDERLINE);
    }
    if s.flags.strikethrough() {
        attrs = attrs.union(CellAttrs::STRIKE);
    }
    (fg, bg, attrs)
}

#[inline]
fn display_width_slice(text: &str, is_secure: bool, mode_2027: bool) -> usize {
    if is_secure {
        text.graphemes(true).count()
    } else {
        text.graphemes(true)
            .map(|g| usize::from(grapheme_width(g, mode_2027)))
            .sum()
    }
}

pub(crate) fn paint_text_input(
    store: &NodeStore,
    node: NodeId,
    focus: &TextFocusState,
    painter: &mut TuiPainter<'_>,
) -> bool {
    let Some(ti) = store.try_row::<TextInput>(node) else {
        return false;
    };
    if ti.input_kind() == InputKind::Hidden {
        return false;
    }
    let (w, h) = (painter.width(), painter.height());
    if w == 0 || h == 0 {
        return false;
    }

    let disabled = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.disabled());
    let read_only = ti.read_only();
    let is_secure = is_password_input(ti);
    let is_multiline = effective_multiline(ti);
    let is_focused = painter.is_focused() && focus.focused_node == Some(node);

    let (inner, has_border) = inner_rect_for(store, node, painter, is_multiline);

    if is_focused && !disabled && (has_border || (w >= 3 && h >= 3)) {
        painter.stroke_focus_ring(CellRect::new(0, 0, w, h), FOCUS_RING_COLOR);
    }

    let committed = if is_focused {
        focus
            .uncontrolled_value
            .as_deref()
            .unwrap_or_else(|| raw_value(store, node, ti))
    } else {
        raw_value(store, node, ti)
    };
    let preedit = if is_focused {
        focus.ime_preedit.as_deref().filter(|p| !p.is_empty())
    } else {
        None
    };

    let base_fg = if disabled {
        DISABLED_COLOR
    } else {
        let inherited = painter.inherited_text_color();
        if inherited.a > 0 {
            inherited
        } else if painter.is_dark_color_scheme() {
            ColorRgba::WHITE
        } else {
            ColorRgba::BLACK
        }
    };
    let base_attrs = if disabled {
        CellAttrs::DIM
    } else {
        CellAttrs::NONE
    };
    let placeholder_fg = if painter.is_dark_color_scheme() {
        PLACEHOLDER_DARK
    } else {
        PLACEHOLDER_LIGHT
    };

    let caret_byte = clamp_grapheme_boundary(committed, focus.caret_byte_index);
    let selection = if is_focused && preedit.is_none() {
        focus.selection_range()
    } else {
        None
    };
    let spans = resolve_spans(store, ti, is_secure);
    let show_caret = is_focused && !read_only && !disabled;

    if committed.is_empty() && preedit.is_none() {
        let placeholder = ti.placeholder();
        if !placeholder.is_empty() {
            painter.with_clip(inner, |p| {
                p.draw_text(
                    inner.x,
                    inner.y,
                    placeholder,
                    placeholder_fg,
                    CellAttrs::DIM,
                );
            });
        }
        if show_caret {
            painter.set_caret(inner.x, inner.y);
        }
        return true;
    }

    if is_multiline {
        paint_multiline(
            committed,
            caret_byte,
            preedit,
            selection,
            spans,
            inner,
            base_fg,
            base_attrs,
            show_caret,
            painter,
        );
    } else {
        paint_single_line(
            committed,
            caret_byte,
            preedit,
            selection,
            spans,
            is_secure,
            inner,
            base_fg,
            base_attrs,
            is_focused,
            show_caret,
            painter,
        );
    }

    true
}

#[allow(clippy::too_many_arguments)]
fn paint_single_line(
    committed: &str,
    caret_byte: usize,
    preedit: Option<&str>,
    selection: Option<(usize, usize)>,
    spans: Option<TextInputSpansView<'_>>,
    is_secure: bool,
    inner: CellRect,
    base_fg: ColorRgba,
    base_attrs: CellAttrs,
    is_focused: bool,
    show_caret: bool,
    painter: &mut TuiPainter<'_>,
) {
    let mode_2027 = painter.mode_2027();
    let preedit_cols = preedit.map_or(0, |p| display_width_slice(p, false, mode_2027));
    let caret_col = display_width_slice(&committed[..caret_byte], is_secure, mode_2027)
        .saturating_add(preedit_cols);
    let visible_cols = usize::from(inner.width);
    let usable = visible_cols.saturating_sub(1);
    let scroll_cols = if is_focused && caret_col > usable {
        caret_col - usable
    } else {
        0
    };

    let mut span_cursor = 0usize;
    let mut col = 0usize;

    painter.with_clip(inner, |p| {
        let mut emit_segment = |segment: &str,
                                byte_offset: usize,
                                is_preedit: bool,
                                col: &mut usize,
                                span_cursor: &mut usize| {
            for (gi, g) in segment.grapheme_indices(true) {
                let (glyph, gw) = if is_secure && !is_preedit {
                    ("•", 1u8)
                } else {
                    (g, grapheme_width(g, mode_2027))
                };
                if gw == 0 {
                    continue;
                }
                let gw_usize = usize::from(gw);
                if *col >= scroll_cols + visible_cols {
                    *col += gw_usize;
                    continue;
                }
                if *col >= scroll_cols && *col + gw_usize <= scroll_cols + visible_cols {
                    let abs_byte = byte_offset + gi;
                    let (fg, bg, mut attrs) = if is_preedit {
                        (base_fg, None, base_attrs.union(CellAttrs::UNDERLINE))
                    } else {
                        let sp = span_at(spans, committed, abs_byte, span_cursor);
                        apply_span_style(sp, base_fg, base_attrs)
                    };
                    if !is_preedit
                        && let Some((sel_s, sel_e)) = selection
                        && abs_byte >= sel_s
                        && abs_byte < sel_e
                    {
                        attrs = attrs.union(CellAttrs::REVERSE);
                    }
                    let local_x = inner.x.saturating_add((*col - scroll_cols) as u16);
                    p.put_grapheme(local_x, inner.y, glyph, gw, fg, bg, attrs);
                }
                *col += gw_usize;
            }
        };

        if let Some(pre) = preedit {
            emit_segment(&committed[..caret_byte], 0, false, &mut col, &mut span_cursor);
            emit_segment(pre, caret_byte, true, &mut col, &mut span_cursor);
            emit_segment(
                &committed[caret_byte..],
                caret_byte,
                false,
                &mut col,
                &mut span_cursor,
            );
        } else {
            emit_segment(committed, 0, false, &mut col, &mut span_cursor);
        }
    });

    if show_caret {
        let local_x = inner
            .x
            .saturating_add(caret_col.saturating_sub(scroll_cols).min(usable) as u16);
        painter.set_caret(local_x, inner.y);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_multiline(
    committed: &str,
    caret_byte: usize,
    preedit: Option<&str>,
    selection: Option<(usize, usize)>,
    spans: Option<TextInputSpansView<'_>>,
    inner: CellRect,
    base_fg: ColorRgba,
    base_attrs: CellAttrs,
    show_caret: bool,
    painter: &mut TuiPainter<'_>,
) {
    let mode_2027 = painter.mode_2027();
    let max_cols = usize::from(inner.width).max(1);
    let visible_rows = usize::from(inner.height).max(1);
    let opts = WrapOptions {
        max_cols: Some(max_cols),
        max_lines: 0,
        wrap: true,
        break_all: false,
        break_word: true,
        mode_2027,
    };

    // Pass 1: locate (caret_row, caret_col) without allocating.
    let mut caret_pos: Option<(usize, usize)> = None;
    let mut line_idx = 0usize;
    let mut last_line_end = (0usize, 0usize);
    for_each_cell_line(committed, opts, |line| {
        if caret_pos.is_none() && caret_byte >= line.byte_start && caret_byte <= line.byte_end {
            let prefix = &committed[line.byte_start..caret_byte];
            let c = display_width_slice(prefix, false, mode_2027);
            caret_pos = Some((line_idx, c));
        }
        last_line_end = (line_idx, line.cols);
        line_idx += 1;
    });
    let (mut caret_row, mut caret_col) = caret_pos.unwrap_or(last_line_end);
    if committed.ends_with('\n') && caret_byte == committed.len() {
        caret_row = line_idx;
        caret_col = 0;
    }
    if let Some(pre) = preedit {
        caret_col = caret_col.saturating_add(display_width_slice(pre, false, mode_2027));
    }

    let scroll_rows = if show_caret && caret_row >= visible_rows {
        caret_row + 1 - visible_rows
    } else {
        0
    };

    // Pass 2: paint visible lines in `scroll_rows .. scroll_rows + visible_rows`.
    let mut span_cursor = 0usize;
    let mut row = 0usize;
    painter.with_clip(inner, |p| {
        for_each_cell_line(committed, opts, |line| {
            let cur_row = row;
            row += 1;
            if cur_row < scroll_rows || cur_row >= scroll_rows + visible_rows {
                return;
            }
            let local_y = inner.y.saturating_add((cur_row - scroll_rows) as u16);
            let mut col = 0usize;
            for (gi, g) in line.text.grapheme_indices(true) {
                let abs_byte = line.byte_start + gi;
                if let Some(pre) = preedit
                    && abs_byte == caret_byte
                {
                    for pg in pre.graphemes(true) {
                        let pw = grapheme_width(pg, mode_2027);
                        if pw == 0 {
                            continue;
                        }
                        if col + usize::from(pw) <= max_cols {
                            p.put_grapheme(
                                inner.x.saturating_add(col as u16),
                                local_y,
                                pg,
                                pw,
                                base_fg,
                                None,
                                base_attrs.union(CellAttrs::UNDERLINE),
                            );
                        }
                        col += usize::from(pw);
                    }
                }
                let gw = grapheme_width(g, mode_2027);
                if gw == 0 {
                    continue;
                }
                if col + usize::from(gw) <= max_cols {
                    let sp = span_at(spans, committed, abs_byte, &mut span_cursor);
                    let (fg, bg, mut attrs) = apply_span_style(sp, base_fg, base_attrs);
                    if let Some((sel_s, sel_e)) = selection
                        && abs_byte >= sel_s
                        && abs_byte < sel_e
                    {
                        attrs = attrs.union(CellAttrs::REVERSE);
                    }
                    p.put_grapheme(
                        inner.x.saturating_add(col as u16),
                        local_y,
                        g,
                        gw,
                        fg,
                        bg,
                        attrs,
                    );
                }
                col += usize::from(gw);
            }
            if let Some(pre) = preedit
                && caret_byte == line.byte_end
                && cur_row == caret_row
            {
                for pg in pre.graphemes(true) {
                    let pw = grapheme_width(pg, mode_2027);
                    if pw == 0 {
                        continue;
                    }
                    if col + usize::from(pw) <= max_cols {
                        p.put_grapheme(
                            inner.x.saturating_add(col as u16),
                            local_y,
                            pg,
                            pw,
                            base_fg,
                            None,
                            base_attrs.union(CellAttrs::UNDERLINE),
                        );
                    }
                    col += usize::from(pw);
                }
            }
        });
    });

    if show_caret {
        let local_y = inner
            .y
            .saturating_add(caret_row.saturating_sub(scroll_rows).min(visible_rows - 1) as u16);
        let local_x = inner
            .x
            .saturating_add(caret_col.min(max_cols.saturating_sub(1)) as u16);
        painter.set_caret(local_x, local_y);
    }
}
