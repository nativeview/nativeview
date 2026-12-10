//! Pure geometry, BiDi hit-testing, horizontal scrolling, selection rects, and device-pixel-snapped
//! caret/IME rect calculations for `nv.text_input` on Skia.

use nativeview_engine::editing::{clamp_grapheme_boundary, grapheme_boundaries, grapheme_count};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{resolve_inherited_font, Layout, TextContent, Typography, Visual};
use nativeview_text_input::{effective_multiline, is_password_input, InputKind, TextInput};

use nativeview_backend_skia::{CosmicTextEngine, DEFAULT_FONT_WEIGHT};

pub(crate) const CARET_WIDTH: f32 = 2.0;
/// Default font size (in logical pixels) used when no inherited typography size is set.
pub const DEFAULT_TEXT_INPUT_FONT_SIZE: f32 = 14.0;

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
    store.try_row::<TextInput>(id).and_then(|t| t.max_length()).map(usize::from)
}

/// Returns `true` if `id`'s [`TextInput`] row is marked read-only.
#[inline]
pub fn is_read_only_node(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<TextInput>(id)
        .is_some_and(|t| t.read_only())
}

/// Resolves the inherited `(font_size, font_weight)` for `id`, defaulting to
/// [`DEFAULT_TEXT_INPUT_FONT_SIZE`] and [`DEFAULT_FONT_WEIGHT`].
#[inline]
pub fn resolved_typography(store: &NodeStore, id: NodeId) -> (f32, u16) {
    resolve_inherited_font(store, id, DEFAULT_TEXT_INPUT_FONT_SIZE, DEFAULT_FONT_WEIGHT)
}

/// Resolves the inherited font size for `id`, using `fallback` if unset.
#[inline]
pub fn resolved_font_size(store: &NodeStore, id: NodeId, fallback: f32) -> f32 {
    resolve_inherited_font(store, id, fallback, DEFAULT_FONT_WEIGHT).0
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
            let fam = typo.font_family().trim();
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
    text_engine: &CosmicTextEngine,
    text: &str,
    byte_index: usize,
    font_size: f32,
    font_weight: u16,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let idx = clamp_grapheme_boundary(text, byte_index);
    let shaped = text_engine.shape_single_line(text, font_size, font_weight);
    shaped.caret_x_at(text, idx)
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

/// Hit-tests `local_x` (in scrolled text coordinates) to the nearest UAX #29 UTF-8 byte boundary.
pub fn cursor_byte_index_at_local_x(
    text_engine: &CosmicTextEngine,
    committed: &str,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    local_x: f32,
) -> usize {
    if committed.is_empty() || !local_x.is_finite() {
        return 0;
    }
    if is_secure {
        let boundaries = grapheme_boundaries(committed);
        let bullet_count = boundaries.len().saturating_sub(1);
        if bullet_count == 0 {
            return 0;
        }
        let bullets = "•".repeat(bullet_count);
        let shaped = text_engine.shape_single_line(&bullets, font_size, font_weight);
        let bullet_byte = shaped.hit_test_x(&bullets, local_x);
        let slot = bullets[..bullet_byte].chars().count().min(bullet_count);
        return boundaries[slot];
    }
    let shaped = text_engine.shape_single_line(committed, font_size, font_weight);
    shaped.hit_test_x(committed, local_x)
}

/// Computes the horizontal scroll offset required to keep the caret visible inside `inner_width`.
pub fn compute_text_input_scroll_x(
    text_engine: &CosmicTextEngine,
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
            text_engine,
            &bullets,
            before_bullets.len(),
            font_size,
            font_weight,
        )
    } else {
        measure_caret_advance(text_engine, committed, caret_byte, font_size, font_weight)
    };
    let usable = (inner_width - CARET_WIDTH - 2.0).max(1.0);
    if caret_advance > usable {
        caret_advance - usable
    } else {
        0.0
    }
}

/// Computes BiDi-aware selection highlight rectangles for UTF-8 range `start..end`, clipped to `text_rect`.
#[allow(clippy::too_many_arguments)]
pub fn selection_rects_for_range(
    text_engine: &CosmicTextEngine,
    committed: &str,
    start: usize,
    end: usize,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    text_rect: LayoutRect,
    scroll_x: f32,
) -> Vec<LayoutRect> {
    if committed.is_empty() || start >= end {
        return Vec::new();
    }
    let s = clamp_grapheme_boundary(committed, start);
    let e = clamp_grapheme_boundary(committed, end);
    if s >= e {
        return Vec::new();
    }
    let spans: Vec<(f32, f32)> = if is_secure {
        let bullets = "•".repeat(grapheme_count(committed));
        let bs = "•".repeat(grapheme_count(&committed[..s])).len();
        let be = "•".repeat(grapheme_count(&committed[..e])).len();
        let shaped = text_engine.shape_single_line(&bullets, font_size, font_weight);
        shaped.selection_spans_for_range(&bullets, bs, be)
    } else {
        let shaped = text_engine.shape_single_line(committed, font_size, font_weight);
        shaped.selection_spans_for_range(committed, s, e)
    };
    let line_h = (font_size * 1.35).min(text_rect.height);
    spans
        .into_iter()
        .filter_map(|(x_left, width)| {
            let sx0 = (text_rect.x + x_left - scroll_x).max(text_rect.x);
            let sx1 =
                (text_rect.x + x_left + width - scroll_x).min(text_rect.x + text_rect.width);
            (sx1 > sx0).then_some(LayoutRect {
                x: sx0,
                y: text_rect.y,
                width: sx1 - sx0,
                height: line_h,
            })
        })
        .collect()
}

/// Computes the unsnapped logical caret or IME preedit rectangle and returns `(rect, has_preedit)`.
#[allow(clippy::too_many_arguments)]
pub fn compute_caret_raw_rect(
    text_engine: &CosmicTextEngine,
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
            measure_caret_advance(text_engine, &bullets, before.len(), font_size, font_weight),
            CARET_WIDTH,
        )
    } else if let Some(pre) = preedit {
        let mut combined = String::with_capacity(committed.len() + pre.len());
        combined.push_str(&committed[..caret_byte]);
        combined.push_str(pre);
        combined.push_str(&committed[caret_byte..]);
        let start_x =
            measure_caret_advance(text_engine, &combined, caret_byte, font_size, font_weight);
        let end_x = measure_caret_advance(
            text_engine,
            &combined,
            caret_byte + pre.len(),
            font_size,
            font_weight,
        );
        (start_x.min(end_x), (end_x - start_x).abs().max(CARET_WIDTH))
    } else {
        (
            measure_caret_advance(text_engine, committed, caret_byte, font_size, font_weight),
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
    text_engine: &CosmicTextEngine,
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
        text_engine,
        committed,
        caret_byte,
        font_size,
        font_weight,
        is_secure,
        text_rect.width,
    );
    let (raw, has_preedit) = compute_caret_raw_rect(
        text_engine,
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

#[inline]
pub(crate) fn snap_caret_rect(raw: LayoutRect, text_rect: LayoutRect, scale: f32) -> LayoutRect {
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
