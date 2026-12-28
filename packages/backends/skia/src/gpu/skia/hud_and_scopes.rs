//! Developer HUD status banner and display-list scope op dispatch extracted from
//! [`super::renderer`] to keep renderer modules lean and under the file-size ceiling.

use std::cell::RefCell;

use skia_safe::{Canvas, Color, FontMgr, Paint, PaintStyle, RRect, Rect};

use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::sanitize_scale_factor;
use crate::retained::replay::scope_stack::{DeferredScope, ScopeStack};
use crate::text::CosmicTextEngine;
use crate::PaintOp;

/// Paints a compact translucent developer HUD status banner directly on a Skia [`Canvas`].
pub(crate) fn paint_hud_banner_inner(
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &RefCell<SkiaRendererCaches>,
    scale_factor: f32,
    banner: &str,
) {
    if banner.is_empty() {
        return;
    }
    let scale = sanitize_scale_factor(scale_factor);
    let saved = canvas.save();
    if (scale - 1.0).abs() > f32::EPSILON {
        canvas.scale((scale, scale));
    }

    let font_size = 12.0;
    let (text_w, text_h) = text_engine.measure_text(banner, font_size, None);
    let pad_x = 10.0;
    let box_w = (text_w + pad_x * 2.0).max(96.0);
    let box_h = (text_h + 8.0).max(24.0);
    let rect = Rect::from_xywh(10.0, 10.0, box_w, box_h);

    let mut bg = Paint::default();
    bg.set_anti_alias(true);
    bg.set_color(Color::from_argb(218, 15, 23, 42));
    canvas.draw_rrect(RRect::new_rect_xy(rect, 6.0, 6.0), &bg);

    let mut border = Paint::default();
    border.set_anti_alias(true);
    border.set_style(PaintStyle::Stroke);
    border.set_stroke_width(1.0);
    border.set_color(Color::from_argb(180, 56, 189, 248));
    canvas.draw_rrect(RRect::new_rect_xy(rect, 6.0, 6.0), &border);

    let text_y = 10.0 + ((box_h - text_h) * 0.5).max(2.0);
    let style = crate::PluginTextStyle {
        font_size,
        font_weight: 400,
        color: nativeview_store::Rgba::rgb(226, 232, 240),
        monospace: false,
    };
    let mut caches = caches.borrow_mut();
    caches.sync_font_epoch(text_engine.font_epoch());
    let c = &mut *caches;
    let mut ctx = crate::gpu::text_blob::TypefaceResolveCtx {
        font_mgr,
        text_engine,
        base_typefaces: &mut c.base_typefaces,
        hits: &mut c.stats.typeface_hits,
        misses: &mut c.stats.typeface_misses,
    };
    crate::table_system::draw_shaped_or_bitmap(
        canvas,
        &mut ctx,
        &mut c.shaped_scratch,
        &crate::table_system::StyledTextDraw::plain(banner, 10.0 + pad_x, text_y, style),
    );

    canvas.restore_to_count(saved);
}

/// Handles scope push/pop [`PaintOp`]s on `scopes`; returns `Some(true)` if `op` was a scope op.
pub(crate) fn try_handle_scope_op(
    op: &PaintOp,
    canvas: &Canvas,
    scopes: &mut ScopeStack,
    mask_paint: &mut Paint,
    caches: &mut SkiaRendererCaches,
) -> Option<bool> {
    use nativeview_tables::tables::CornerCurve;
    match op {
        PaintOp::SaveOpacity(alpha) => {
            scopes.push(DeferredScope::Opacity(if alpha.is_finite() {
                alpha.clamp(0.0, 1.0)
            } else {
                1.0
            }));
        }
        PaintOp::PushClip { rect, radius } => {
            scopes.push(DeferredScope::Clip(*rect, *radius, CornerCurve::Circular));
        }
        PaintOp::PushContinuousClip { rect, radius } => {
            scopes.push(DeferredScope::Clip(*rect, *radius, CornerCurve::Continuous));
        }
        PaintOp::PushClipPath { rect, shape } => scopes.push_shape_clip(*rect, shape, 0.0),
        PaintOp::PushBorderShapeClip { rect, shape, border_width } => {
            scopes.push_shape_clip(*rect, shape, *border_width);
        }
        PaintOp::PushFadingEdge { rect, edges } => {
            scopes.push(DeferredScope::FadingEdge(*rect, *edges));
        }
        PaintOp::PushBlendMode(mode) => scopes.push(DeferredScope::BlendMode(*mode)),
        PaintOp::PushMaskImage { rect, mask } => {
            scopes.push_mask_layer(*rect, mask, &mut caches.mask_scratch);
        }
        PaintOp::PushFilter(stages) => {
            let paint = super::filters::filter_layer_paint_cached(caches, stages);
            scopes.push_filter(paint, &mut caches.filter_scratch);
        }
        PaintOp::PushTransform { matrix } => scopes.push(DeferredScope::Transform(*matrix)),
        PaintOp::PushTransform3D { matrix } => scopes.push(DeferredScope::Transform3D(*matrix)),
        PaintOp::Restore
        | PaintOp::PopClip
        | PaintOp::PopClipPath
        | PaintOp::PopBorderShapeClip
        | PaintOp::PopFadingEdge
        | PaintOp::PopBlendMode
        | PaintOp::PopMaskImage
        | PaintOp::PopFilter
        | PaintOp::PopTransform => {
            scopes.pop(
                canvas,
                mask_paint,
                &mut caches.grad_scratch,
                &mut caches.mask_scratch,
                &mut caches.filter_scratch,
            );
        }
        _ => return None,
    }
    Some(true)
}
