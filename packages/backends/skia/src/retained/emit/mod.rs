//! Node-local paint-chunk emission and property-node population for [`super::CompositorScene`].

use nve_abi::{xxh64, ColorRgba, NodeId};
use nve_backend_headless::HeadlessBackend;
use nve_engine::LayoutRect;
use nve_layout::{
    paragraph_content_insets, paragraph_runs, paragraph_text_str, StackingStyleSource,
    StoreLayoutEngine,
};
use nve_store::{NodeStore, Rgba};
use nve_tables::snapshots::VisualSnapshot;
use nve_tables::tables::{
    BackgroundFillRes, BoxShadows, Image, ImageSrc, ImageSrcView, Position, Scroll, TextContent,
    TextInput, Visual,
};
use nve_tables::transform::Transform2D;

pub(crate) mod helpers;

use super::chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
use super::paragraph_arena::{has_focused_inline_run, is_plain_single_run_paragraph};
use super::property_tree::{
    ClipNode, EffectNode, ScrollPropIdx, ScrollPropertyNode, TransformNode, TF_HAS_TRANSFORM, TF_IS_STICKY, TF_IS_TOP_LAYER, TF_SHOW_SCROLLBARS,
};
use super::sync::SkiaStackingStyleSource;
use crate::frame_hook::SkiaFrameHooks;
use crate::image_cache::ImageCache;
use crate::table_system::{SkiaPaintPhase, SkiaTableRegistry};
use crate::text::CosmicTextEngine;
use crate::text_cache::{canonical_f32, normalize_text_align};
use crate::TextFocusState;

/// Deterministic `xxh64` digest of inherited text style + visibility propagated to children,
/// used to stop-prune subtree repaints whenever a descendant overrides all changed fields.
#[inline]
pub(crate) fn compute_inherit_hash(text: ResolvedChunkText, effective_hidden: bool) -> u64 {
    let mut bytes = [0u8; 16];
    bytes[0..2].copy_from_slice(&text.font_weight.to_le_bytes());
    bytes[2] = normalize_text_align(text.text_align) as u8;
    bytes[3] = u8::from(effective_hidden);
    bytes[4..8].copy_from_slice(&text.text_color.to_u32().to_le_bytes());
    let font_size_bits = canonical_f32(text.font_size).to_bits();
    bytes[8..12].copy_from_slice(&font_size_bits.to_le_bytes());
    xxh64(&bytes, 0)
}

/// Shared read-only inputs threaded into chunk emission and sync passes.
pub(crate) struct SceneSyncEnv<'a, L: StoreLayoutEngine> {
    pub store: &'a NodeStore,
    pub layout_tree: &'a HeadlessBackend<L>,
    pub focus: &'a TextFocusState,
    pub frame_hooks: &'a SkiaFrameHooks,
    pub table_registry: &'a SkiaTableRegistry,
    pub plugin_epochs: &'a [u64],
    pub base_plugin_epoch: u64,
    pub text_engine: &'a CosmicTextEngine,
}

