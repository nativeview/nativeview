//! Generation-checked chunk allocation helpers for [`super::emit`] and [`super::sync`].

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;
use nativeview_tables::shape::BoxShape;
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::tables::{
    BorderStyle, BoxShadow, CornerCurve, OutlineOuterBox, ResolvedBoxBorders,
};

use crate::chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta};
use crate::property_tree::{ChunkIdx, ClipNode, EffectNode, PropertyTrees, TransformNode};

/// Ensures `node_to_chunk` is sized for `id` and returns or allocates a [`ChunkIdx`].
///
/// Enforces generation equality (`meta.node_id == id`): if `NodeStore` recycled `id.index()`
/// with a newer generation before the previous chunk was retired, the old chunk's ops, child
/// span, and property slots are retired and reset immediately, returning `(existing, true)`.
pub(crate) fn get_or_alloc_chunk(
    id: NodeId,
    parent_chunk: ChunkIdx,
    node_to_chunk: &mut Vec<ChunkIdx>,
    chunks: &mut Vec<NodeChunkMeta>,
    free_chunks: &mut Vec<ChunkIdx>,
    props: &mut PropertyTrees,
    arenas: &mut ChunkArenas,
) -> (ChunkIdx, bool) {
    let idx = id.index();
    if idx >= node_to_chunk.len() {
        node_to_chunk.resize(idx + 1, ChunkIdx::NONE);
    }
    let existing = node_to_chunk[idx];
    if existing.is_some() {
        let meta = &mut chunks[existing.index()];
        if meta.node_id == id {
            meta.parent_chunk = parent_chunk;
            return (existing, false);
        }
        // ABA recycled index: retire old generation's ops and reset property slot.
        arenas.retire_chunk_ops(meta);
        *meta = NodeChunkMeta {
            node_id: id,
            parent_chunk,
            ..NodeChunkMeta::default()
        };
        props.reset_slot(existing);
        return (existing, true);
    }
    let cidx = if let Some(reused) = free_chunks.pop() {
        chunks[reused.index()] = NodeChunkMeta {
            node_id: id,
            parent_chunk,
            ..NodeChunkMeta::default()
        };
        props.reset_slot(reused);
        reused
    } else {
        props.push_slot(
            TransformNode::default(),
            ClipNode::default(),
            EffectNode::default(),
        );
        let cidx = ChunkIdx(chunks.len() as u32);
        chunks.push(NodeChunkMeta {
            node_id: id,
            parent_chunk,
            ..NodeChunkMeta::default()
        });
        cidx
    };
    node_to_chunk[idx] = cidx;
    (cidx, true)
}

/// A node's resolved `border_shape`, moved into the shape arena on first use and then shared by
/// every shadow/fill/border/outline op of that node (one arena slot per node sync).
pub(crate) enum NodeShape {
    Pending(BoxShape),
    Stored(u32),
}

impl NodeShape {
    #[inline]
    pub(crate) fn idx(&mut self, arenas: &mut ChunkArenas) -> u32 {
        match self {
            Self::Stored(idx) => *idx,
            Self::Pending(shape) => {
                let idx = arenas.push_shape(core::mem::replace(shape, BoxShape::None));
                *self = Self::Stored(idx);
                idx
            }
        }
    }
}

/// Emits one box shadow op (`DrawShapeShadow` when `border_shape` is active, else `DrawShadow`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_shadow_op(
    arenas: &mut ChunkArenas,
    border_shape: Option<&mut NodeShape>,
    sh: BoxShadow,
    radius: f32,
    border_width: f32,
    inset: bool,
    corner_curve: CornerCurve,
) {
    if let Some(shape) = border_shape {
        let shape_idx = shape.idx(arenas);
        arenas.ops.push(LocalPaintOp::DrawShapeShadow {
            shape_idx,
            offset_x: sh.offset_x,
            offset_y: sh.offset_y,
            blur_radius: sh.blur_radius,
            spread_radius: sh.spread_radius,
            color: ColorRgba::from(sh.color),
            border_width,
            inset,
        });
    } else {
        arenas.ops.push(LocalPaintOp::DrawShadow {
            radius,
            offset_x: sh.offset_x,
            offset_y: sh.offset_y,
            blur_radius: sh.blur_radius,
            spread_radius: sh.spread_radius,
            color: ColorRgba::from(sh.color),
            border_width,
            inset,
            corner_curve,
        });
    }
}

