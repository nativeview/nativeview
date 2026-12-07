//! Direct-paint Skia rendering for `nv.text_input` (focus ring, selection highlights,
//! placeholder, password bullet masking, multiline text, IME preedit underline, and
//! device-pixel-snapped vertical caret).

use nativeview_abi::hash::HashMap;
use nativeview_abi::{ColorRgba, Xxh64Hasher};
use nativeview_backend_skia::{
    to_skia_color, DirectPaintCtx, DirectPluginCache, MemoryPressureLevel, PluginTextStyle,
    RemovedNodeCursor, RemovedNodeLog, FOCUS_RING_COLOR, FOCUS_SELECTION_COLOR,
    IME_PREEDIT_UNDERLINE_COLOR,
};
use nativeview_engine::editing::{clamp_grapheme_boundary, grapheme_count, TextFocusState};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, ResourceId, Rgba};
use nativeview_text_input::{InputKind, TextInput, TextInputSpans, TextInputSpansView};
use skia_safe::{ClipOp, Paint, PaintStyle, Picture, RRect, Rect};

use crate::geometry::{
    compute_caret_raw_rect, compute_text_input_inner_rect, compute_text_input_scroll_x,
    is_multiline_node, is_secure_node, measure_caret_advance, raw_text_input_value,
    resolved_font_family, sanitize_scale, selection_rects_for_range, snap_caret_rect,
};
use crate::spans_paint::draw_spanned_text;

#[inline]
fn resolve_active_spans<'a>(
    store: &'a NodeStore,
    ti: nativeview_text_input::TextInputRef<'a>,
    is_secure: bool,
) -> Option<TextInputSpansView<'a>> {
    if is_secure {
        return None;
    }
    let handle = ti.spans();
    if handle == ResourceId::NONE {
        return None;
    }
    store.resource::<TextInputSpans>(handle).filter(|v| !v.is_empty())
}

const PLACEHOLDER_FALLBACK_COLOR: Rgba = Rgba::new(148, 163, 184, 180);

/// Derives a harmonious muted placeholder ink from the input's resolved text color so placeholders
/// stay legible and restrained on both light paper and dark surfaces.
#[inline]
fn placeholder_color_for(text_color: Rgba) -> Rgba {
    if text_color.a() == 0 {
        return PLACEHOLDER_FALLBACK_COLOR;
    }
    let alpha = ((u32::from(text_color.a()) * 138 + 127) / 255).clamp(96, 175) as u8;
    Rgba::new(text_color.r(), text_color.g(), text_color.b(), alpha)
}

#[inline]
fn hash_font_family(family: &str) -> u64 {
    if family.is_empty() {
        return 0;
    }
    let mut h = Xxh64Hasher::new(0x5449_4646);
    h.update(family.as_bytes());
    h.digest()
}


#[inline]
fn fill_rrect(canvas: &skia_safe::Canvas, rect: LayoutRect, radius: f32, color: ColorRgba) {
    if rect.width <= 0.0 || rect.height <= 0.0 || color.a == 0 {
        return;
    }
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_style(PaintStyle::Fill)
        .set_color(to_skia_color(color));
    let sk = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    if radius > 0.0 {
        canvas.draw_rrect(RRect::new_rect_xy(sk, radius, radius), &paint);
    } else {
        canvas.draw_rect(sk, &paint);
    }
}

#[inline]
fn stroke_rrect(
    canvas: &skia_safe::Canvas,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
) {
    if rect.width <= 0.0 || rect.height <= 0.0 || width <= 0.0 || color.a == 0 {
        return;
    }
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(width)
        .set_color(to_skia_color(color));
    let half = width * 0.5;
    let sk = Rect::from_xywh(
        rect.x + half,
        rect.y + half,
        (rect.width - width).max(0.0),
        (rect.height - width).max(0.0),
    );
    if radius > 0.0 {
        let r = (radius - half).max(0.0);
        canvas.draw_rrect(RRect::new_rect_xy(sk, r, r), &paint);
    } else {
        canvas.draw_rect(sk, &paint);
    }
}

const MAX_CACHED_INPUT_PICTURES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InputPicKey {
    x_bits: u32,
    y_bits: u32,
    w_bits: u32,
    h_bits: u32,
    radius_bits: u32,
    scale_bits: u32,
    text_color: u32,
    font_size_bits: u32,
    font_weight: u16,
    font_family_hash: u64,
    spans_hash: u64,
    plugin_epoch: u64,
    focus_key: u64,
}

#[derive(Default)]
struct TextInputPictureCache {
    entries: HashMap<NodeId, (InputPicKey, Picture)>,
    removed_cursor: RemovedNodeCursor,
}

