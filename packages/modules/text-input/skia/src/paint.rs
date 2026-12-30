//! Direct-paint Skia rendering for `nv.text_input` (focus ring, selection highlights,
//! placeholder, password bullet masking, multiline text, IME preedit underline, and
//! device-pixel-snapped vertical caret).

use nativeview_abi::hash::HashMap;
use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    to_skia_color, DirectPaintCtx, DirectPluginCache, MemoryPressureLevel,
    RemovedNodeCursor, RemovedNodeLog, FOCUS_RING_COLOR, FOCUS_SELECTION_COLOR,
    IME_PREEDIT_UNDERLINE_COLOR,
};
use nativeview_text_input::editing::{FieldFocus, field_style_hash};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_text_input::{InputKind, TextInput, TextInputSpansView, painted_spans};
use skia_safe::{ClipOp, Paint, PaintStyle, Picture, RRect, Rect};

use crate::geometry::{
    is_secure_node, raw_text_input_value, sanitize_scale, snap_caret_rect,
    FieldText,
};
use crate::spans_paint::draw_field_text;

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
pub(crate) fn fill_rrect(canvas: &skia_safe::Canvas, rect: LayoutRect, radius: f32, color: ColorRgba) {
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
    style_hash: u64,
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
    read_focus: impl FnOnce() -> FieldFocus,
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
    let spans_hash = painted_spans(store, ti, false).map_or(0, TextInputSpansView::content_hash);
    let key = InputPicKey {
        x_bits: rect.x.to_bits(),
        y_bits: rect.y.to_bits(),
        w_bits: rect.width.to_bits(),
        h_bits: rect.height.to_bits(),
        radius_bits: ctx.radius().to_bits(),
        scale_bits: sanitize_scale(ctx.scale_factor()).to_bits(),
        text_color: ctx.inherited_text_color().0,
        style_hash: field_style_hash(store, id),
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
    focus: &FieldFocus,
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

    let FieldFocus { state: focus, caret, ring, scroll_x } = focus;
    let is_focused = focus.focused_node == Some(id);
    let value = focus
        .uncontrolled_value
        .as_deref()
        .filter(|_| is_focused)
        .unwrap_or_else(|| raw_text_input_value(store, id));
    let field = FieldText::new(
        store,
        ctx.text_engine(),
        id,
        rect,
        value,
        is_focused.then_some((focus, *scroll_x)),
    );
    let text_rect = field.rect();
    let preedit = field.preedit();

    if *ring {
        stroke_rrect(ctx.target(), rect, radius, 2.0, FOCUS_RING_COLOR);
    }

    let saved = ctx.target().save();
    let clip_sk = Rect::from_xywh(text_rect.x, text_rect.y, text_rect.width, text_rect.height);
    ctx.target().clip_rect(clip_sk, ClipOp::Intersect, true);

    if is_focused
        && preedit.is_none()
        && let Some((start, end)) = focus.selection_range()
    {
        for selected in field.boxes(start..end) {
            fill_rrect(ctx.target(), selected, 2.0, FOCUS_SELECTION_COLOR);
        }
    }

    if field.shown().is_empty() {
        let placeholder = ti.placeholder();
        if !placeholder.is_empty() {
            let color = ti
                .placeholder_color()
                .unwrap_or_else(|| placeholder_color_for(text_color));
            let hint = field.placeholder(ctx.text_engine(), placeholder);
            draw_field_text(ctx, &hint, None, color);
        }
    } else {
        let spans = painted_spans(store, ti, is_secure_node(store, id));
        draw_field_text(ctx, &field, spans, text_color);
        for composed in field.preedit_boxes() {
            let underline = LayoutRect {
                y: composed.y + composed.height - 2.0,
                height: 2.0,
                ..composed
            };
            fill_rrect(ctx.target(), underline, 0.0, IME_PREEDIT_UNDERLINE_COLOR);
        }
    }

    if *caret {
        let caret = snap_caret_rect(field.caret(focus.caret_byte_index.raw()), text_rect, scale);
        fill_rrect(ctx.target(), caret, 0.0, FOCUS_RING_COLOR);
    }

    ctx.target().restore_to_count(saved);
}
