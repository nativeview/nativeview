//! Zero-allocation terminal cell rendering for `nv.text_input` (single-line + multiline,
//! horizontal/vertical scroll, selection reverse-video, placeholder dimming, password bullets,
//! IME preedit underline, `nv.res.text_input_spans` styling, and hardware caret anchoring).

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, for_each_cell_line, grapheme_width, muted_glyph_color, BorderGlyphs,
    CellAttrs, CellRect, TuiPainter, WrapOptions,
};
use nativeview_engine::editing::{clamp_grapheme_boundary, TextFocusState};
use nativeview_store::{NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{Interaction, TextContent, Visual};
use nativeview_text_input::{
    clamp_span_to_text, effective_multiline, is_password_input, InputKind, TextInput,
    TextInputRef, TextInputSpan, TextInputSpans, TextInputSpansView,
};
use unicode_segmentation::UnicodeSegmentation;

const FOCUS_RING_COLOR: ColorRgba = ColorRgba::rgb(59, 130, 246);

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
    let has_border = store
        .try_row::<Visual>(node)
        .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
    let base = painter.content_rect(store, node);
    let inner_y = if !multiline && base.height > 1 {
        base.y.saturating_add((base.height - 1) / 2)
    } else {
        base.y
    };
    let effective_h = if multiline { base.height } else { 1 };
    (CellRect::new(base.x, inner_y, base.width, effective_h), has_border)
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
    let cell_bg = painter.bg_rgba_at(inner.x, inner.y);
    let focus_color = ensure_min_contrast(FOCUS_RING_COLOR, cell_bg, 3.0);

    if !disabled && (has_border || (w >= 3 && h >= 3)) {
        if is_focused || painter.is_active() {
            painter.stroke_focus_ring(CellRect::new(0, 0, w, h), focus_color);
        } else if painter.is_hovered() {
            painter.stroke_border(
                CellRect::new(0, 0, w, h),
                BorderGlyphs::SHARP,
                focus_color,
                CellAttrs::NONE,
            );
        }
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

    let muted_fg = ensure_min_contrast(
        muted_glyph_color(painter.is_dark_color_scheme()),
        cell_bg,
        3.0,
    );
    let base_fg = if disabled {
        muted_fg
    } else {
        let raw_fg = {
            let inherited = painter.inherited_text_color();
            if inherited.a > 0 {
                inherited
            } else if painter.is_dark_color_scheme() {
                ColorRgba::WHITE
            } else {
                ColorRgba::BLACK
            }
        };
        ensure_min_contrast(raw_fg, cell_bg, 4.5)
    };
    let base_attrs = CellAttrs::NONE;
    let placeholder_fg = muted_fg;

    let caret_byte = clamp_grapheme_boundary(committed, focus.caret_byte_index);
    let selection = if is_focused && preedit.is_none() {
        focus.selection_range()
    } else {
        None
    };
    let spans = resolve_spans(store, ti, is_secure);
    let show_caret = is_focused && !read_only && !disabled;
    let is_rtl = painter.is_rtl(store, node);

    if committed.is_empty() && preedit.is_none() {
        let placeholder = ti.placeholder();
        if !placeholder.is_empty() {
            let ph_x = if is_rtl {
                let ph_cols = painter
                    .measure_text_cols(placeholder)
                    .min(usize::from(inner.width)) as u16;
                inner.x.saturating_add(inner.width.saturating_sub(ph_cols))
            } else {
                inner.x
            };
            painter.with_clip(inner, |p| {
                p.draw_text(
                    ph_x,
                    inner.y,
                    placeholder,
                    placeholder_fg,
                    CellAttrs::DIM,
                );
            });
        }
        if show_caret {
            let caret_x = if is_rtl {
                inner.right().saturating_sub(1)
            } else {
                inner.x
            };
            painter.set_caret(caret_x, inner.y);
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
            is_focused,
            show_caret,
            is_rtl,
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
            is_rtl,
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
    is_rtl: bool,
    painter: &mut TuiPainter<'_>,
) {
    let mode_2027 = painter.mode_2027();
    let preedit_cols = preedit.map_or(0, |p| display_width_slice(p, false, mode_2027));
    let caret_col = display_width_slice(&committed[..caret_byte], is_secure, mode_2027)
        .saturating_add(preedit_cols);
    let visible_cols = usize::from(inner.width).max(1);
    let caret_gw = if preedit.is_some() || is_secure {
        1usize
    } else {
        committed[caret_byte..]
            .graphemes(true)
            .next()
            .map_or(1, |g| usize::from(grapheme_width(g, mode_2027)).max(1))
            .min(visible_cols)
    };
    let max_rel_caret = visible_cols.saturating_sub(caret_gw);
    let mut scroll_cols = if is_focused && caret_col > max_rel_caret {
        caret_col - max_rel_caret
    } else {
        0
    };
    // Align `scroll_cols` to a grapheme start boundary so a wide leading CJK/emoji glyph is never
    // half-clipped into a blank cell at column 0.
    if scroll_cols > 0 && !is_secure {
        let mut scan_col = 0usize;
        let mut adjust = |seg: &str| {
            for g in seg.graphemes(true) {
                let gw = usize::from(grapheme_width(g, mode_2027));
                if gw == 0 {
                    continue;
                }
                if scan_col < scroll_cols && scan_col + gw > scroll_cols {
                    let next_start = scan_col + gw;
                    if next_start <= caret_col && caret_col + caret_gw <= next_start + visible_cols {
                        scroll_cols = next_start;
                    } else if caret_col + caret_gw <= scan_col + visible_cols {
                        scroll_cols = scan_col;
                    }
                    return true;
                }
                scan_col += gw;
                if scan_col >= scroll_cols {
                    return true;
                }
            }
            false
        };
        if let Some(pre) = preedit {
            if !adjust(&committed[..caret_byte]) && !adjust(pre) {
                let _ = adjust(&committed[caret_byte..]);
            }
        } else {
            let _ = adjust(committed);
        }
    }

    let total_cols = display_width_slice(committed, is_secure, mode_2027).saturating_add(preedit_cols);
    let rtl_pad = if is_rtl && scroll_cols == 0 && total_cols < visible_cols {
        (visible_cols - total_cols) as u16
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
                    let local_x = inner
                        .x
                        .saturating_add(rtl_pad)
                        .saturating_add((*col - scroll_cols) as u16);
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
        let rel_caret = (usize::from(rtl_pad) + caret_col.saturating_sub(scroll_cols))
            .min(visible_cols - 1) as u16;
        let local_x = inner.x.saturating_add(rel_caret);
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
    is_focused: bool,
    show_caret: bool,
    is_rtl: bool,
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
    // `for_each_cell_line` already emits an empty trailing `CellLine` for trailing `\n`, and
    // `fallback_pos` tracks the last line whose `byte_start <= caret_byte` so carets sitting
    // inside trimmed multi-space soft-wrap gaps stay on that line instead of jumping to doc end.
    let mut caret_pos: Option<(usize, usize)> = None;
    let mut fallback_pos = (0usize, 0usize);
    let mut line_idx = 0usize;
    for_each_cell_line(committed, opts, |line| {
        if caret_pos.is_none() && caret_byte >= line.byte_start && caret_byte <= line.byte_end {
            let prefix = &committed[line.byte_start..caret_byte];
            let c = display_width_slice(prefix, false, mode_2027);
            caret_pos = Some((line_idx, c));
        }
        if line.byte_start <= caret_byte {
            fallback_pos = (line_idx, line.cols);
        }
        line_idx += 1;
    });
    let (caret_row, mut caret_col) = caret_pos.unwrap_or(fallback_pos);
    if let Some(pre) = preedit {
        caret_col = caret_col.saturating_add(display_width_slice(pre, false, mode_2027));
    }

    let scroll_rows = if is_focused && caret_row >= visible_rows {
        caret_row + 1 - visible_rows
    } else {
        0
    };

    // Pass 2: paint visible lines in `scroll_rows .. scroll_rows + visible_rows`.
    let preedit_cols = preedit.map_or(0, |p| display_width_slice(p, false, mode_2027));
    let mut caret_line_rtl_pad = 0u16;
    let mut span_cursor = 0usize;
    let mut row = 0usize;
    painter.with_clip(inner, |p| {
        for_each_cell_line(committed, opts, |line| {
            let cur_row = row;
            row += 1;
            if cur_row < scroll_rows || cur_row >= scroll_rows + visible_rows {
                return;
            }
            let line_total_cols = if cur_row == caret_row {
                line.cols.saturating_add(preedit_cols)
            } else {
                line.cols
            };
            let line_rtl_pad = if is_rtl && line_total_cols < max_cols {
                (max_cols - line_total_cols) as u16
            } else {
                0
            };
            if cur_row == caret_row {
                caret_line_rtl_pad = line_rtl_pad;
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
                                inner.x.saturating_add(line_rtl_pad).saturating_add(col as u16),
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
                        inner.x.saturating_add(line_rtl_pad).saturating_add(col as u16),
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
                            inner.x.saturating_add(line_rtl_pad).saturating_add(col as u16),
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
            .saturating_add(
                (usize::from(caret_line_rtl_pad) + caret_col).min(max_cols.saturating_sub(1)) as u16,
            );
        painter.set_caret(local_x, local_y);
    }
}