impl<L: StoreLayoutEngine> SceneSyncEnv<'_, L> {
    #[inline]
    pub(crate) fn plugin_epoch_of(&self, id: NodeId) -> u64 {
        self.plugin_epochs
            .get(id.index())
            .copied()
            .unwrap_or(0)
            .max(self.base_plugin_epoch)
    }

    #[inline]
    pub(super) fn build_scroll_property_node(
        &self,
        id: NodeId,
        fallback_w: f32,
        fallback_h: f32,
    ) -> ScrollPropertyNode {
        let (scroll_shift_x, scroll_shift_y) =
            self.layout_tree.scene().compositor_scroll_shift(self.store, id);
        let (scroll_raw_x, scroll_raw_y) = self.layout_tree.scene().scroll_offset(id);
        let (overscroll_x, overscroll_y) = self.layout_tree.scene().scroll_overscroll(id);
        let (content_w, content_h) = self
            .layout_tree
            .scene()
            .scroll_content_size(self.store, id)
            .unwrap_or((fallback_w, fallback_h));
        ScrollPropertyNode {
            scroll_shift_x,
            scroll_shift_y,
            scroll_raw_x,
            scroll_raw_y,
            content_w,
            content_h,
            overscroll_x,
            overscroll_y,
        }
    }

    /// Populates `TransformNode`, `ClipNode`, `EffectNode`, and (sparsely) `scrolls` for `id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_property_nodes(
        &self,
        id: NodeId,
        base_rect: LayoutRect,
        inherited_hidden: bool,
        style: &VisualSnapshot,
        tf_node: &mut TransformNode,
        clip_node: &mut ClipNode,
        effect_node: &mut EffectNode,
        scrolls: &mut Vec<ScrollPropertyNode>,
    ) {
        let style_src = SkiaStackingStyleSource::new(self.layout_tree, self.frame_hooks);
        let resolved_overlay = self.layout_tree.scene().resolved_overlay(id);
        let (stx, sty, eff_w, eff_h, is_sticky) = if let Some(ro) = resolved_overlay {
            (ro.origin_x - base_rect.x, ro.origin_y - base_rect.y, ro.width, ro.height, false)
        } else {
            let (sx, sy) = self.layout_tree.compute_sticky_delta(self.store, id);
            (sx, sy, base_rect.width, base_rect.height, style_src.position_of(self.store, id) == Position::Sticky)
        };
        let effective_tf = self
            .frame_hooks
            .resolve_transform(id, self.layout_tree.effective_transform(self.store, id));

        let has_scroll_table = self.store.has::<Scroll>(id);
        let scroll_idx = if has_scroll_table || style_src.is_scrollable(self.store, id) {
            let idx = ScrollPropIdx(scrolls.len() as u32);
            scrolls.push(self.build_scroll_property_node(id, eff_w, eff_h));
            idx
        } else {
            ScrollPropIdx::NONE
        };

        tf_node.base_x = base_rect.x;
        tf_node.base_y = base_rect.y;
        tf_node.width = eff_w;
        tf_node.height = eff_h;
        tf_node.sticky_x = stx;
        tf_node.sticky_y = sty;
        tf_node.scroll_idx = scroll_idx;
        tf_node.flags = 0;
        if let Some(t) = effective_tf
            && !t.is_identity()
        {
            tf_node.local_transform = t;
            tf_node.flags |= TF_HAS_TRANSFORM;
        } else {
            tf_node.local_transform = Transform2D::IDENTITY;
        }
        if is_sticky {
            tf_node.flags |= TF_IS_STICKY;
        }
        if has_scroll_table {
            tf_node.flags |= TF_SHOW_SCROLLBARS;
        }
        if resolved_overlay.is_some() {
            tf_node.flags |= TF_IS_TOP_LAYER;
        }

        clip_node.clips_children = !style_src.is_display_contents(self.store, id)
            && style_src.clips_overflow(self.store, id);
        clip_node.radius = style.border_radius.max(0.0);

        let effective_hidden = style_src.visibility_hidden(self.store, id, inherited_hidden);
        effect_node.opacity = style.opacity;
        effect_node.effective_hidden = effective_hidden;
    }

    /// Re-emits all node-local shadow and body paint ops for `meta` into `arenas`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_chunk_local_ops(
        &self,
        id: NodeId,
        width: f32,
        height: f32,
        style: &VisualSnapshot,
        resolved_text: ResolvedChunkText,
        effective_hidden: bool,
        arenas: &mut ChunkArenas,
        meta: &mut NodeChunkMeta,
    ) {
        let prev_total = (meta.shadow_len as usize) + (meta.op_len as usize);
        let prev_cap = usize::from(meta.op_cap).max(prev_total);
        let prev_slot = (prev_cap > 0)
            .then_some((meta.shadow_start as usize, prev_cap))
            .filter(|&(start, cap)| {
                (meta.shadow_start as usize).saturating_add(meta.shadow_len as usize)
                    == meta.op_start as usize
                    && start.saturating_add(cap) <= arenas.ops.len()
            });
        arenas.retire_chunk_ops(meta);

        let local_rect = LayoutRect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let radius = style.border_radius.max(0.0);
        let plugin_epoch = self.plugin_epoch_of(id);
        meta.plugin_epoch = plugin_epoch;

        if effective_hidden {
            return;
        }

        let shadow_view = self
            .store
            .try_row::<Visual>(id)
            .map(|v| v.box_shadows())
            .filter(|rid| !rid.is_none())
            .and_then(|rid| self.store.resource::<BoxShadows>(rid));

        // Emit into `ops_scratch` by swapping with `ops`, then overwrite the chunk's prior slot
        // in-place when `new_total <= prev_total` so `:hover`/`:active`/`:focus`/`:drag-over`
        // transitions incur 0 arena churn and 0 heap allocations in steady state.
        arenas.ops_scratch.clear();
        std::mem::swap(&mut arenas.ops, &mut arenas.ops_scratch);

        // 1. Outer box shadows (separate span so replay culls shadows with blur/spread padding).
        let shadow_start = arenas.ops.len() as u32;
        if let Some(shadows) = shadow_view {
            for sh in shadows.iter().filter(|sh| !sh.inset) {
                arenas.ops.push(LocalPaintOp::DrawShadow {
                    radius,
                    offset_x: sh.offset_x,
                    offset_y: sh.offset_y,
                    blur_radius: sh.blur_radius,
                    spread_radius: sh.spread_radius,
                    color: ColorRgba::from(sh.color),
                    border_width: 0.0,
                    inset: false,
                });
            }
        }
        let shadow_len = (arenas.ops.len() as u32) - shadow_start;

        // 2. Body ops in CSS paint order: background gradient/fill -> image -> inset shadows ->
        //    border -> text/text_input -> plugins.
        let op_start = arenas.ops.len() as u32;

        let mut painted_gradient = false;
        if let Some(fill_res) = self.layout_tree.scene().effective_background_fill_res(self.store, id)
            && let Some(fill) = self.store.resource::<BackgroundFillRes>(fill_res)
        {
            let gradient_idx = arenas.push_gradient(fill.to_owned());
            arenas.ops.push(LocalPaintOp::FillRoundedRectGradient {
                local_rect,
                radius,
                gradient_idx,
            });
            painted_gradient = true;
        }
        if !painted_gradient && style.background.a > 0 {
            arenas.ops.push(LocalPaintOp::FillRoundedRect {
                local_rect,
                radius,
                color: style.background,
            });
        }

        if let Some(img) = self.store.try_row::<Image>(id) {
            let src_res = img.src();
            if !src_res.is_none()
                && let Some(src_view) = self.store.resource::<ImageSrc>(src_res)
            {
                let mut key_buf = [0u8; 48];
                let src_key: Option<&str> = match src_view {
                    ImageSrcView::Url(url) if !url.is_empty() => Some(url),
                    ImageSrcView::EncodedBytes(bytes) if !bytes.is_empty() => Some(
                        crate::image_cache::format_encoded_bytes_key(bytes, &mut key_buf),
                    ),
                    _ => None,
                };
                if let Some(key) = src_key {
                    let resolved = ImageCache::shared().resolve_cached_handle(key);
                    let handle_idx = arenas.push_image_handle(resolved);
                    let (str_off, str_len) = arenas.push_str(key);
                    arenas.ops.push(LocalPaintOp::DrawImage {
                        local_rect,
                        radius,
                        str_off,
                        str_len,
                        fit: img.fit(),
                        sampling: img.sampling(),
                        handle_idx,
                        resource_id: src_res,
                    });
                }
            }
        }

        let active_plugins = self.table_registry.active_mask(self.store, id);
        if (active_plugins & self.table_registry.before_borders_mask()) != 0 {
            arenas.ops.push(LocalPaintOp::Plugin {
                node_id: id,
                local_rect,
                radius,
                inherited_text_color: Rgba::from(resolved_text.text_color),
                plugin_epoch,
                phase: SkiaPaintPhase::BeforeBorders,
            });
        }

        if let Some(shadows) = shadow_view {
            for sh in shadows.iter().filter(|sh| sh.inset) {
                arenas.ops.push(LocalPaintOp::DrawShadow {
                    radius,
                    offset_x: sh.offset_x,
                    offset_y: sh.offset_y,
                    blur_radius: sh.blur_radius,
                    spread_radius: sh.spread_radius,
                    color: ColorRgba::from(sh.color),
                    border_width: style.border_width.max(0.0),
                    inset: true,
                });
            }
        }

        if style.border_width > 0.0 && style.border_color.a > 0 {
            arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: style.border_width,
                color: style.border_color,
            });
        }

        let fg_op_offset = ((arenas.ops.len() as u32) - op_start).min(u16::MAX as u32) as u16;

        if self.store.has::<TextInput>(id) {
            self.emit_text_input_local_ops(
                id,
                local_rect,
                radius,
                resolved_text.text_color,
                resolved_text.font_size,
                resolved_text.font_weight,
                arenas,
            );
        } else if self.store.has::<TextContent>(id) {
            let mut emitted_paragraph = false;
            if let Some(paras) = self.layout_tree.scene().paragraphs()
                && let Some(&span) = paras.paragraph_of(id)
                && let Some(view) = paras.paragraph_view(self.store, id)
            {
                let runs = paragraph_runs(&view);
                if !runs.is_empty() && !paragraph_text_str(&view).is_empty() {
                    let has_focused = has_focused_inline_run(
                        self.store,
                        id,
                        runs,
                        self.focus.focused_node,
                    );
                    let text_color_hooked = self.frame_hooks.overrides_text_color(id);
                    if !is_plain_single_run_paragraph(
                        self.store,
                        id,
                        &view,
                        resolved_text,
                        has_focused,
                        text_color_hooked,
                    ) {
                        let (cl, ct, cr, cb) = paragraph_content_insets(self.store, id, width);
                        let content_rect = LayoutRect {
                            x: cl,
                            y: ct,
                            width: (width - cl - cr).max(0.0),
                            height: (height - ct - cb).max(0.0),
                        };
                        let para_slot = arenas.alloc_paragraph_slot();
                        let entry = &mut arenas.paragraphs[para_slot as usize];
                        entry.update_from_view(
                            self.store,
                            id,
                            &view,
                            span,
                            self.focus.focused_node,
                            text_color_hooked.then_some((id, resolved_text.text_color)),
                        );
                        let paint_hash = entry.paint_hash;
                        arenas.ops.push(LocalPaintOp::DrawParagraph {
                            local_rect: content_rect,
                            para_slot,
                            paint_hash,
                        });
                        emitted_paragraph = true;
                    }
                }
            }
            if !emitted_paragraph
                && let Some(tc) = self.store.try_row::<TextContent>(id)
            {
                let text = tc.text();
                if !text.is_empty() && resolved_text.font_size > 0.0 && resolved_text.text_color.a > 0 {
                    let (str_off, str_len) = arenas.push_str(text);
                    arenas.ops.push(LocalPaintOp::DrawText {
                        local_rect,
                        str_off,
                        str_len,
                        font_size: resolved_text.font_size,
                        font_weight: resolved_text.font_weight,
                        text_align: resolved_text.text_align,
                        color: resolved_text.text_color,
                    });
                }
            }
        }

        if (active_plugins & self.table_registry.foreground_mask()) != 0 {
            arenas.ops.push(LocalPaintOp::Plugin {
                node_id: id,
                local_rect,
                radius,
                inherited_text_color: Rgba::from(resolved_text.text_color),
                plugin_epoch,
                phase: SkiaPaintPhase::Foreground,
            });
        }

        let op_len = (arenas.ops.len() as u32) - op_start;
        std::mem::swap(&mut arenas.ops, &mut arenas.ops_scratch);
        let new_total = (shadow_len as usize) + (op_len as usize);
        if new_total == 0 {
            if let Some((slot_start, slot_cap)) = prev_slot {
                let base = slot_start as u32;
                meta.shadow_start = base;
                meta.op_start = base;
                meta.op_cap = u16::try_from(slot_cap).unwrap_or(u16::MAX);
            } else {
                meta.shadow_start = 0;
                meta.op_start = 0;
                meta.op_cap = 0;
            }
            meta.shadow_len = 0;
            meta.op_len = 0;
            meta.fg_op_offset = 0;
        } else if let Some((slot_start, slot_cap)) = prev_slot
            && new_total <= slot_cap
        {
            arenas.ops[slot_start..slot_start + new_total]
                .copy_from_slice(&arenas.ops_scratch[..new_total]);
            let base = slot_start as u32;
            meta.shadow_start = base;
            meta.shadow_len = shadow_len;
            meta.op_start = base + shadow_len;
            meta.op_len = op_len;
            meta.fg_op_offset = fg_op_offset;
            meta.op_cap = u16::try_from(slot_cap).unwrap_or(u16::MAX);
            arenas.dead_ops = arenas.dead_ops.saturating_sub(new_total);
            arenas.live_op_count += new_total;
        } else {
            let base = arenas.ops.len() as u32;
            arenas.ops.extend_from_slice(&arenas.ops_scratch[..new_total]);
            meta.shadow_start = base;
            meta.shadow_len = shadow_len;
            meta.op_start = base + shadow_len;
            meta.op_len = op_len;
            meta.fg_op_offset = fg_op_offset;
            meta.op_cap = u16::try_from(new_total).unwrap_or(u16::MAX);
            arenas.live_op_count += new_total;
        }
    }
}
