//! Shared geometry, clipping, scrollbar thumb, typography inheritance, and `display: none`
//! helpers for [`crate::CompositorScene`] (plus the `#[cfg(test)]` ground-truth [`emit_node_into`]
//! reference oracle).

use std::collections::HashMap;

use nve_abi::{ColorRgba, NodeId};
use nve_backend_headless::HeadlessBackend;
use nve_components::style_patch::{Display, VisualSnapshot};
#[cfg(test)]
use nve_components::tables::{BackgroundFillRes, BoxShadows, Image, ImageSrc, TextContent, TextInput};
use nve_components::tables::{
    is_hidden_text_input, Display as NveDisplay, Layout, Overflow, Scroll,
    TextAlign as NveTextAlign, Typography, Visual,
};
use nve_engine::{LayoutRect, StoreLayoutEngine};
use nve_store::{NodeId as StoreNodeId, NodeStore, Rgba};

#[cfg(test)]
use crate::image_cache::ImageCache;
use crate::motion::MotionDriver;
use crate::retained::ResolvedChunkText;
#[cfg(test)]
use crate::scroll::compute_scroll_content_size;
#[cfg(test)]
use crate::table_system::SkiaTableRegistry;
#[cfg(test)]
use crate::text::CosmicTextEngine;
use crate::text::TextAlign;
#[cfg(test)]
use crate::text_input::emit_text_input_ops;
#[cfg(test)]
use crate::{PaintOp, TextFocusState};
use crate::{MAX_HIT_TEST_DEPTH, SCROLLBAR_THUMB_COLOR};

const SCROLLBAR_THICKNESS: f32 = 6.0;
const SCROLLBAR_MARGIN: f32 = 3.0;
const SCROLLBAR_MIN_THUMB: f32 = 20.0;

#[inline]
pub(crate) fn offset_rect(rect: LayoutRect, offset: (f32, f32)) -> LayoutRect {
    LayoutRect {
        x: rect.x + offset.0,
        y: rect.y + offset.1,
        width: rect.width,
        height: rect.height,
    }
}

#[inline]
pub(crate) fn point_in_rect(x: f32, y: f32, r: LayoutRect) -> bool {
    r.width > 0.0
        && r.height > 0.0
        && x >= r.x
        && x <= r.x + r.width
        && y >= r.y
        && y <= r.y + r.height
}

