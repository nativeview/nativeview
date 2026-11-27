//! Local-space `TextInput` emission and chunk-allocation/z-order helpers for [`super::emit`].

use nve_abi::ColorRgba;
use nve_components::tables::{TextInput, Visual};
use nve_engine::{LayoutRect, StoreLayoutEngine};
use nve_store::{NodeId as StoreNodeId, NodeStore};

use super::chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, CHUNK_DISPLAY_NONE, CHUNK_HAS_Z_ORDER};
use super::emit::SceneSyncEnv;
use super::property_tree::{ChunkIdx, ClipNode, EffectNode, PropertyTrees, TransformNode};
use crate::text::TextAlign;
use crate::text_grapheme::{clamp_grapheme_boundary, grapheme_count};
use crate::text_input::{
    compute_text_input_inner_rect, compute_text_input_scroll_x, is_secure_node,
    measure_caret_advance, raw_text_input_value, selection_rects_for_range,
};
use crate::{FOCUS_RING_COLOR, FOCUS_SELECTION_COLOR, IME_PREEDIT_UNDERLINE_COLOR};

const CARET_WIDTH: f32 = 2.0;

impl<L: StoreLayoutEngine> SceneSyncEnv<'_, L> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_text_input_local_ops(
        &self,
        id: StoreNodeId,
        local_rect: LayoutRect,
        radius: f32,
        text_color: ColorRgba,
        font_size: f32,
        font_weight: u16,
        arenas: &mut ChunkArenas,
    ) {
        let is_focused = self.focus.focused_node == Some(id.raw());
        let fs = if font_size > 0.0 { font_size } else { 14.0 };
        let text_rect = compute_text_input_inner_rect(self.store, id, local_rect, fs);
        let is_secure = is_secure_node(self.store, id);

        let committed = if is_focused {
            self.focus
                .uncontrolled_value
                .as_deref()
                .unwrap_or_else(|| raw_text_input_value(self.store, id))
        } else {
            raw_text_input_value(self.store, id)
        };
        let preedit = if is_focused {
            self.focus.ime_preedit.as_deref().filter(|p| !p.is_empty())
        } else {
            None
        };

        if is_focused {
            arenas.ops.push(LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: 2.0,
                color: FOCUS_RING_COLOR,
            });
        }

        let placeholder = self
            .store
            .try_row::<TextInput>(id)
            .map(|t| t.placeholder())
            .unwrap_or("");
        let placeholder_color = ColorRgba::rgba(148, 163, 184, 180);

        let caret_byte = clamp_grapheme_boundary(committed, self.focus.caret_byte_index);
        let scroll_x = if is_focused {
            compute_text_input_scroll_x(
                self.text_engine,
                committed,
                caret_byte,
                fs,
                font_weight,
                is_secure,
                text_rect.width,
            )
        } else {
            0.0
        };

        arenas.ops.push(LocalPaintOp::PushLocalClip {
            local_rect: text_rect,
            radius: 0.0,
        });

        if is_focused
            && preedit.is_none()
            && let Some((sel_start, sel_end)) = self.focus.selection_range()
        {
            for sel_rect in selection_rects_for_range(
                self.text_engine,
                committed,
                sel_start,
                sel_end,
                fs,
                font_weight,
                is_secure,
                text_rect,
                scroll_x,
            ) {
                arenas.ops.push(LocalPaintOp::FillRoundedRect {
                    local_rect: sel_rect,
                    radius: 2.0,
                    color: FOCUS_SELECTION_COLOR,
                });
            }
        }

        if committed.is_empty() && preedit.is_none() {
            if !placeholder.is_empty() {
                let (str_off, str_len) = arenas.push_str(placeholder);
                arenas.ops.push(LocalPaintOp::DrawText {
                    local_rect: text_rect,
                    str_off,
                    str_len,
                    font_size: fs,
                    font_weight,
                    text_align: TextAlign::Left,
                    color: placeholder_color,
                });
            }
        } else {
            let (str_off, str_len) = if is_secure {
                let mut s = "•".repeat(grapheme_count(committed));
                if let Some(p) = preedit {
                    s.push_str(p);
                }
                arenas.push_str(&s)
            } else if let Some(p) = preedit {
                let off = arenas.str_arena.len() as u32;
                arenas.str_arena.push_str(&committed[..caret_byte]);
                arenas.str_arena.push_str(p);
                arenas.str_arena.push_str(&committed[caret_byte..]);
                (off, (committed.len() + p.len()) as u32)
            } else {
                arenas.push_str(committed)
            };
            arenas.ops.push(LocalPaintOp::DrawText {
                local_rect: LayoutRect {
                    x: text_rect.x - scroll_x,
                    y: text_rect.y,
                    width: text_rect.width + scroll_x,
                    height: text_rect.height,
                },
                str_off,
                str_len,
                font_size: fs,
                font_weight,
                text_align: TextAlign::Left,
                color: text_color,
            });

            if let Some(p) = preedit {
                let x0 =
                    measure_caret_advance(self.text_engine, committed, caret_byte, fs, font_weight);
                let mut combined = String::with_capacity(committed.len() + p.len());
                combined.push_str(&committed[..caret_byte]);
                combined.push_str(p);
                let x1 = measure_caret_advance(
                    self.text_engine,
                    &combined,
                    combined.len(),
                    fs,
                    font_weight,
                );
                let underline_w = (x1 - x0).max(4.0);
                arenas.ops.push(LocalPaintOp::FillRoundedRect {
                    local_rect: LayoutRect {
                        x: text_rect.x + x0 - scroll_x,
                        y: text_rect.y + (fs * 1.25).min(text_rect.height - 2.0),
                        width: underline_w,
                        height: 2.0,
                    },
                    radius: 0.0,
                    color: IME_PREEDIT_UNDERLINE_COLOR,
                });
            }
        }

        if is_focused {
            let has_preedit = preedit.is_some();
            let (caret_x, width) = if is_secure {
                let bullets = "•".repeat(grapheme_count(committed));
                let before = "•".repeat(grapheme_count(&committed[..caret_byte]));
                (
                    measure_caret_advance(self.text_engine, &bullets, before.len(), fs, font_weight),
                    CARET_WIDTH,
                )
            } else if let Some(pre) = preedit {
                let mut combined = String::with_capacity(committed.len() + pre.len());
                combined.push_str(&committed[..caret_byte]);
                combined.push_str(pre);
                combined.push_str(&committed[caret_byte..]);
                let start_x =
                    measure_caret_advance(self.text_engine, &combined, caret_byte, fs, font_weight);
                let end_x = measure_caret_advance(
                    self.text_engine,
                    &combined,
                    caret_byte + pre.len(),
                    fs,
                    font_weight,
                );
                (start_x.min(end_x), (end_x - start_x).abs().max(CARET_WIDTH))
            } else {
                (
                    measure_caret_advance(self.text_engine, committed, caret_byte, fs, font_weight),
                    CARET_WIDTH,
                )
            };
            let raw_x =
                (text_rect.x + caret_x - scroll_x).clamp(text_rect.x, text_rect.x + text_rect.width);
            let raw_h = (fs * 1.35).min(text_rect.height);
            let caret_local = LayoutRect {
                x: raw_x,
                y: text_rect.y,
                width,
                height: raw_h,
            };
            if has_preedit {
                arenas.ops.push(LocalPaintOp::FillRoundedRect {
                    local_rect: caret_local,
                    radius: 0.0,
                    color: FOCUS_RING_COLOR,
                });
            } else {
                arenas.ops.push(LocalPaintOp::FillSnappedRect {
                    local_rect: caret_local,
                    min_local_x: text_rect.x,
                    max_local_x: text_rect.x + text_rect.width,
                    color: FOCUS_RING_COLOR,
                });
            }
        }

        arenas.ops.push(LocalPaintOp::PopLocalClip);
    }
}

