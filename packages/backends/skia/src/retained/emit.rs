//! Node-local paint-chunk emission and typography/visibility inheritance helpers for
//! [`super::CompositorScene`].

use std::collections::HashMap;

use nve_abi::{xxh64, ColorRgba, NodeId};
use nve_backend_headless::HeadlessBackend;
use nve_components::style_patch::{Display, VisualSnapshot};
use nve_components::tables::{
    is_hidden_text_input, BackgroundFillRes, BoxShadows, Display as NveDisplay, Image, ImageSrc,
    Layout, Position, Scroll, TextAlign as NveTextAlign, TextContent, TextInput, Typography,
    Visual,
};
use nve_engine::{LayoutRect, StoreLayoutEngine};
use nve_store::{NodeId as StoreNodeId, NodeStore, Rgba};

use super::chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
use super::property_tree::{
    ClipNode, EffectNode, TransformNode, TF_HAS_SCROLL, TF_HAS_TRANSFORM, TF_IS_STICKY,
};
use crate::display_list::{scroll_shift_for, should_clip_children, InheritedTextStyle};
use crate::image_cache::ImageCache;
use crate::motion::MotionDriver;
use crate::scroll::compute_scroll_content_size;
use crate::table_system::SkiaTableRegistry;
use crate::text::{CosmicTextEngine, TextAlign};
use crate::TextFocusState;

#[inline]
pub(crate) fn map_text_align(align: NveTextAlign) -> TextAlign {
    match align {
        NveTextAlign::Start | NveTextAlign::Left | NveTextAlign::Justify => TextAlign::Left,
        NveTextAlign::Center => TextAlign::Center,
        NveTextAlign::End | NveTextAlign::Right => TextAlign::Right,
    }
}

/// Deterministic `xxh64` digest of inherited text style + visibility propagated to children,
/// used to stop-prune subtree repaints whenever a descendant overrides all changed fields.
#[inline]
pub(crate) fn compute_inherit_hash(text: ResolvedChunkText, effective_hidden: bool) -> u64 {
    let mut bytes = [0u8; 16];
    bytes[0..2].copy_from_slice(&text.font_weight.to_le_bytes());
    bytes[2] = match text.text_align {
        TextAlign::Left => 0,
        TextAlign::Center => 1,
        TextAlign::Right => 2,
    };
    bytes[3] = u8::from(effective_hidden);
    bytes[4..8].copy_from_slice(&text.text_color.to_u32().to_le_bytes());
    bytes[8..12].copy_from_slice(&text.font_size.to_bits().to_le_bytes());
    xxh64(&bytes, 0)
}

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

/// Shared read-only inputs threaded into chunk emission and sync passes.
pub(crate) struct SceneSyncEnv<'a, L: StoreLayoutEngine> {
    pub store: &'a NodeStore,
    pub layout_tree: &'a HeadlessBackend<L>,
    pub scroll_offsets: &'a HashMap<NodeId, (f32, f32)>,
    pub focus: &'a TextFocusState,
    pub motion: &'a MotionDriver,
    pub table_registry: &'a SkiaTableRegistry,
    pub plugin_epochs: &'a [u64],
    pub base_plugin_epoch: u64,
    pub text_engine: &'a CosmicTextEngine,
}