#[inline]
pub(crate) fn intersect_rects(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    if x1 > x0 && y1 > y0 {
        Some(LayoutRect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    } else {
        None
    }
}

#[inline]
pub(crate) fn intersects_clip(clip: LayoutRect, r: LayoutRect, pad: f32) -> bool {
    let x0 = r.x - pad;
    let y0 = r.y - pad;
    let x1 = r.x + r.width + pad;
    let y1 = r.y + r.height + pad;
    x1 > clip.x && x0 < clip.x + clip.width && y1 > clip.y && y0 < clip.y + clip.height
}

#[inline]
pub(crate) fn should_clip_children(store: &NodeStore, id: StoreNodeId) -> bool {
    if store.has::<Scroll>(id) {
        return true;
    }
    store.try_row::<Visual>(id).is_some_and(|v| {
        matches!(
            v.overflow_x(),
            Overflow::Hidden | Overflow::Scroll | Overflow::Auto
        ) || matches!(
            v.overflow_y(),
            Overflow::Hidden | Overflow::Scroll | Overflow::Auto
        )
    })
}

/// Computes overlay vertical & horizontal scrollbar thumb geometry for a `Scroll` container and
/// yields each visible `(thumb_rect, corner_radius, color)` to `emit`.
#[inline]
pub(crate) fn for_each_scrollbar_thumb(
    rect: LayoutRect,
    sx: f32,
    sy: f32,
    cw: f32,
    ch: f32,
    mut emit: impl FnMut(LayoutRect, f32, ColorRgba),
) {
    let has_v = ch > rect.height + 0.5;
    let has_h = cw > rect.width + 0.5;
    if !has_v && !has_h {
        return;
    }
    let corner_gap = if has_v && has_h {
        SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN
    } else {
        0.0
    };
    if has_v
        && rect.height > SCROLLBAR_MARGIN * 2.0 + corner_gap + 4.0
        && rect.width > SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN * 2.0
    {
        let track_h = (rect.height - SCROLLBAR_MARGIN * 2.0 - corner_gap).max(1.0);
        let thumb_h =
            ((rect.height / ch) * track_h).clamp(SCROLLBAR_MIN_THUMB.min(track_h), track_h);
        let max_sy = (ch - rect.height).max(1.0);
        let ratio_y = (sy / max_sy).clamp(0.0, 1.0);
        let thumb_y = rect.y + SCROLLBAR_MARGIN + ratio_y * (track_h - thumb_h);
        let thumb_x = rect.x + rect.width - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN;
        emit(
            LayoutRect {
                x: thumb_x,
                y: thumb_y,
                width: SCROLLBAR_THICKNESS,
                height: thumb_h,
            },
            SCROLLBAR_THICKNESS * 0.5,
            SCROLLBAR_THUMB_COLOR,
        );
    }
    if has_h
        && rect.width > SCROLLBAR_MARGIN * 2.0 + corner_gap + 4.0
        && rect.height > SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN * 2.0
    {
        let track_w = (rect.width - SCROLLBAR_MARGIN * 2.0 - corner_gap).max(1.0);
        let thumb_w =
            ((rect.width / cw) * track_w).clamp(SCROLLBAR_MIN_THUMB.min(track_w), track_w);
        let max_sx = (cw - rect.width).max(1.0);
        let ratio_x = (sx / max_sx).clamp(0.0, 1.0);
        let thumb_x = rect.x + SCROLLBAR_MARGIN + ratio_x * (track_w - thumb_w);
        let thumb_y = rect.y + rect.height - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN;
        emit(
            LayoutRect {
                x: thumb_x,
                y: thumb_y,
                width: thumb_w,
                height: SCROLLBAR_THICKNESS,
            },
            SCROLLBAR_THICKNESS * 0.5,
            SCROLLBAR_THUMB_COLOR,
        );
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct InheritedTextStyle {
    pub(crate) font_weight: Option<u16>,
    pub(crate) text_align: Option<TextAlign>,
    pub(crate) text_color: Option<ColorRgba>,
    pub(crate) font_size: Option<f32>,
}

#[inline]
pub(crate) fn map_text_align(align: NveTextAlign) -> TextAlign {
    match align {
        NveTextAlign::Start | NveTextAlign::Left | NveTextAlign::Justify => TextAlign::Left,
        NveTextAlign::Center => TextAlign::Center,
        NveTextAlign::End | NveTextAlign::Right => TextAlign::Right,
    }
}

/// Returns `true` if `id` itself is hidden via dead handle, `InputKind::Hidden`, `StateRules`
/// `display: none`, or `Layout::display == Display::None`.
#[inline]
pub(crate) fn is_node_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: StoreNodeId,
) -> bool {
    if !store.is_live(id) || is_hidden_text_input(store, id) {
        return true;
    }
    let patch = layout_tree.effective_patch(store, id);
    patch.display == Some(Display::None)
        || (patch.display.is_none()
            && store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == NveDisplay::None))
}

/// Returns `true` if `id` or any ancestor up to root is effectively `display: none` (including
/// `StateRules` pseudo-state overrides and `InputKind::Hidden`).
#[inline]
pub(crate) fn is_subtree_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: StoreNodeId,
) -> bool {
    let mut cur = Some(id);
    let mut depth = 0usize;
    while let Some(nid) = cur {
        if depth > MAX_HIT_TEST_DEPTH {
            return true;
        }
        depth += 1;
        if is_node_display_none_effective(store, layout_tree, nid) {
            return true;
        }
        cur = store.parent(nid);
    }
    false
}

