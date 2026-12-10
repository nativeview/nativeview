//! Publish-time `OVERRIDE_TOP_LAYER_PROMOTE` shadow: promotes live nodes into the published top
//! layer (`top_layer_states` fact = `NV_TOP_LAYER_STATE_HOISTED` plus one trailing
//! `NvSceneView::overlays` entry each) without reparenting them, touching `NodeStore`, or running
//! layout, so every native host lifts the node above ancestor clips and siblings through its
//! existing top-layer path and restores it on settle.
//!
//! - **Zero-cost fast path**: no promotion this frame and none on the previous one is one branch
//!   that publishes the scene's own column.
//! - **Zero allocations once warm**: the shadow column and both promoted lists are grow-only.
//! - **Exact dirtying**: a node entering or leaving promotion joins `dirty` together with its
//!   box parent (hosts relink it between its parent and the top layer); a promoted node whose
//!   top-layer box moved joins `moved`.

use nativeview_abi::{
    NodeId, NvOverlayFlags, NvOverlayItem, NvOverlayLayer, NV_BOX_KIND_BOX, NV_BOX_KIND_NONE,
    NV_TOP_LAYER_STATE_HOISTED,
};
use nativeview_engine::ScenePublishOverrides;
use nativeview_layout::{DynLayoutEngine, LaidOutScene, MAX_TREE_DEPTH};
use nativeview_store::NodeStore;
use nativeview_tables::tables::TopLayerState;

use super::PublishOverrideBuffers;
use crate::delta::SceneDelta;
use crate::scene_facts::column_bytes;

/// One promoted node and the bit pattern of its published top-layer box.
type Promoted = (NodeId, [u32; 4]);

/// Reusable grow-only shadow of the `top_layer_states` fact for promoted nodes.
#[derive(Default)]
pub(crate) struct TopLayerShadow {
    /// `true` while `states` (not the scene's column) is the published fact.
    active: bool,
    states: Vec<u8>,
    /// This frame's promoted nodes in hook order (last = topmost), and the previous frame's.
    cur: Vec<Promoted>,
    prev: Vec<Promoted>,
}

/// `true` when `id` paints a box this frame: its own kind is `BOX`, it was laid out, and no
/// ancestor is `display: none` or a closed overlay (O(depth), zero allocations).
fn paints_box(store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>, kinds: &[u8], id: NodeId) -> bool {
    if kinds.get(id.index()).copied() != Some(NV_BOX_KIND_BOX) || scene.layout_of(id).is_none() {
        return false;
    }
    let mut cur = store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(a) = cur else {
            return true;
        };
        if kinds.get(a.index()).copied() == Some(NV_BOX_KIND_NONE)
            || scene.top_layer().state(a) == TopLayerState::Hidden
        {
            return false;
        }
        cur = store.parent(a).filter(|&p| p != a);
    }
    false
}

impl TopLayerShadow {
    /// Forgets the previous frame (scene epoch reset or store replacement).
    pub(crate) fn reset(&mut self) {
        self.active = false;
        self.cur.clear();
        self.prev.clear();
    }

    /// The published `top_layer_states` column: the shadow while a promotion is active, else the
    /// scene's own column (zero-copy).
    #[inline]
    pub(crate) fn states<'a>(&'a self, scene: &'a LaidOutScene<DynLayoutEngine>) -> &'a [u8] {
        if self.active {
            &self.states
        } else {
            column_bytes(scene.top_layer().states())
        }
    }

    /// Applies this frame's promotions: shadows the fact column, appends one `NvOverlayItem` per
    /// promoted node to `overlays` (after every open overlay, in hook order), and dirties nodes
    /// whose promotion or top-layer box changed.
    pub(crate) fn apply(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        buffers: &PublishOverrideBuffers,
        delta: &mut SceneDelta,
        overlays: &mut Vec<NvOverlayItem>,
    ) {
        self.cur.clear();
        if self.prev.is_empty() && !overrides.has_top_layer_promotions() {
            self.active = false;
            return;
        }
        let top_layer = scene.top_layer();
        for entry in &overrides.entries {
            let id = entry.node;
            if !entry.has_top_layer_promote()
                || id == NodeId::ROOT
                || !store.is_live(id)
                || store.is_inline(id)
                || top_layer.state(id) != TopLayerState::None
                || self.cur.iter().any(|&(p, _)| p == id)
                || !paints_box(store, scene, &delta.box_kinds, id)
            {
                continue;
            }
            let Some(r) = scene.visual_rect_of_with_overrides(
                store,
                id,
                |_, _| None,
                |n, base| buffers.resolve_rect(n, base),
            ) else {
                continue;
            };
            overlays.push(NvOverlayItem {
                node_id: id,
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
                flags: NvOverlayFlags::NONE,
                layer: NvOverlayLayer::POPOVER,
                _pad: 0,
                backdrop_color: 0,
                anchor_node_id: NodeId::NULL,
            });
            let bits = [r.x.to_bits(), r.y.to_bits(), r.width.to_bits(), r.height.to_bits()];
            self.cur.push((id, bits));
        }

        self.active = !self.cur.is_empty();
        if self.active {
            self.states.clear();
            self.states.extend_from_slice(column_bytes(top_layer.states()));
            for &(id, _) in &self.cur {
                self.states[id.index()] = NV_TOP_LAYER_STATE_HOISTED;
            }
        }

        // A promotion flip relinks the node between its box parent and the top layer.
        let relink = |delta: &mut SceneDelta, id: NodeId| {
            delta.mark_dirty_node(store, id);
            if let Some(parent) = store.parent(id) {
                delta.mark_dirty_node(store, parent);
            }
        };
        for &(id, bits) in &self.cur {
            match self.prev.iter().find(|&&(p, _)| p == id) {
                None => relink(delta, id),
                Some(&(_, prev_bits)) if prev_bits != bits => delta.mark_moved_node(store, id),
                Some(_) => {}
            }
        }
        for &(id, _) in &self.prev {
            if !self.cur.iter().any(|&(p, _)| p == id) {
                relink(delta, id);
            }
        }
        core::mem::swap(&mut self.cur, &mut self.prev);
    }
}
