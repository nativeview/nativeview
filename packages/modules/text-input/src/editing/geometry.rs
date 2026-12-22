//! Renderer-neutral geometry, hit-testing, horizontal scroll, and caret/IME rect helpers for
//! `nv.text_input` over [`nativeview_layout::TextMeasurer`].

use nativeview_engine::editing::{clamp_grapheme_boundary, grapheme_boundaries, grapheme_count};
use nativeview_engine::LayoutRect;
use nativeview_layout::{TextMeasurer, TextStyle};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    resolve_inherited_font, Layout, OverflowWrap, TextContent, Typography, Visual, WhiteSpace,
};

use crate::{effective_multiline, is_password_input, InputKind, TextInput};

/// Default visual caret bar width in logical pixels.
pub const CARET_WIDTH: f32 = 2.0;
/// Default font size (in logical pixels) used when no inherited typography size is set.
pub const DEFAULT_TEXT_INPUT_FONT_SIZE: f32 = 14.0;
/// Default font weight used when no inherited typography weight is set.
pub const DEFAULT_TEXT_INPUT_FONT_WEIGHT: u16 = 400;

/// Constructs a single-line [`TextStyle`] (`WhiteSpace::NoWrap`) for measuring or hit-testing a
/// text-input value with `(font_size, font_weight)`.
#[inline]
pub fn single_line_text_style(font_size: f32, font_weight: u16) -> TextStyle<&'static str> {
    TextStyle {
        font_size,
        font_weight,
        white_space: WhiteSpace::NoWrap,
        ..TextStyle::default()
    }
}

/// Constructs a wrapping multiline [`TextStyle`] (`WhiteSpace::PreWrap`, `OverflowWrap::BreakWord`)
/// matching multiline text-input paint layout.
#[inline]
pub fn multiline_text_style(font_size: f32, font_weight: u16) -> TextStyle<&'static str> {
    TextStyle {
        font_size,
        font_weight,
        white_space: WhiteSpace::PreWrap,
        overflow_wrap: OverflowWrap::BreakWord,
        ..TextStyle::default()
    }
}

/// Returns `true` if `id` is a live node carrying a non-hidden [`TextInput`] row.
#[inline]
pub fn is_text_input_node(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store
            .try_row::<TextInput>(id)
            .is_some_and(|t| t.input_kind() != InputKind::Hidden)
}

/// Returns the committed text string stored on `id` (`TextInput::value`, falling back to `TextContent`).
#[inline]
pub fn raw_text_input_value(store: &NodeStore, id: NodeId) -> &str {
    if let Some(ti) = store.try_row::<TextInput>(id) {
        let v = ti.value();
        if !v.is_empty() {
            return v;
        }
    }
    store
        .try_row::<TextContent>(id)
        .map(|t| t.text())
        .unwrap_or("")
}

/// Returns `true` if `id`'s [`TextInput`] row requests password bullet masking.
#[inline]
pub fn is_secure_node(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<TextInput>(id)
        .is_some_and(is_password_input)
}

/// Returns `true` if `id`'s [`TextInput`] row is multiline.
#[inline]
pub fn is_multiline_node(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<TextInput>(id)
        .is_some_and(effective_multiline)
}

/// The `TextInput::max_length` of `id` in grapheme clusters (`None`: unconstrained).
#[inline]
pub fn max_length_of(store: &NodeStore, id: NodeId) -> Option<usize> {
    store
        .try_row::<TextInput>(id)
        .and_then(|t| t.max_length())
        .map(usize::from)
}

/// Returns `true` if `id`'s [`TextInput`] row is marked read-only.
#[inline]
pub fn is_read_only_node(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<TextInput>(id)
        .is_some_and(|t| t.read_only())
}