impl DirectPluginCache for TextInputPictureCache {
    fn evict_gpu(&mut self) {}
    fn trim_memory(&mut self, _level: MemoryPressureLevel) {
        self.entries.clear();
    }
    fn clear(&mut self) {
        self.entries.clear();
    }
    fn forget_removed_nodes(&mut self, log: &RemovedNodeLog) {
        let end = log.end();
        if end == self.removed_cursor {
            return;
        }
        match log.since(self.removed_cursor) {
            Some(removed) => {
                for &node in removed {
                    self.entries.remove(&node);
                }
            }
            None => self.entries.clear(),
        }
        self.removed_cursor = end;
    }
}

pub(crate) fn draw_text_input_cached(
    store: &NodeStore,
    id: NodeId,
    focus_key: u64,
    read_focus: impl FnOnce() -> TextFocusState,
    ctx: &mut DirectPaintCtx<'_>,
) {
    let Some(ti) = store.try_row::<TextInput>(id) else {
        return;
    };
    if ti.input_kind() == InputKind::Hidden {
        return;
    }
    // Sensitive / password inputs (`secure` or `InputKind::Password`) must NEVER be recorded into
    // `TextInputPictureCache` (evict any stale picture if a field toggled from plain to password).
    if is_secure_node(store, id) {
        ctx.with_cache::<TextInputPictureCache, _>(|cache, _| {
            cache.entries.remove(&id);
        });
        let focus = read_focus();
        draw_text_input_direct(store, id, &focus, ctx);
        return;
    }
    let rect = ctx.rect();
    let font_family = resolved_font_family(store, id);
    let spans_hash = resolve_active_spans(store, ti, false).map_or(0, TextInputSpansView::content_hash);
    let key = InputPicKey {
        x_bits: rect.x.to_bits(),
        y_bits: rect.y.to_bits(),
        w_bits: rect.width.to_bits(),
        h_bits: rect.height.to_bits(),
        radius_bits: ctx.radius().to_bits(),
        scale_bits: sanitize_scale(ctx.scale_factor()).to_bits(),
        text_color: ctx.inherited_text_color().0,
        font_size_bits: ctx.font_size().to_bits(),
        font_weight: ctx.font_weight(),
        font_family_hash: hash_font_family(font_family),
        spans_hash,
        plugin_epoch: ctx.plugin_epoch(),
        focus_key,
    };
    let canvas = ctx.target();
    let hit = ctx.with_cache::<TextInputPictureCache, _>(|cache, _| {
        if let Some((cached_key, pic)) = cache.entries.get(&id)
            && *cached_key == key
        {
            canvas.draw_picture(pic, None, None);
            true
        } else {
            false
        }
    });
    if hit {
        return;
    }
    let focus = read_focus();
    let bounds = LayoutRect {
        x: rect.x - 1.0,
        y: rect.y - 1.0,
        width: rect.width + 2.0,
        height: rect.height + 2.0,
    };
    if let Some(pic) = ctx.record_picture(bounds, |child| {
        draw_text_input_direct(store, id, &focus, child);
    }) {
        canvas.draw_picture(&pic, None, None);
        ctx.with_cache::<TextInputPictureCache, _>(|cache, _| {
            if cache.entries.len() >= MAX_CACHED_INPUT_PICTURES && !cache.entries.contains_key(&id)
            {
                cache.entries.clear();
            }
            cache.entries.insert(id, (key, pic));
        });
    }
}

