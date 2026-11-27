//! Zero-copy `SceneRelocView` (`NVERELOC` Frame-0) compilation directly into [`SkiaBackend`]'s
//! retained [`CompositorScene`] with zero layout computation.

use nve_components::tables::ImageFit;
use nve_engine::{BackendError, LayoutRect, SceneRelocView, StoreLayoutEngine};
use nve_store::NodeId as StoreNodeId;

use crate::display_list::InheritedTextStyle;
use crate::image_cache::ImageCache;
use crate::raster::parse_box_shadow;
use crate::retained::chunks::{LocalPaintOp, NodeChunkMeta, ResolvedChunkText, CHUNK_LIVE};
use crate::retained::emit_helpers::sort_ordered_children_in_place;
use crate::retained::property_tree::{ChunkIdx, ClipNode, EffectNode, ScrollPropIdx, TransformNode};
use crate::retained::CompositorScene;
use crate::text::TextAlign;
use crate::{SkiaBackend, MAX_HIT_TEST_DEPTH};

#[inline]
fn decode_text_align(v: u8) -> TextAlign {
    match v {
        1 => TextAlign::Center,
        2 => TextAlign::Right,
        _ => TextAlign::Left,
    }
}

#[inline]
fn decode_image_fit(v: u8) -> ImageFit {
    match v {
        1 => ImageFit::Contain,
        2 => ImageFit::Fill,
        3 => ImageFit::None,
        4 => ImageFit::ScaleDown,
        _ => ImageFit::Cover,
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Compiles a pre-laid-out [`SceneRelocView`] (`frame0.nvereloc`) directly into this
    /// backend's retained [`CompositorScene`] with zero layout work.
    pub fn load_scene_reloc(&mut self, view: &SceneRelocView<'_>) -> Result<(), BackendError> {
        let vp = view.viewport();
        self.viewport = vp;
        self.scene.clear();
        self.scene.viewport_width = vp.width;
        self.scene.viewport_height = vp.height;
        self.scene.scale_factor = vp.scale_factor;
        self.scene_from_reloc = true;
        if view.nodes().is_empty() {
            self.scene.initialized = true;
            return Ok(());
        }
        let root = emit_reloc_chunk(
            view,
            view.root().root_node_index as usize,
            ChunkIdx::NONE,
            InheritedTextStyle::default(),
            &mut self.scene,
            0,
        )?;
        self.scene.root = root;
        self.scene.initialized = true;
        Ok(())
    }
}

fn emit_reloc_chunk(
    view: &SceneRelocView<'_>,
    idx: usize,
    parent_chunk: ChunkIdx,
    inherited_text: InheritedTextStyle,
    scene: &mut CompositorScene,
    depth: usize,
) -> Result<Option<ChunkIdx>, BackendError> {
    if depth > MAX_HIT_TEST_DEPTH {
        return Ok(None);
    }
    let Some(node) = view.node(idx) else {
        return Ok(None);
    };
    if node.is_hidden() {
        return Ok(None);
    }
    let rect = node.computed_rect();
    let style = node.style_props();
    if style.opacity <= 0.001 {
        return Ok(None);
    }

    let cidx = ChunkIdx(scene.chunks.len() as u32);
    let radius = style.border_radius.max(0.0);
    let local_rect = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: rect.width,
        height: rect.height,
    };

    scene.props.push_slot(
        TransformNode {
            base_x: rect.x,
            base_y: rect.y,
            width: rect.width,
            height: rect.height,
            sticky_x: 0.0,
            sticky_y: 0.0,
            scroll_idx: ScrollPropIdx::NONE,
            local_transform: nve_components::transform::Transform2D::IDENTITY,
            flags: 0,
        },
        ClipNode {
            radius,
            clips_children: node.clips_children(),
        },
        EffectNode {
            opacity: style.opacity,
            effective_hidden: false,
        },
    );

    let effective_weight = if node.font_weight != 400 {
        node.font_weight
    } else {
        inherited_text.font_weight.unwrap_or(400)
    };
    let effective_align = if node.text_align != 0 {
        decode_text_align(node.text_align)
    } else {
        inherited_text.text_align.unwrap_or_default()
    };

    let shadow_start = scene.arenas.ops.len() as u32;
    let box_shadow = view
        .box_shadow_of(node)
        .map_err(|e| BackendError::Internal(e.to_string()))?;
    if !box_shadow.is_empty() {
        for sh in parse_box_shadow(box_shadow) {
            scene.arenas.ops.push(LocalPaintOp::DrawShadow {
                radius,
                offset_x: sh.offset_x,
                offset_y: sh.offset_y,
                blur_radius: sh.blur_radius,
                spread_radius: sh.spread_radius,
                color: sh.color,
            });
        }
    }
    let shadow_len = (scene.arenas.ops.len() as u32) - shadow_start;

    let op_start = scene.arenas.ops.len() as u32;
    if style.background.a > 0 {
        scene.arenas.ops.push(LocalPaintOp::FillRoundedRect {
            local_rect,
            radius,
            color: style.background,
        });
    }
    if style.border_width > 0.0 && style.border_color.a > 0 {
        scene.arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
            local_rect,
            radius,
            width: style.border_width,
            color: style.border_color,
        });
    }

    let src = view
        .image_src_of(node)
        .map_err(|e| BackendError::Internal(e.to_string()))?;
    if !src.is_empty() {
        let resolved = ImageCache::shared().resolve_cached_handle(src);
        let handle_idx = scene.arenas.push_image_handle(resolved);
        let (str_off, str_len) = scene.arenas.push_str(src);
        scene.arenas.ops.push(LocalPaintOp::DrawImage {
            local_rect,
            radius,
            str_off,
            str_len,
            fit: decode_image_fit(node.image_resize_mode),
            handle_idx,
        });
    }

    let text = view
        .text_of(node)
        .map_err(|e| BackendError::Internal(e.to_string()))?;
    if !text.is_empty() && style.font_size > 0.0 && style.text_color.a > 0 {
        let (str_off, str_len) = scene.arenas.push_str(text);
        scene.arenas.ops.push(LocalPaintOp::DrawText {
            local_rect,
            str_off,
            str_len,
            font_size: style.font_size,
            font_weight: effective_weight,
            text_align: effective_align,
            color: style.text_color,
        });
    }
    let op_len = (scene.arenas.ops.len() as u32) - op_start;
    scene.arenas.live_op_count += (shadow_len as usize) + (op_len as usize);

    scene.chunks.push(NodeChunkMeta {
        node_id: StoreNodeId(idx as u32),
        parent_chunk,
        shadow_start,
        shadow_len,
        op_start,
        op_len,
        children_start: 0,
        children_len: 0,
        z_index: node.z_index,
        dom_order: 0,
        plugin_epoch: 0,
        child_inherit_hash: 0,
        resolved_text: ResolvedChunkText {
            font_weight: effective_weight,
            text_align: effective_align,
            text_color: style.text_color,
            font_size: style.font_size,
        },
        flags: CHUNK_LIVE,
    });

    let child_inherited = InheritedTextStyle {
        font_weight: Some(effective_weight),
        text_align: Some(effective_align),
        text_color: Some(style.text_color),
        font_size: Some(style.font_size),
    };
    let raw_children = view
        .children_of(node)
        .map_err(|e| BackendError::Internal(e.to_string()))?;
    if !raw_children.is_empty() {
        let mut child_chunks = Vec::with_capacity(raw_children.len());
        let mut has_z = false;
        for &child_node_idx in raw_children {
            if let Some(child_cidx) = emit_reloc_chunk(
                view,
                child_node_idx as usize,
                cidx,
                child_inherited,
                scene,
                depth + 1,
            )? {
                let dom_order = child_chunks.len() as u32;
                let cm = &mut scene.chunks[child_cidx.index()];
                cm.dom_order = dom_order;
                if cm.z_index != 0 {
                    has_z = true;
                }
                child_chunks.push(child_cidx);
            }
        }
        if !child_chunks.is_empty() {
            let start = scene.arenas.ordered_children.len() as u32;
            scene.arenas.ordered_children.extend_from_slice(&child_chunks);
            let len = child_chunks.len() as u32;
            scene.chunks[cidx.index()].children_start = start;
            scene.chunks[cidx.index()].children_len = len;
            if has_z && len > 1 {
                sort_ordered_children_in_place(cidx, &scene.chunks, &mut scene.arenas.ordered_children);
            }
        }
    }

    Ok(Some(cidx))
}