/// Resolves the inherited `(font_size, font_weight)` for `id`, defaulting to
/// [`DEFAULT_TEXT_INPUT_FONT_SIZE`] and [`DEFAULT_TEXT_INPUT_FONT_WEIGHT`].
#[inline]
pub fn resolved_typography(store: &NodeStore, id: NodeId) -> (f32, u16) {
    resolve_inherited_font(
        store,
        id,
        DEFAULT_TEXT_INPUT_FONT_SIZE,
        DEFAULT_TEXT_INPUT_FONT_WEIGHT,
    )
}

/// Resolves the inherited font size for `id`, using `fallback` if unset.
#[inline]
pub fn resolved_font_size(store: &NodeStore, id: NodeId, fallback: f32) -> f32 {
    resolve_inherited_font(store, id, fallback, DEFAULT_TEXT_INPUT_FONT_WEIGHT).0
}

/// Resolves the inherited CSS `font-family` string from `id` or its nearest styled ancestor.
#[inline]
pub fn resolved_font_family(store: &NodeStore, id: NodeId) -> &str {
    let mut cur = Some(id);
    for _ in 0..128 {
        let Some(nid) = cur else {
            break;
        };
        if let Some(typo) = store.try_row::<Typography>(nid)
            && typo.is_font_family_explicit()
        {
            let fam = store.text_res(typo.font_family()).trim();
            if !fam.is_empty() {
                return fam;
            }
        }
        cur = store.parent(nid);
    }
    ""
}

/// Sanitizes a display DPI scale factor, replacing non-finite or non-positive values with `1.0`.
#[inline]
pub fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Measures the horizontal caret advance (in logical pixels) at UTF-8 `byte_index` within `text`.
pub fn measure_caret_advance(
    measurer: &dyn TextMeasurer,
    text: &str,
    byte_index: usize,
    font_size: f32,
    font_weight: u16,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let idx = clamp_grapheme_boundary(text, byte_index);
    let style = single_line_text_style(font_size, font_weight);
    measurer.caret_rect(text, &style, None, idx).x
}

