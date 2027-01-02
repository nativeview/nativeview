//! Publish-time `OVERRIDE_TOP_LAYER_PROMOTE` shadow: promotes live nodes into the published top
//! layer (`top_layer_states` fact = `NV_TOP_LAYER_STATE_HOISTED` plus one trailing
//! `NvSceneView::overlays` entry each) without reparenting them, touching `NodeStore`, or running
//! layout, so every native host lifts the node above ancestor clips and siblings through its
//! existing top-layer path and restores it on settle.
//!
//! - **Zero-cost fast path**: no promotion this frame and none on the previous one is one branch
//!   that publishes the scene's own column.
//! - **O(promoted) steady state**: the shadow column is copied from the scene's only when the
//!   scene recomputed its top layer; otherwise only the previously promoted slots are restored
//!   (like `RectShadow`), so a 120 Hz flight never copies `O(node_capacity)` bytes.
//! - **Zero allocations once warm**: the shadow column and both promoted lists are grow-only.
//! - **Paint-order parity**: promotions publish in document order, matching `CompositorScene`'s
//!   tree walk, so overlapping simultaneous flights stack identically on Skia and native hosts.
//! - **Exact dirtying**: a node entering or leaving promotion joins `dirty` together with its
//!   box parent (hosts relink it between its parent and the top layer); a promoted node whose
//!   top-layer box moved joins `moved`.

use nativeview_abi::{
    NodeId, NvOverlayFlags, NvOverlayItem, NvOverlayLayer, box_kind_has_box, NV_BOX_KIND_NONE,
    NV_TOP_LAYER_STATE_HOISTED,
};
use nativeview_engine::{LayoutRect, ScenePublishOverrides};
use nativeview_layout::{is_after_in_tree_order, DynLayoutEngine, LaidOutScene, MAX_TREE_DEPTH};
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
    /// `(store instance, top-layer states epoch)` the shadow column was copied at.
    key: (u64, u64),
    states: Vec<u8>,
    /// This frame's promoted nodes in document order (last = topmost), and the previous frame's.
    cur: Vec<Promoted>,
    prev: Vec<Promoted>,
    /// The published promoted nodes (`prev`'s ids) for hit-testing.
    ids: Vec<NodeId>,
}

/// `true` when `id` paints a box this frame: its own kind has a box, it was laid out, and no
/// ancestor is `display: none` or a closed overlay (O(depth), zero allocations).
fn paints_box(store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>, kinds: &[u8], id: NodeId) -> bool {
    if !kinds.get(id.index()).copied().is_some_and(box_kind_has_box) || scene.layout_of(id).is_none() {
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

#[inline]
fn box_bits(r: LayoutRect) -> [u32; 4] {
    [r.x.to_bits(), r.y.to_bits(), r.width.to_bits(), r.height.to_bits()]
}

impl TopLayerShadow {
    /// Forgets the previous frame (scene epoch reset or store replacement).
    pub(crate) fn reset(&mut self) {
        self.active = false;
        self.key = (0, 0);
        self.cur.clear();
        self.prev.clear();
        self.ids.clear();
    }

    /// `true` while at least one node is published as promoted: the next publish must run even
    /// when no hook reports overrides, so the shadow restores the scene's own column.
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// The published promoted nodes, back to front (document order).
    #[inline]
    pub(crate) fn promoted(&self) -> &[NodeId] {
        &self.ids
    }

    /// The published viewport-space top-layer box of promoted `id`.
    #[inline]
    pub(crate) fn promoted_box(&self, id: NodeId) -> Option<LayoutRect> {
        let &(_, [x, y, w, h]) = self.prev.iter().find(|&&(p, _)| p == id)?;
        Some(LayoutRect {
            x: f32::from_bits(x),
            y: f32::from_bits(y),
            width: f32::from_bits(w),
            height: f32::from_bits(h),
        })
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
    /// promoted node to `overlays` (after every open overlay, in document order), and dirties
    /// nodes whose promotion or top-layer box changed.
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
            // Its own `OVERRIDE_RECT` is viewport-space; otherwise its layout box where it painted.
            let own = overrides.resolve_rect(id, None);
            if let Some(r) = scene.promoted_box(store, id, own, |n, base| buffers.resolve_rect(n, base)) {
                self.cur.push((id, box_bits(r)));
            }
        }
        // Insertion sort into document order: `k` promotions are a handful, zero allocations.
        for i in 1..self.cur.len() {
            let mut j = i;
            while j > 0 && is_after_in_tree_order(store, self.cur[j - 1].0, self.cur[j].0) {
                self.cur.swap(j - 1, j);
                j -= 1;
            }
        }
        overlays.extend(self.cur.iter().map(|&(id, [x, y, w, h])| NvOverlayItem {
            node_id: id,
            x: f32::from_bits(x),
            y: f32::from_bits(y),
            width: f32::from_bits(w),
            height: f32::from_bits(h),
            flags: NvOverlayFlags::NONE,
            layer: NvOverlayLayer::POPOVER,
            placement: 0,
            backdrop_color: 0,
            anchor_node_id: NodeId::NULL,
        }));

        self.shadow_states(store, scene);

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
        self.ids.clear();
        self.ids.extend(self.prev.iter().map(|&(id, _)| id));
    }

    /// Points the shadow column at this frame's promotions: an O(promoted) restore of the
    /// previous frame's slots (`prev`, not yet swapped) while the scene's top layer is unchanged,
    /// else a full copy of the scene's column (only once it recomputed, and only when needed).
    fn shadow_states(&mut self, store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>) {
        self.active = !self.cur.is_empty();
        let column = column_bytes(scene.top_layer().states());
        let key = (store.instance_id(), scene.top_layer().states_epoch());
        if self.key == key && key.0 != 0 && self.states.len() == column.len() {
            for &(id, _) in &self.prev {
                if let (Some(dst), Some(&src)) = (self.states.get_mut(id.index()), column.get(id.index())) {
                    *dst = src;
                }
            }
        } else if self.active {
            self.states.clear();
            self.states.extend_from_slice(column);
            self.key = key;
        } else {
            // Stale and unused: the next promotion copies afresh.
            self.key = (0, 0);
        }
        for &(id, _) in &self.cur {
            if let Some(dst) = self.states.get_mut(id.index()) {
                *dst = NV_TOP_LAYER_STATE_HOISTED;
            }
        }
    }
}