/// Emits uniform, per-side, flat-clipped, or accent edge-stripe border paint ops
/// (`StrokeBoxBorders`, `StrokeShape`, or `StrokeRoundedRect`). Returns the shared `borders_idx`
/// arena slot if `resolved` was pushed.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_border_op(
    arenas: &mut ChunkArenas,
    border_shape: Option<&mut NodeShape>,
    local_rect: LayoutRect,
    radius: f32,
    corner_curve: CornerCurve,
    style: &VisualSnapshot,
    resolved: Option<&ResolvedBoxBorders>,
    shared_borders_idx: &mut Option<u32>,
) {
    if let Some(rb) = resolved {
        if !rb.has_visible_border() && !rb.has_visible_stripe() {
            return;
        }
        let s0 = rb.sides[0];
        let uniform = !rb.has_visible_stripe()
            && !rb.has_any_flat_clipped_side()
            && rb.dash.is_none()
            && rb.is_uniform_border();
        if uniform {
            if s0.width > 0.0 && s0.color.a() > 0 && s0.style != BorderStyle::None {
                let col = ColorRgba::from(s0.color);
                if let Some(shape) = border_shape {
                    let shape_idx = shape.idx(arenas);
                    arenas.ops.push(LocalPaintOp::StrokeShape {
                        local_rect,
                        shape_idx,
                        width: s0.width,
                        inset_px: 0.0,
                        color: col,
                        border_style: s0.style,
                    });
                } else {
                    arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
                        local_rect,
                        radius,
                        width: s0.width,
                        color: col,
                        corner_curve,
                        border_style: s0.style,
                    });
                }
            }
            return;
        }
        let borders_idx = *shared_borders_idx.get_or_insert_with(|| arenas.push_box_borders(*rb));
        let shape_idx = border_shape.map_or(u32::MAX, |s| s.idx(arenas));
        arenas.ops.push(LocalPaintOp::StrokeBoxBorders {
            local_rect,
            radius,
            borders_idx,
            shape_idx,
            corner_curve,
        });
        return;
    }
    if style.border_width > 0.0
        && style.border_color.a > 0
        && style.border_style != BorderStyle::None
    {
        if let Some(shape) = border_shape {
            let shape_idx = shape.idx(arenas);
            arenas.ops.push(LocalPaintOp::StrokeShape {
                local_rect,
                shape_idx,
                width: style.border_width,
                inset_px: 0.0,
                color: style.border_color,
                border_style: style.border_style,
            });
        } else {
            arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: style.border_width,
                color: style.border_color,
                corner_curve,
                border_style: style.border_style,
            });
        }
    }
}

/// Emits the trailing post-children decoupled focus ring op, returning `true` if emitted.
#[inline]
pub(crate) fn push_ring_op(
    arenas: &mut ChunkArenas,
    border_shape: Option<&mut NodeShape>,
    local_rect: LayoutRect,
    radius: f32,
    corner_curve: CornerCurve,
    resolved: Option<&ResolvedBoxBorders>,
    shared_borders_idx: &mut Option<u32>,
) -> bool {
    let Some(rb) = resolved else {
        return false;
    };
    if !rb.ring.is_some_and(|r| r.width > 0.0 && r.color.a() > 0) {
        return false;
    }
    let borders_idx = *shared_borders_idx.get_or_insert_with(|| arenas.push_box_borders(*rb));
    let shape_idx = border_shape.map_or(u32::MAX, |s| s.idx(arenas));
    arenas.ops.push(LocalPaintOp::DrawFocusRing {
        local_rect,
        radius,
        borders_idx,
        shape_idx,
        corner_curve,
    });
    true
}

/// Emits the trailing post-children CSS outline op (`StrokeShape` when `border_shape` is active,
/// else `StrokeRoundedRect`), returning `true` when an outline op was emitted.
#[inline]
pub(crate) fn push_outline_op(
    arenas: &mut ChunkArenas,
    border_shape: Option<&mut NodeShape>,
    local_rect: LayoutRect,
    radius: f32,
    corner_curve: CornerCurve,
    style: &VisualSnapshot,
) -> bool {
    if style.outline_color.a == 0 || style.outline_style == BorderStyle::None {
        return false;
    }
    if let Some(shape) = border_shape {
        if !style.outline_width.is_finite()
            || style.outline_width <= 0.0
            || local_rect.width <= 0.0
            || local_rect.height <= 0.0
        {
            return false;
        }
        let off = if style.outline_offset.is_finite() { style.outline_offset } else { 0.0 };
        let inset_px = -(off + style.outline_width);
        let mid_inset = -(off + 0.5 * style.outline_width);
        let ow = local_rect.width - 2.0 * inset_px;
        let oh = local_rect.height - 2.0 * inset_px;
        let sw = local_rect.width - 2.0 * mid_inset;
        let sh = local_rect.height - 2.0 * mid_inset;
        if !inset_px.is_finite() || ow <= 0.0 || oh <= 0.0 || sw <= 0.0 || sh <= 0.0 {
            return false;
        }
        let shape_idx = shape.idx(arenas);
        arenas.ops.push(LocalPaintOp::StrokeShape {
            local_rect,
            shape_idx,
            width: style.outline_width,
            inset_px,
            color: style.outline_color,
            border_style: style.outline_style,
        });
        return true;
    }
    if let Some(ob) = OutlineOuterBox::compute(
        local_rect.x,
        local_rect.y,
        local_rect.width,
        local_rect.height,
        radius,
        style.outline_width,
        style.outline_offset,
    ) {
        arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
            local_rect: LayoutRect {
                x: ob.x,
                y: ob.y,
                width: ob.width,
                height: ob.height,
            },
            radius: ob.outer_radius,
            width: ob.stroke_width,
            color: style.outline_color,
            corner_curve: if ob.outer_radius > 0.0 {
                corner_curve
            } else {
                CornerCurve::Circular
            },
            border_style: style.outline_style,
        });
        return true;
    }
    false
}