/// Rebuilds the z-sorted `ordered_children` span for `parent_idx` from `store.children(parent_id)`.
pub(crate) fn rebuild_ordered_children_for(
    store: &NodeStore,
    parent_id: StoreNodeId,
    parent_idx: ChunkIdx,
    node_to_chunk: &[ChunkIdx],
    chunks: &mut [NodeChunkMeta],
    arenas: &mut ChunkArenas,
    sort_scratch: &mut Vec<StoreNodeId>,
) {
    let mut parent_meta = chunks[parent_idx.index()];
    arenas.retire_children_span(&mut parent_meta);
    parent_meta.flags &= !CHUNK_HAS_Z_ORDER;

    let raw_children = store.children(parent_id);
    if !raw_children.is_empty() {
        let has_z = raw_children.len() > 1
            && raw_children
                .iter()
                .any(|&cid| store.try_row::<Visual>(cid).is_some_and(|v| v.z_index() != 0));
        let start = arenas.ordered_children.len() as u32;
        if has_z {
            parent_meta.flags |= CHUNK_HAS_Z_ORDER;
            let scratch_start = sort_scratch.len();
            sort_scratch.extend_from_slice(raw_children);
            sort_scratch[scratch_start..]
                .sort_by_key(|&cid| store.try_row::<Visual>(cid).map_or(0, |v| v.z_index()));
            for &cid in &sort_scratch[scratch_start..] {
                if let Some(&cidx) = node_to_chunk.get(cid.index())
                    && cidx.is_some()
                    && chunks[cidx.index()].is_live()
                    && !chunks[cidx.index()].is_display_none()
                {
                    arenas.ordered_children.push(cidx);
                }
            }
            sort_scratch.truncate(scratch_start);
        } else {
            for &cid in raw_children {
                if let Some(&cidx) = node_to_chunk.get(cid.index())
                    && cidx.is_some()
                    && chunks[cidx.index()].is_live()
                    && !chunks[cidx.index()].is_display_none()
                {
                    arenas.ordered_children.push(cidx);
                }
            }
        }
        let len = (arenas.ordered_children.len() as u32) - start;
        parent_meta.children_start = start;
        parent_meta.children_len = len;
    }
    chunks[parent_idx.index()] = parent_meta;
}