/// Resolves effective typography for `id` given `style` (already motion-adjusted) and inherited
/// parent typography.
#[inline]
pub(crate) fn resolve_node_text_style<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    motion: &MotionDriver,
    id: StoreNodeId,
    style: &VisualSnapshot,
    inherited: InheritedTextStyle,
) -> ResolvedChunkText {
    let patch = layout_tree.effective_patch(store, id);
    let typo = store.try_row::<Typography>(id);
    let font_weight = typo
        .filter(|t| t.set() & Typography::SET_FONT_WEIGHT != 0 || t.font_weight() != 400)
        .map(|t| t.font_weight())
        .or(inherited.font_weight)
        .unwrap_or(400);
    let text_align = typo
        .filter(|t| t.text_align() != NveTextAlign::Start)
        .map(|t| map_text_align(t.text_align()))
        .or(inherited.text_align)
        .unwrap_or_default();
    let text_color = if patch.text_color.is_some() || motion.has_active_color(id.raw()) {
        style.text_color
    } else {
        typo.filter(|t| t.set() & Typography::SET_COLOR != 0 || t.color() != Rgba::BLACK)
            .map(|t| ColorRgba::from_u32(t.color().0))
            .or(inherited.text_color)
            .unwrap_or(style.text_color)
    };
    let font_size = if patch.font_size.is_some() {
        style.font_size
    } else {
        typo.filter(|t| {
            t.set() & Typography::SET_FONT_SIZE != 0 || (t.font_size() - 16.0).abs() > 1e-4
        })
        .map(|t| t.font_size())
        .or(inherited.font_size)
        .unwrap_or(style.font_size)
    };
    ResolvedChunkText {
        font_weight,
        text_align,
        text_color,
        font_size,
    }
}

#[inline]
pub(crate) fn inherited_from_resolved(r: ResolvedChunkText) -> InheritedTextStyle {
    InheritedTextStyle {
        font_weight: Some(r.font_weight),
        text_align: Some(r.text_align),
        text_color: Some(r.text_color),
        font_size: Some(r.font_size),
    }
}

