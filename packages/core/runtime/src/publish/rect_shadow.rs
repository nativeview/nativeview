//! Zero-allocation publish-time shadow slab for `NvSceneView::rects` overrides (`OVERRIDE_RECT`),
//! allowing `nv.motion` to glide and morph anchored `(x, y, width, height)` boxes across 60/120 Hz
//! frames with zero per-frame layout and exact descendant translation.

use nativeview_abi::{slab_ptr, xxh64_words, NodeId, NvLayoutRect, NV_BOX_KIND_NONE};
use nativeview_engine::{LayoutRect, ScenePublishOverrides};
use nativeview_layout::{DynLayoutEngine, LaidOutScene};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Position, Responsive};

use super::shadow::{advance_epoch, diff_channel};
use crate::delta::SceneDelta;

/// Reusable grow-only shadow storage for `NvSceneView::rects` with O(prev_active) restore.
#[derive(Default)]
pub(super) struct RectShadow {
    active: bool,
    key: (u64, u64),
    rects: Vec<NvLayoutRect>,
    dirty_indices: Vec<usize>,
    desc_stack: Vec<(NodeId, bool)>,
    prev_rects: Vec<(NodeId, u64)>,
    prev_stationary: Vec<(NodeId, NodeId)>,
    cur_stationary: Vec<(NodeId, NodeId)>,
}

#[inline]
fn rect_is_finite(r: NvLayoutRect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
}

#[inline]
fn sanitize_rect(r: NvLayoutRect) -> Option<NvLayoutRect> {
    rect_is_finite(r).then_some(NvLayoutRect {
        x: r.x,
        y: r.y,
        width: r.width.max(0.0),
        height: r.height.max(0.0),
    })
}

#[inline]
fn node_has_transform(
    store: &NodeStore,
    scene: &LaidOutScene<DynLayoutEngine>,
    overrides: &ScenePublishOverrides,
    id: NodeId,
) -> bool {
    let base = scene.effective_transform(store, id);
    overrides
        .resolve_transform(id, base)
        .is_some_and(|tf| !tf.is_identity())
}

#[inline]
fn rect_hash(r: NvLayoutRect) -> u64 {
    let words = [
        r.x.to_bits(),
        r.y.to_bits(),
        r.width.to_bits(),
        r.height.to_bits(),
    ];
    xxh64_words(&words, 0)
}

impl RectShadow {
    #[inline]
    pub(super) fn clear_published(&mut self) {
        self.active = false;
    }

    #[inline]
    pub(super) fn reset_cache(&mut self) {
        self.active = false;
        self.key = (0, 0);
        self.rects.clear();
        self.dirty_indices.clear();
        self.desc_stack.clear();
        self.prev_rects.clear();
        self.prev_stationary.clear();
        self.cur_stationary.clear();
    }

    #[inline]
    pub(super) fn has_prev(&self) -> bool {
        !self.prev_rects.is_empty() || !self.prev_stationary.is_empty()
    }

    #[inline]
    pub(super) fn matches_rects(&self, ptr: *const NvLayoutRect, cap: u32) -> bool {
        self.active && cap as usize == self.rects.len() && ptr == slab_ptr(&self.rects)
    }