/// Ensures `node_to_chunk` is sized for `id` and returns or allocates a live [`ChunkIdx`].
pub(crate) fn get_or_alloc_chunk(
    id: StoreNodeId,
    parent_chunk: ChunkIdx,
    node_to_chunk: &mut Vec<ChunkIdx>,
    chunks: &mut Vec<NodeChunkMeta>,
    free_chunks: &mut Vec<ChunkIdx>,
    props: &mut PropertyTrees,
) -> (ChunkIdx, bool) {
    let idx = id.index();
    if idx >= node_to_chunk.len() {
        node_to_chunk.resize(idx + 1, ChunkIdx::NONE);
    }
    let existing = node_to_chunk[idx];
    if existing.is_some() {
        let meta = &mut chunks[existing.index()];
        meta.node_id = id;
        meta.parent_chunk = parent_chunk;
        meta.flags &= !CHUNK_DISPLAY_NONE;
        return (existing, false);
    }
    let cidx = if let Some(reused) = free_chunks.pop() {
        let meta = &mut chunks[reused.index()];
        let tid = meta.transform_id;
        let cid = meta.clip_id;
        let eid = meta.effect_id;
        *meta = NodeChunkMeta {
            node_id: id,
            parent_chunk,
            transform_id: tid,
            clip_id: cid,
            effect_id: eid,
            ..NodeChunkMeta::default()
        };
        props.transforms[tid.index()] = TransformNode::default();
        props.clips[cid.index()] = ClipNode::default();
        props.effects[eid.index()] = EffectNode::default();
        reused
    } else {
        let (tid, cid, eid) =
            props.push_slot(TransformNode::default(), ClipNode::default(), EffectNode::default());
        let cidx = ChunkIdx(chunks.len() as u32);
        chunks.push(NodeChunkMeta {
            node_id: id,
            parent_chunk,
            transform_id: tid,
            clip_id: cid,
            effect_id: eid,
            ..NodeChunkMeta::default()
        });
        cidx
    };
    node_to_chunk[idx] = cidx;
    (cidx, true)
}