fn draw_text_input_direct(
    store: &NodeStore,
    id: NodeId,
    focus: &TextFocusState,
    ctx: &mut DirectPaintCtx<'_>,
) {
    let Some(ti) = store.try_row::<TextInput>(id) else {
        return;
    };
    if ti.input_kind() == InputKind::Hidden {
        return;
    }
    let rect = ctx.rect();
    let radius = ctx.radius();
    let scale = sanitize_scale(ctx.scale_factor());
    let text_color = ctx.inherited_text_color();
    let font_size = if ctx.font_size() > 0.0 {
        ctx.font_size()
    } else {
        14.0
    };
    let font_weight = ctx.font_weight();
    let font_family = resolved_font_family(store, id);

    let is_focused = focus.focused_node == Some(id);
    let text_rect = compute_text_input_inner_rect(store, id, rect, font_size);
    let is_secure = is_secure_node(store, id);
    let is_multiline = is_multiline_node(store, id);

    let committed = if is_focused {
        focus
            .uncontrolled_value
            .as_deref()
            .unwrap_or_else(|| raw_text_input_value(store, id))
    } else {
        raw_text_input_value(store, id)
    };
    let preedit = if is_focused {
        focus.ime_preedit.as_deref().filter(|p| !p.is_empty())
    } else {
        None
    };

    if is_focused {
        stroke_rrect(ctx.target(), rect, radius, 2.0, FOCUS_RING_COLOR);
    }

    let placeholder = ti.placeholder();
    let caret_byte = clamp_grapheme_boundary(committed, focus.caret_byte_index);
    let scroll_x = if is_focused {
        compute_text_input_scroll_x(
            ctx.text_engine(),
            committed,
            caret_byte,
            font_size,
            font_weight,
            is_secure,
            text_rect.width,
        )
    } else {
        0.0
    };

    let saved = ctx.target().save();
    let clip_sk = Rect::from_xywh(text_rect.x, text_rect.y, text_rect.width, text_rect.height);
    ctx.target().clip_rect(clip_sk, ClipOp::Intersect, true);

    if is_focused
        && preedit.is_none()
        && let Some((sel_start, sel_end)) = focus.selection_range()
    {
        for sel_rect in selection_rects_for_range(
            ctx.text_engine(),
            committed,
            sel_start,
            sel_end,
            font_size,
            font_weight,
            is_secure,
            text_rect,
            scroll_x,
        ) {
            fill_rrect(ctx.target(), sel_rect, 2.0, FOCUS_SELECTION_COLOR);
        }
    }

    let wrap_width = is_multiline.then_some(text_rect.width);
    if committed.is_empty() && preedit.is_none() {
        if !placeholder.is_empty() {
            ctx.draw_text_styled(
                placeholder,
                text_rect.x,
                text_rect.y,
                PluginTextStyle {
                    font_size,
                    font_weight,
                    color: placeholder_color_for(text_color),
                    monospace: false,
                },
                font_family,
                wrap_width,
            );
        }
    } else {
        let style = PluginTextStyle {
            font_size,
            font_weight,
            color: text_color,
            monospace: false,
        };
        let active_spans = resolve_active_spans(store, ti, is_secure);
        if is_secure {
            let mut s = "•".repeat(grapheme_count(committed));
            if let Some(p) = preedit {
                s.push_str(p);
            }
            ctx.draw_text_styled(&s, text_rect.x - scroll_x, text_rect.y, style, font_family, None);
        } else if let Some(p) = preedit {
            let mut s = String::with_capacity(committed.len() + p.len());
            s.push_str(&committed[..caret_byte]);
            s.push_str(p);
            s.push_str(&committed[caret_byte..]);
            let preedit_origin_x = if is_multiline { text_rect.x } else { text_rect.x - scroll_x };
            let painted_spans = active_spans.is_some_and(|sv| {
                draw_spanned_text(
                    ctx,
                    &s,
                    Some((caret_byte, caret_byte + p.len())),
                    sv,
                    preedit_origin_x,
                    text_rect.y,
                    wrap_width,
                    font_size,
                    font_weight,
                    font_family,
                    text_color,
                )
            });
            if !painted_spans {
                ctx.draw_text_styled(&s, preedit_origin_x, text_rect.y, style, font_family, wrap_width);
            }

            let x0 =
                measure_caret_advance(ctx.text_engine(), committed, caret_byte, font_size, font_weight);
            let mut combined = String::with_capacity(committed.len() + p.len());
            combined.push_str(&committed[..caret_byte]);
            combined.push_str(p);
            let x1 = measure_caret_advance(
                ctx.text_engine(),
                &combined,
                combined.len(),
                font_size,
                font_weight,
            );
            let underline_w = (x1 - x0).max(4.0);
            fill_rrect(
                ctx.target(),
                LayoutRect {
                    x: text_rect.x + x0 - scroll_x,
                    y: text_rect.y + (font_size * 1.25).min(text_rect.height - 2.0),
                    width: underline_w,
                    height: 2.0,
                },
                0.0,
                IME_PREEDIT_UNDERLINE_COLOR,
            );
        } else if let Some(sv) = active_spans
            && draw_spanned_text(
                ctx,
                committed,
                None,
                sv,
                if is_multiline { text_rect.x } else { text_rect.x - scroll_x },
                text_rect.y,
                wrap_width,
                font_size,
                font_weight,
                font_family,
                text_color,
            )
        {
            // Styled spans painted directly into the clipped text rect.
        } else if is_multiline {
            // Multiline (`TextArea`): wrap cleanly within `text_rect.width` and preserve explicit `\n`.
            ctx.draw_text_styled(
                committed,
                text_rect.x,
                text_rect.y,
                style,
                font_family,
                Some(text_rect.width),
            );
        } else {
            // Zero-allocation warm path: borrow `committed` straight from `NodeStore`.
            ctx.draw_text_styled(
                committed,
                text_rect.x - scroll_x,
                text_rect.y,
                style,
                font_family,
                None,
            );
        }
    }

    if is_focused {
        let (caret_raw, has_preedit) = compute_caret_raw_rect(
            ctx.text_engine(),
            committed,
            caret_byte,
            preedit,
            font_size,
            font_weight,
            is_secure,
            text_rect,
            scroll_x,
        );
        let caret = if has_preedit {
            caret_raw
        } else {
            snap_caret_rect(caret_raw, text_rect, scale)
        };
        fill_rrect(ctx.target(), caret, 0.0, FOCUS_RING_COLOR);
    }

    ctx.target().restore_to_count(saved);
}