impl<L: StoreLayoutEngine> SceneSyncEnv<'_, L> {
    #[inline]
    pub(crate) fn plugin_epoch_of(&self, id: StoreNodeId) -> u64 {
        self.plugin_epochs
            .get(id.index())
            .copied()
            .unwrap_or(0)
            .max(self.base_plugin_epoch)
    }

    /// Populates `TransformNode`, `ClipNode`, and `EffectNode` for `id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_property_nodes(
        &self,
        id: StoreNodeId,
        base_rect: LayoutRect,
        inherited_hidden: bool,
        style: &VisualSnapshot,
        tf_node: &mut TransformNode,
        clip_node: &mut ClipNode,
        effect_node: &mut EffectNode,
    ) {
        let (stx, sty) = self.layout_tree.compute_sticky_delta(self.store, id);
        let effective_tf = self
            .motion
            .resolve_animated_transform(id.raw(), self.layout_tree.effective_transform(self.store, id));
        let is_sticky = self
            .store
            .try_row::<Layout>(id)
            .is_some_and(|l| l.position() == Position::Sticky);
        let has_scroll = self.store.has::<Scroll>(id);
        let (scroll_shift_x, scroll_shift_y) = if has_scroll {
            scroll_shift_for(self.store, self.scroll_offsets, id)
        } else {
            (0.0, 0.0)
        };
        let (scroll_raw_x, scroll_raw_y) = if has_scroll {
            self.scroll_offsets.get(&id.raw()).copied().unwrap_or((0.0, 0.0))
        } else {
            (0.0, 0.0)
        };
        let (content_w, content_h) = if has_scroll {
            compute_scroll_content_size(self.store, self.layout_tree, id)
                .unwrap_or((base_rect.width, base_rect.height))
        } else {
            (0.0, 0.0)
        };

        tf_node.base_x = base_rect.x;
        tf_node.base_y = base_rect.y;
        tf_node.width = base_rect.width;
        tf_node.height = base_rect.height;
        tf_node.sticky_x = stx;
        tf_node.sticky_y = sty;
        tf_node.scroll_shift_x = scroll_shift_x;
        tf_node.scroll_shift_y = scroll_shift_y;
        tf_node.scroll_raw_x = scroll_raw_x;
        tf_node.scroll_raw_y = scroll_raw_y;
        tf_node.content_w = content_w;
        tf_node.content_h = content_h;
        tf_node.flags = 0;
        if let Some(t) = effective_tf
            && !t.is_identity()
        {
            tf_node.local_transform = t;
            tf_node.flags |= TF_HAS_TRANSFORM;
        } else {
            tf_node.local_transform = nve_components::transform::Transform2D::IDENTITY;
        }
        if has_scroll {
            tf_node.flags |= TF_HAS_SCROLL;
        }
        if is_sticky {
            tf_node.flags |= TF_IS_STICKY;
        }

        clip_node.clips_children = should_clip_children(self.store, id);
        clip_node.radius = style.border_radius.max(0.0);

        let effective_hidden = self
            .store
            .try_row::<Visual>(id)
            .map_or(inherited_hidden, |v| v.visibility().resolve(inherited_hidden));
        effect_node.opacity = style.opacity;
        effect_node.effective_hidden = effective_hidden;
    }

    /// Re-emits all node-local shadow and body paint ops for `meta` into `arenas`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_chunk_local_ops(
        &self,
        id: StoreNodeId,
        width: f32,
        height: f32,
        style: &VisualSnapshot,
        resolved_text: ResolvedChunkText,
        effective_hidden: bool,
        arenas: &mut ChunkArenas,
        meta: &mut NodeChunkMeta,
    ) {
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

        // 1. Box shadows (separate span so replay culls shadows with blur/spread padding).
        let shadow_start = arenas.ops.len() as u32;
        if let Some(v) = self.store.try_row::<Visual>(id) {
            let shadow_res = v.box_shadows();
            if !shadow_res.is_none()
                && let Some(shadows) = self.store.resource::<BoxShadows>(shadow_res)
            {
                for sh in shadows.0.iter() {
                    arenas.ops.push(LocalPaintOp::DrawShadow {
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
        let shadow_len = (arenas.ops.len() as u32) - shadow_start;

        // 2. Body ops (background gradient/fill, border, image, text/text_input, plugins).
        let op_start = arenas.ops.len() as u32;

        let mut painted_gradient = false;
        if let Some(v) = self.store.try_row::<Visual>(id) {
            let fill_res = v.background_fill();
            if !fill_res.is_none()
                && let Some(fill) = self.store.resource::<BackgroundFillRes>(fill_res)
            {
                let gradient_idx = arenas.push_gradient(fill.0.clone());
                arenas.ops.push(LocalPaintOp::FillRoundedRectGradient {
                    local_rect,
                    radius,
                    gradient_idx,
                });
                painted_gradient = true;
            }
        }
        if !painted_gradient && style.background.a > 0 {
            arenas.ops.push(LocalPaintOp::FillRoundedRect {
                local_rect,
                radius,
                color: style.background,
            });
        }

        if style.border_width > 0.0 && style.border_color.a > 0 {
            arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: style.border_width,
                color: style.border_color,
            });
        }

        if let Some(img) = self.store.try_row::<Image>(id) {
            let src_res = img.src();
            if !src_res.is_none()
                && let Some(ImageSrc::Url(url)) = self.store.resource::<ImageSrc>(src_res)
                && !url.is_empty()
            {
                let resolved = ImageCache::shared().resolve_cached_handle(url);
                let (str_off, str_len) = arenas.push_str(url);
                arenas.ops.push(LocalPaintOp::DrawImage {
                    local_rect,
                    radius,
                    str_off,
                    str_len,
                    fit: img.fit(),
                    resolved,
                });
            }
        }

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
        } else if let Some(tc) = self.store.try_row::<TextContent>(id) {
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

        if self
            .table_registry
            .iter()
            .iter()
            .any(|sys| self.store.has_slot(id, sys.slot()))
        {
            arenas.ops.push(LocalPaintOp::Plugin {
                node_id: id,
                local_rect,
                inherited_text_color: Rgba(resolved_text.text_color.to_u32()),
                plugin_epoch,
            });
        }

        let op_len = (arenas.ops.len() as u32) - op_start;
        meta.shadow_start = shadow_start;
        meta.shadow_len = shadow_len;
        meta.op_start = op_start;
        meta.op_len = op_len;
        arenas.live_op_count += (shadow_len as usize) + (op_len as usize);
    }
}