#[inline]
pub(crate) fn scroll_shift_for(
    store: &NodeStore,
    scroll_offsets: &HashMap<NodeId, (f32, f32)>,
    id: StoreNodeId,
) -> (f32, f32) {
    let Some(scroll) = store.try_row::<Scroll>(id) else {
        return (0.0, 0.0);
    };
    let (sx, sy) = scroll_offsets.get(&id.raw()).copied().unwrap_or((0.0, 0.0));
    let top_spacer = scroll.virtual_top_spacer();
    if top_spacer.is_finite() && top_spacer > 0.0 {
        (sx, (sy - top_spacer).max(0.0))
    } else {
        (sx, sy)
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_node_into<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    scroll_offsets: &HashMap<NodeId, (f32, f32)>,
    focus: &TextFocusState,
    motion: &MotionDriver,
    table_registry: &SkiaTableRegistry,
    plugin_epochs: &[u64],
    base_plugin_epoch: u64,
    scale_factor: f32,
    text_engine: &CosmicTextEngine,
    clip_bounds: LayoutRect,
    offset: (f32, f32),
    in_transform: bool,
    inherited_hidden: bool,
    inherited_text: InheritedTextStyle,
    sort_scratch: &mut Vec<StoreNodeId>,
    ops: &mut Vec<PaintOp>,
    id: StoreNodeId,
) {
    if is_node_display_none_effective(store, layout_tree, id) {
        return;
    }
    let effective_hidden = store
        .try_row::<Visual>(id)
        .map_or(inherited_hidden, |v| v.visibility().resolve(inherited_hidden));

    let Some(base_rect) = layout_tree.layout_of(id.raw()) else {
        return;
    };
    let (stx, sty) = layout_tree.compute_sticky_delta(store, id);
    let node_offset = (offset.0 + stx, offset.1 + sty);
    let rect = offset_rect(base_rect, node_offset);

    let mut style = layout_tree.effective_visual(store, id);
    motion.apply_animated_style(id.raw(), &mut style);
    if style.opacity <= 0.001 {
        return;
    }

    let effective_tf = motion.resolve_animated_transform(
        id.raw(),
        layout_tree.effective_transform(store, id),
    );
    let has_tf = effective_tf.is_some_and(|t| !t.is_identity());
    let any_tf = in_transform || has_tf;

    let opacity_op_idx = ops.len();
    let pushed_opacity = style.opacity < 0.999;
    if pushed_opacity {
        ops.push(PaintOp::SaveOpacity(style.opacity));
    }

    let tf_op_idx = ops.len();
    if let Some(tf) = effective_tf
        && has_tf
    {
        ops.push(PaintOp::PushTransform {
            matrix: tf.to_surface_matrix_2d(rect.x, rect.y, rect.width, rect.height),
        });
    }

    let radius = style.border_radius.max(0.0);
    let in_clip = any_tf || intersects_clip(clip_bounds, rect, 1.0);

    if !effective_hidden
        && let Some(v) = store.try_row::<Visual>(id)
    {
        let shadow_res = v.box_shadows();
        if !shadow_res.is_none()
            && let Some(shadows) = store.resource::<BoxShadows>(shadow_res)
        {
            for sh in shadows.0.iter() {
                let shadow_bounds = LayoutRect {
                    x: rect.x + sh.offset_x - sh.spread_radius,
                    y: rect.y + sh.offset_y - sh.spread_radius,
                    width: rect.width + sh.spread_radius * 2.0,
                    height: rect.height + sh.spread_radius * 2.0,
                };
                if any_tf || intersects_clip(clip_bounds, shadow_bounds, sh.blur_radius * 1.5 + 1.0)
                {
                    ops.push(PaintOp::DrawShadow {
                        rect,
                        radius,
                        offset_x: sh.offset_x,
                        offset_y: sh.offset_y,
                        blur_radius: sh.blur_radius,
                        spread_radius: sh.spread_radius,
                        color: ColorRgba::from_u32(sh.color.0),
                    });
                }
            }
        }
    }

    if !effective_hidden && in_clip {
        let mut painted_gradient = false;
        if let Some(v) = store.try_row::<Visual>(id) {
            let fill_res = v.background_fill();
            if !fill_res.is_none()
                && let Some(fill) = store.resource::<BackgroundFillRes>(fill_res)
            {
                ops.push(PaintOp::FillRoundedRectGradient {
                    rect,
                    radius,
                    gradient: fill.0.clone(),
                });
                painted_gradient = true;
            }
        }
        if !painted_gradient && style.background.a > 0 {
            ops.push(PaintOp::FillRoundedRect {
                rect,
                radius,
                color: style.background,
            });
        }
        if style.border_width > 0.0 && style.border_color.a > 0 {
            ops.push(PaintOp::StrokeRoundedRect {
                rect,
                radius,
                width: style.border_width,
                color: style.border_color,
            });
        }
    }

    let resolved = resolve_node_text_style(store, layout_tree, motion, id, &style, inherited_text);

    if !effective_hidden && in_clip {
        if let Some(img) = store.try_row::<Image>(id) {
            let src_res = img.src();
            if !src_res.is_none()
                && let Some(ImageSrc::Url(url)) = store.resource::<ImageSrc>(src_res)
                && !url.is_empty()
            {
                let resolved_img = ImageCache::shared().resolve_cached_handle(url);
                ops.push(PaintOp::DrawImage {
                    rect,
                    radius,
                    src: url.clone(),
                    fit: img.fit(),
                    resolved: resolved_img,
                });
            }
        }

        if store.has::<TextInput>(id) {
            emit_text_input_ops(
                store,
                id,
                rect,
                radius,
                resolved.text_color,
                resolved.font_size,
                resolved.font_weight,
                scale_factor,
                focus,
                text_engine,
                ops,
            );
        } else if let Some(tc) = store.try_row::<TextContent>(id) {
            let text = tc.text();
            if !text.is_empty() && resolved.font_size > 0.0 && resolved.text_color.a > 0 {
                ops.push(PaintOp::DrawText {
                    rect,
                    text: text.to_owned(),
                    font_size: resolved.font_size,
                    font_weight: resolved.font_weight,
                    text_align: resolved.text_align,
                    color: resolved.text_color,
                });
            }
        }

        if table_registry
            .iter()
            .iter()
            .any(|sys| store.has_slot(id, sys.slot()))
        {
            ops.push(PaintOp::Plugin {
                node_id: id,
                rect,
                inherited_text_color: Rgba(resolved.text_color.to_u32()),
                plugin_epoch: plugin_epochs
                    .get(id.index())
                    .copied()
                    .unwrap_or(0)
                    .max(base_plugin_epoch),
            });
        }
    }

    let children = store.children(id);
    if !children.is_empty() {
        let clips = should_clip_children(store, id);
        let next_clip = if clips && !any_tf {
            intersect_rects(clip_bounds, rect)
        } else {
            Some(clip_bounds)
        };
        if let Some(child_clip) = next_clip {
            let clip_op_idx = ops.len();
            if clips {
                ops.push(PaintOp::PushClip { rect, radius });
            }
            let (sx, sy) = scroll_shift_for(store, scroll_offsets, id);
            let child_offset = (node_offset.0 - sx, node_offset.1 - sy);
            let child_inherited = inherited_from_resolved(resolved);

            let has_z_order = children.len() > 1
                && children
                    .iter()
                    .any(|&cid| store.try_row::<Visual>(cid).is_some_and(|v| v.z_index() != 0));
            if has_z_order {
                let start = sort_scratch.len();
                sort_scratch.extend_from_slice(children);
                sort_scratch[start..]
                    .sort_by_key(|&cid| store.try_row::<Visual>(cid).map_or(0, |v| v.z_index()));
                let end = sort_scratch.len();
                for i in start..end {
                    let cid = sort_scratch[i];
                    emit_node_into(
                        store,
                        layout_tree,
                        scroll_offsets,
                        focus,
                        motion,
                        table_registry,
                        plugin_epochs,
                        base_plugin_epoch,
                        scale_factor,
                        text_engine,
                        child_clip,
                        child_offset,
                        any_tf,
                        effective_hidden,
                        child_inherited,
                        sort_scratch,
                        ops,
                        cid,
                    );
                }
                sort_scratch.truncate(start);
            } else {
                for &cid in children {
                    emit_node_into(
                        store,
                        layout_tree,
                        scroll_offsets,
                        focus,
                        motion,
                        table_registry,
                        plugin_epochs,
                        base_plugin_epoch,
                        scale_factor,
                        text_engine,
                        child_clip,
                        child_offset,
                        any_tf,
                        effective_hidden,
                        child_inherited,
                        sort_scratch,
                        ops,
                        cid,
                    );
                }
            }

            if clips {
                if ops.len() == clip_op_idx + 1 {
                    ops.pop();
                } else {
                    ops.push(PaintOp::PopClip);
                }
            }
        }
    }

    if !effective_hidden
        && in_clip
        && store.has::<Scroll>(id)
        && let Some((cw, ch)) = compute_scroll_content_size(store, layout_tree, id)
    {
        let (sx, sy) = scroll_offsets.get(&id.raw()).copied().unwrap_or((0.0, 0.0));
        for_each_scrollbar_thumb(rect, sx, sy, cw, ch, |r, rad, color| {
            ops.push(PaintOp::FillRoundedRect {
                rect: r,
                radius: rad,
                color,
            });
        });
    }

    if has_tf {
        if ops.len() == tf_op_idx + 1 {
            ops.pop();
        } else {
            ops.push(PaintOp::PopTransform);
        }
    }
    if pushed_opacity {
        if ops.len() == opacity_op_idx + 1 {
            ops.pop();
        } else {
            ops.push(PaintOp::Restore);
        }
    }
}