    #[inline]
    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    pub(super) fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        if !self.active {
            return base;
        }
        base?;
        let r = self.rects.get(id.index()).copied()?;
        Some(LayoutRect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        })
    }

    fn prepare(&mut self, store: &NodeStore, delta: &SceneDelta) {
        let key = (store.instance_id(), delta.rects_epoch);
        if self.key == key && key.0 != 0 && self.rects.len() == delta.rects.len() {
            for prev_idx in self.dirty_indices.drain(..) {
                if let Some(src) = delta.rects.get(prev_idx).copied()
                    && let Some(dst) = self.rects.get_mut(prev_idx)
                {
                    *dst = src;
                }
            }
        } else {
            self.rects.clear();
            self.rects.extend_from_slice(&delta.rects);
            self.dirty_indices.clear();
            self.key = key;
        }
        self.active = true;
    }

    /// Applies `OVERRIDE_RECT` entries onto the shadow rect slab, translating non-hoisted
    /// descendants of shifted nodes so both absolute-rect hosts (Skia/Dart) and parent-relative
    /// native-view hosts (Apple/Android/GTK/Qt/Windows) move children in lockstep with 0 layout.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        delta: &mut SceneDelta,
        any_active: bool,
        override_stamp: &mut Vec<u32>,
        override_epoch: &mut u32,
        active_scratch: &mut Vec<NodeId>,
        cur_scratch: &mut Vec<(NodeId, u64)>,
        changed_scratch: &mut Vec<NodeId>,
        settled_scratch: &mut Vec<NodeId>,
    ) -> *const NvLayoutRect {
        let raw_rects = slab_ptr(&delta.rects);
        if !any_active
            && self.prev_rects.is_empty()
            && self.prev_stationary.is_empty()
            && overrides.settled_rect.is_empty()
        {
            return raw_rects;
        }

        let cap = delta.rects.len();
        cur_scratch.clear();
        self.cur_stationary.clear();
        if any_active {
            self.prepare(store, delta);
            let epoch = advance_epoch(override_stamp, override_epoch, cap);
            active_scratch.clear();

            for entry in &overrides.entries {
                if !entry.has_rect() || !store.is_live(entry.node) || entry.node.index() >= cap {
                    continue;
                }
                let Some(rect) = sanitize_rect(entry.rect) else {
                    continue;
                };
                let idx = entry.node.index();
                if override_stamp[idx] != epoch {
                    override_stamp[idx] = epoch;
                    self.dirty_indices.push(idx);
                    active_scratch.push(entry.node);
                }
                self.rects[idx] = rect;
            }

            if active_scratch.is_empty() {
                self.active = false;
            } else {
                let top_layer = scene.top_layer();
                let cascade = scene.style_cascade();
                for &id in active_scratch.iter() {
                    let idx = id.index();
                    let final_rect = self.rects[idx];
                    cur_scratch.push((id, rect_hash(final_rect)));
                    let base_rect = delta.rects[idx];
                    let dx = final_rect.x - base_rect.x;
                    let dy = final_rect.y - base_rect.y;
                    if dx.is_finite()
                        && dy.is_finite()
                        && (dx != 0.0 || dy != 0.0)
                        && !store.is_inline_context_root(id)
                    {
                        let root_has_tf = node_has_transform(store, scene, overrides, id);
                        self.desc_stack.clear();
                        for &c in store.children(id) {
                            self.desc_stack.push((c, root_has_tf));
                        }
                        while let Some((desc, has_tf_cb)) = self.desc_stack.pop() {
                            let didx = desc.index();
                            if didx >= cap
                                || !store.is_live(desc)
                                || store.is_inline(desc)
                                || top_layer.is_hoisted(desc)
                                || delta.box_kinds.get(didx).copied() == Some(NV_BOX_KIND_NONE)
                            {
                                continue;
                            }
                            let is_fixed_viewport = !has_tf_cb
                                && cascade.effective_box(store, desc).position == Position::Fixed;
                            let is_anchored = store
                                .try_row::<Responsive>(desc)
                                .is_some_and(|r| r.has_anchor_target());
                            if override_stamp[didx] == epoch || is_fixed_viewport || is_anchored {
                                // Direct non-hoisted child of a shifted parent that did NOT shift
                                // with it: parent-relative native view hosts must re-read its
                                // local offset so it stays stationary.
                                self.cur_stationary.push((desc, id));
                                continue;
                            }
                            self.rects[didx].x += dx;
                            self.rects[didx].y += dy;
                            self.dirty_indices.push(didx);
                            if !store.is_inline_context_root(desc) {
                                let child_tf = has_tf_cb
                                    || node_has_transform(store, scene, overrides, desc);
                                for &c in store.children(desc) {
                                    self.desc_stack.push((c, child_tf));
                                }
                            }
                        }
                    }
                }
            }
        }

        diff_channel(
            store,
            &mut self.prev_rects,
            cur_scratch,
            &overrides.settled_rect,
            changed_scratch,
            settled_scratch,
        );
        for &id in changed_scratch.iter().chain(settled_scratch.iter()) {
            delta.mark_moved_node(store, id);
        }
        for &(desc, root_id) in &self.cur_stationary {
            if changed_scratch.contains(&root_id)
                || !self.prev_stationary.contains(&(desc, root_id))
            {
                delta.mark_moved_node(store, desc);
            }
        }
        for &(desc, root_id) in &self.prev_stationary {
            if settled_scratch.contains(&root_id)
                || !self.cur_stationary.contains(&(desc, root_id))
            {
                delta.mark_moved_node(store, desc);
            }
        }
        self.prev_stationary.clear();
        core::mem::swap(&mut self.prev_stationary, &mut self.cur_stationary);

        if self.active {
            slab_ptr(&self.rects)
        } else {
            raw_rects
        }
    }
}
