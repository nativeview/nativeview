//! Generation-checked chunk allocation helpers for [`super::emit`] and [`super::sync`].

use nativeview_store::NodeId;

use crate::retained::chunks::{ChunkArenas, NodeChunkMeta};
use crate::retained::property_tree::{ChunkIdx, ClipNode, EffectNode, PropertyTrees, TransformNode};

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