/// Computes the padded, vertically centered inner text box for `id` inside its outer `rect`.
pub fn compute_text_input_inner_rect(
    store: &NodeStore,
    id: NodeId,
    rect: LayoutRect,
    font_size: f32,
) -> LayoutRect {
    let (pad_l, pad_r, mut pad_t, pad_b) = store
        .try_row::<Layout>(id)
        .map(|l| {
            let px = |len: nativeview_store::Length| {
                if len.is_points() {
                    len.value().max(0.0)
                } else {
                    0.0
                }
            };
            (
                px(l.padding_left()),
                px(l.padding_right()),
                px(l.padding_top()),
                px(l.padding_bottom()),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0, 0.0));
    let bw = store
        .try_row::<Visual>(id)
        .map(|v| v.border_width())
        .filter(|w| w.is_finite() && *w > 0.0)
        .unwrap_or(0.0);
    let inset_l = pad_l.max(bw);
    let inset_r = pad_r.max(bw);
    let inset_b = pad_b.max(bw);
    let line_h = (font_size * 1.35).max(font_size + 2.0);
    let multiline = is_multiline_node(store, id);
    if !multiline {
        let base_top = pad_t.max(bw);
        let content_h = (rect.height - base_top - inset_b).max(0.0);
        if content_h > line_h + 1.0 {
            pad_t = base_top + (content_h - line_h) * 0.5;
        } else if pad_t == 0.0 && pad_b == 0.0 && rect.height > font_size * 1.4 {
            pad_t = ((rect.height - font_size * 1.35) * 0.5).max(0.0);
        } else {
            pad_t = base_top;
        }
    } else {
        pad_t = pad_t.max(bw);
    }
    LayoutRect {
        x: rect.x + inset_l,
        y: rect.y + pad_t,
        width: (rect.width - inset_l - inset_r).max(1.0),
        height: (rect.height - pad_t - inset_b).max(1.0),
    }
}

/// Computes the inner text box matching `measurer`'s coordinate quantization: on discrete cell-grid
/// measurers ([`TextMeasurer::cell_grid_size`]), border and padding insets are additive whole cells
/// matching `TuiPainter::content_rect`; on continuous pixel measurers, delegates to
/// [`compute_text_input_inner_rect`].
pub fn compute_text_input_inner_rect_for_measurer(
    measurer: &dyn TextMeasurer,
    store: &NodeStore,
    id: NodeId,
    rect: LayoutRect,
    font_size: f32,
) -> LayoutRect {
    let Some((cw, ch)) = measurer.cell_grid_size() else {
        return compute_text_input_inner_rect(store, id, rect, font_size);
    };
    if !cw.is_finite() || !ch.is_finite() || cw <= 0.0 || ch <= 0.0 {
        return compute_text_input_inner_rect(store, id, rect, font_size);
    }
    let x0 = (rect.x / cw).round();
    let x1 = ((rect.x + rect.width) / cw).round().max(x0);
    let y0 = (rect.y / ch).round();
    let y1 = ((rect.y + rect.height) / ch).round().max(y0);
    let w_cols = (x1 - x0).max(0.0) as u16;
    let h_rows = (y1 - y0).max(0.0) as u16;
    if w_cols == 0 || h_rows == 0 {
        return LayoutRect {
            x: x0 * cw,
            y: y0 * ch,
            width: cw,
            height: ch,
        };
    }
    let has_border = store
        .try_row::<Visual>(id)
        .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
    let cols = |len: nativeview_store::Length| -> u16 {
        if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
            (len.value() / cw).round() as u16
        } else {
            0
        }
    };
    let rows = |len: nativeview_store::Length| -> u16 {
        if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
            (len.value() / ch).round() as u16
        } else {
            0
        }
    };
    let (pl, pr, pt, pb) = store
        .try_row::<Layout>(id)
        .map_or((0, 0, 0, 0), |l| {
            (
                cols(l.padding_left()),
                cols(l.padding_right()),
                rows(l.padding_top()),
                rows(l.padding_bottom()),
            )
        });
    let bx = u16::from(has_border && w_cols >= 3);
    let by = u16::from(has_border && h_rows >= 3 && w_cols >= 3);
    let avail_w = w_cols.saturating_sub(bx * 2);
    let avail_h = h_rows.saturating_sub(by * 2);
    let eff_pl = pl.min(avail_w.saturating_sub(1));
    let eff_pr = pr.min(avail_w.saturating_sub(eff_pl).saturating_sub(1));
    let eff_pt = pt.min(avail_h.saturating_sub(1));
    let eff_pb = pb.min(avail_h.saturating_sub(eff_pt).saturating_sub(1));
    let il = bx.saturating_add(eff_pl);
    let ir = bx.saturating_add(eff_pr);
    let it = by.saturating_add(eff_pt);
    let ib = by.saturating_add(eff_pb);
    let inner_w = w_cols.saturating_sub(il.saturating_add(ir)).max(1);
    let base_h = h_rows.saturating_sub(it.saturating_add(ib)).max(1);
    let multiline = is_multiline_node(store, id);
    let inner_y_off = if !multiline && base_h > 1 {
        it.saturating_add((base_h - 1) / 2)
    } else {
        it
    };
    let inner_h = if multiline { base_h } else { 1 };
    LayoutRect {
        x: (x0 + f32::from(il)) * cw,
        y: (y0 + f32::from(inner_y_off)) * ch,
        width: f32::from(inner_w) * cw,
        height: f32::from(inner_h) * ch,
    }
}

/// Hit-tests `(local_x, local_y)` inside a multiline wrapping text box (accounting for vertical
/// caret scroll) to the nearest UAX #29 UTF-8 byte boundary.
#[allow(clippy::too_many_arguments)]
pub fn cursor_byte_index_at_multiline_point(
    measurer: &dyn TextMeasurer,
    committed: &str,
    caret_byte: usize,
    font_size: f32,
    font_weight: u16,
    inner_width: f32,
    inner_height: f32,
    local_x: f32,
    local_y: f32,
) -> usize {
    if committed.is_empty() || !local_x.is_finite() || !local_y.is_finite() {
        return 0;
    }
    let style = multiline_text_style(font_size, font_weight);
    let max_w = Some(inner_width.max(1.0));
    let caret_r = measurer.caret_rect(
        committed,
        &style,
        max_w,
        clamp_grapheme_boundary(committed, caret_byte),
    );
    let line_h = caret_r.height.max(1.0);
    let visible_h = inner_height.max(line_h);
    let caret_bottom = caret_r.y + line_h;
    let scroll_y = if caret_bottom > visible_h {
        caret_bottom - visible_h
    } else {
        0.0
    };
    let raw = measurer
        .hit_test_offset(
            committed,
            &style,
            max_w,
            local_x.max(0.0),
            (local_y + scroll_y).max(0.0),
        )
        .byte_offset;
    clamp_grapheme_boundary(committed, raw)
}

/// Hit-tests `local_x` (in scrolled text coordinates) to the nearest UAX #29 UTF-8 byte boundary.
pub fn cursor_byte_index_at_local_x(
    measurer: &dyn TextMeasurer,
    committed: &str,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    local_x: f32,
) -> usize {
    if committed.is_empty() || !local_x.is_finite() {
        return 0;
    }
    let style = single_line_text_style(font_size, font_weight);
    if is_secure {
        let boundaries = grapheme_boundaries(committed);
        let bullet_count = boundaries.len().saturating_sub(1);
        if bullet_count == 0 {
            return 0;
        }
        let bullets = "•".repeat(bullet_count);
        let bullet_byte = measurer
            .hit_test_offset(&bullets, &style, None, local_x, 0.0)
            .byte_offset;
        let slot = bullets[..bullet_byte].chars().count().min(bullet_count);
        return boundaries[slot];
    }
    let raw = measurer
        .hit_test_offset(committed, &style, None, local_x, 0.0)
        .byte_offset;
    clamp_grapheme_boundary(committed, raw)
}

/// Computes the horizontal scroll offset required to keep the caret visible inside `inner_width`.
pub fn compute_text_input_scroll_x(
    measurer: &dyn TextMeasurer,
    committed: &str,
    caret_byte: usize,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    inner_width: f32,
) -> f32 {
    let caret_byte = clamp_grapheme_boundary(committed, caret_byte);
    let caret_advance = if is_secure {
        let bullets = "•".repeat(grapheme_count(committed));
        let before_bullets = "•".repeat(grapheme_count(&committed[..caret_byte]));
        measure_caret_advance(
            measurer,
            &bullets,
            before_bullets.len(),
            font_size,
            font_weight,
        )
    } else {
        measure_caret_advance(measurer, committed, caret_byte, font_size, font_weight)
    };
    let usable = if let Some((cw, _)) = measurer.cell_grid_size()
        && cw.is_finite()
        && cw > 0.0
    {
        let visible_cols = (inner_width / cw).round().max(1.0);
        (visible_cols - 1.0).max(0.0) * cw
    } else {
        (inner_width - CARET_WIDTH - 2.0).max(1.0)
    };
    if caret_advance > usable {
        caret_advance - usable
    } else {
        0.0
    }
}

/// Computes the unsnapped logical caret or IME preedit rectangle and returns `(rect, has_preedit)`.
#[allow(clippy::too_many_arguments)]
pub fn compute_caret_raw_rect(
    measurer: &dyn TextMeasurer,
    committed: &str,
    caret_byte: usize,
    preedit: Option<&str>,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    text_rect: LayoutRect,
    scroll_x: f32,
) -> (LayoutRect, bool) {
    let preedit = preedit.filter(|p| !p.is_empty());
    let has_preedit = preedit.is_some();
    let (caret_x, width) = if is_secure {
        let bullets = "•".repeat(grapheme_count(committed));
        let before = "•".repeat(grapheme_count(&committed[..caret_byte]));
        (
            measure_caret_advance(measurer, &bullets, before.len(), font_size, font_weight),
            CARET_WIDTH,
        )
    } else if let Some(pre) = preedit {
        let mut combined = String::with_capacity(committed.len() + pre.len());
        combined.push_str(&committed[..caret_byte]);
        combined.push_str(pre);
        combined.push_str(&committed[caret_byte..]);
        let start_x =
            measure_caret_advance(measurer, &combined, caret_byte, font_size, font_weight);
        let end_x = measure_caret_advance(
            measurer,
            &combined,
            caret_byte + pre.len(),
            font_size,
            font_weight,
        );
        (start_x.min(end_x), (end_x - start_x).abs().max(CARET_WIDTH))
    } else {
        (
            measure_caret_advance(measurer, committed, caret_byte, font_size, font_weight),
            CARET_WIDTH,
        )
    };
    if !text_rect.x.is_finite()
        || !text_rect.y.is_finite()
        || !text_rect.width.is_finite()
        || !text_rect.height.is_finite()
        || !caret_x.is_finite()
        || !scroll_x.is_finite()
        || !font_size.is_finite()
    {
        return (LayoutRect::default(), has_preedit);
    }
    let min_x = text_rect.x;
    let max_x = text_rect.x + text_rect.width.max(0.0);
    let raw_x = (text_rect.x + caret_x - scroll_x).max(min_x).min(max_x);
    let raw_h = (font_size.max(0.0) * 1.35).min(text_rect.height.max(0.0));
    (
        LayoutRect {
            x: raw_x,
            y: text_rect.y,
            width,
            height: raw_h,
        },
        has_preedit,
    )
}

/// Computes the device-pixel-snapped caret (or unsnapped IME preedit) rectangle in viewport coordinates.
#[allow(clippy::too_many_arguments)]
pub fn compute_ime_cursor_rect(
    measurer: &dyn TextMeasurer,
    committed: &str,
    caret_byte: usize,
    preedit: Option<&str>,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    text_rect: LayoutRect,
    scale_factor: f32,
) -> LayoutRect {
    if !text_rect.x.is_finite()
        || !text_rect.y.is_finite()
        || !text_rect.width.is_finite()
        || !text_rect.height.is_finite()
        || !font_size.is_finite()
    {
        return LayoutRect::default();
    }
    let scale = sanitize_scale(scale_factor);
    let caret_byte = clamp_grapheme_boundary(committed, caret_byte);
    let scroll_x = compute_text_input_scroll_x(
        measurer,
        committed,
        caret_byte,
        font_size,
        font_weight,
        is_secure,
        text_rect.width,
    );
    let (raw, has_preedit) = compute_caret_raw_rect(
        measurer,
        committed,
        caret_byte,
        preedit,
        font_size,
        font_weight,
        is_secure,
        text_rect,
        scroll_x,
    );
    if has_preedit {
        raw
    } else {
        snap_caret_rect(raw, text_rect, scale)
    }
}

/// Snaps a raw caret rectangle to device-pixel boundaries inside `text_rect`.
#[inline]
pub fn snap_caret_rect(raw: LayoutRect, text_rect: LayoutRect, scale: f32) -> LayoutRect {
    let snapped_w = (raw.width.max(0.0) * scale).round().max(1.0) / scale;
    let max_x = (text_rect.x + text_rect.width.max(0.0) - snapped_w).max(text_rect.x);
    let snapped_x = ((raw.x * scale).round() / scale)
        .max(text_rect.x)
        .min(max_x);
    let snapped_y = (raw.y * scale).round() / scale;
    let snapped_h = (raw.height.max(0.0) * scale).round().max(1.0) / scale;
    LayoutRect {
        x: snapped_x,
        y: snapped_y,
        width: snapped_w,
        height: snapped_h,
    }
}
