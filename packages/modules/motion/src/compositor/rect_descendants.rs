//! Lockstep descendant rect translation for gliding anchored nodes on flat compositor scenes
//! (Skia/TUI), where each node's `LayoutRect` is in absolute coordinates rather than parent-relative.

use nativeview_abi::hash::{HashMap, HashSet};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    is_closed_overlay, Display, Layout, Overlay, Position, Responsive, Transform,
};

use crate::DeclarativeMotionTickHook;

#[inline]
fn has_non_identity_transform(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Transform>(id).is_some_and(|t| {
        t.translate_x() != 0.0
            || t.translate_y() != 0.0
            || t.scale_x() != 1.0
            || t.scale_y() != 1.0
            || t.rotate_deg() != 0.0
    })
}

/// Cached descendant translations and `rect_dirty` queue for active anchored rect glides.
#[derive(Debug, Clone, Default)]
pub(super) struct RectDescendants {
    gliders: HashMap<NodeId, Vec<(NodeId, LayoutRect)>>,
    overrides: HashMap<NodeId, LayoutRect>,
    pending_dirty: Vec<NodeId>,
    dfs_stack: Vec<(NodeId, bool)>,
    active_set: HashSet<NodeId>,
    stale_scratch: Vec<NodeId>,
    settled_scratch: Vec<NodeId>,
    descs_scratch: Vec<(NodeId, LayoutRect)>,
}

impl RectDescendants {
    #[inline]
    pub(super) fn resolve(&self, node: NodeId) -> Option<LayoutRect> {
        self.overrides.get(&node).copied()
    }

    pub(super) fn take_dirty(&mut self, out: &mut Vec<NodeId>) {
        for id in self.pending_dirty.drain(..) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }

    pub(super) fn clear_glider(&mut self, id: NodeId) {
        if let Some(descs) = self.gliders.remove(&id) {
            self.pending_dirty.push(id);
            for (desc, _) in descs {
                if self.overrides.remove(&desc).is_some() {
                    self.pending_dirty.push(desc);
                }
            }
        }
    }

    fn write_shifted(&mut self, id: NodeId, (dx, dy): (f32, f32), descs: &[(NodeId, LayoutRect)]) {
        self.pending_dirty.push(id);
        for &(desc, base) in descs {
            self.overrides.insert(
                desc,
                LayoutRect { x: base.x + dx, y: base.y + dy, width: base.width, height: base.height },
            );
            self.pending_dirty.push(desc);
        }
    }

    pub(super) fn snap_all(&mut self) {
        let mut stale = core::mem::take(&mut self.stale_scratch);
        stale.clear();
        stale.extend(self.gliders.keys().copied());
        for id in stale.drain(..) {
            self.clear_glider(id);
        }
        self.stale_scratch = stale;
    }

    pub(super) fn retain_live(&mut self, store: &NodeStore) {
        let mut stale = core::mem::take(&mut self.stale_scratch);
        stale.clear();
        stale.extend(self.gliders.keys().copied().filter(|&id| !store.is_live(id)));
        for id in stale.drain(..) {
            self.clear_glider(id);
        }
        self.stale_scratch = stale;
    }

    pub(super) fn on_step(&mut self, id: NodeId, moved: bool, settled: bool, delta: Option<(f32, f32)>) {
        if settled {
            if self.gliders.contains_key(&id) {
                self.clear_glider(id);
            } else {
                self.pending_dirty.push(id);
            }
            return;
        }
        if moved {
            self.pending_dirty.push(id);
            if let (Some((dx, dy)), Some(descs)) = (delta, self.gliders.get(&id)) {
                for &(desc, base) in descs {
                    self.overrides.insert(
                        desc,
                        LayoutRect { x: base.x + dx, y: base.y + dy, width: base.width, height: base.height },
                    );
                    self.pending_dirty.push(desc);
                }
            }
        }
    }

    pub(super) fn sync_after_layout(
        &mut self,
        hook: &DeclarativeMotionTickHook,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
    ) {
        self.active_set.clear();
        let mut active_gliders = core::mem::take(&mut self.stale_scratch);
        active_gliders.clear();
        hook.for_each_active_rect_glider(|id| {
            self.active_set.insert(id);
            active_gliders.push(id);
        });

        let mut settled = core::mem::take(&mut self.settled_scratch);
        settled.clear();
        settled.extend(self.gliders.keys().copied().filter(|id| !self.active_set.contains(id)));
        for id in settled.drain(..) {
            self.clear_glider(id);
        }
        self.settled_scratch = settled;
        if active_gliders.is_empty() {
            self.stale_scratch = active_gliders;
            return;
        }

        let mut dfs = core::mem::take(&mut self.dfs_stack);
        for &id in &active_gliders {
            let mut old_descs = self.gliders.remove(&id).unwrap_or_default();
            let mut new_descs = core::mem::take(&mut self.descs_scratch);
            Self::collect_descendants(&mut dfs, store, id, layout_of, &self.active_set, &mut new_descs);
            for &(old_d, _) in &old_descs {
                if !new_descs.iter().any(|&(d, _)| d == old_d) && self.overrides.remove(&old_d).is_some() {
                    self.pending_dirty.push(old_d);
                }
            }
            if let Some(delta) = hook.active_rect_delta(id) {
                self.write_shifted(id, delta, &new_descs);
            }
            self.gliders.insert(id, new_descs);
            old_descs.clear();
            self.descs_scratch = old_descs;
        }
        self.dfs_stack = dfs;
        self.stale_scratch = active_gliders;
    }

    fn collect_descendants(
        dfs: &mut Vec<(NodeId, bool)>,
        store: &NodeStore,
        root: NodeId,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        active_gliders: &HashSet<NodeId>,
        out: &mut Vec<(NodeId, LayoutRect)>,
    ) {
        out.clear();
        dfs.clear();
        let root_has_tf = has_non_identity_transform(store, root);
        for &c in store.children(root).iter().rev() {
            dfs.push((c, root_has_tf));
        }
        while let Some((nid, ancestor_tf)) = dfs.pop() {
            if !store.is_live(nid)
                || store.is_inline(nid)
                || store.has::<Overlay>(nid)
                || is_closed_overlay(store, nid)
                || active_gliders.contains(&nid)
            {
                continue;
            }
            let layout = store.try_row::<Layout>(nid);
            let disp = layout.as_ref().map_or(Display::Flex, |l| l.display());
            if disp == Display::None {
                continue;
            }
            let pos = layout.as_ref().map_or(Position::Relative, |l| l.position());
            let fixed_independent = pos == Position::Fixed && !ancestor_tf;
            let anchored_independent = store.try_row::<Responsive>(nid).is_some_and(|r| r.has_anchor_target());
            if fixed_independent || anchored_independent {
                continue;
            }
            if disp != Display::Contents && let Some(r) = layout_of(nid) && r.is_finite() {
                out.push((nid, r));
            }
            let next_tf = ancestor_tf || has_non_identity_transform(store, nid);
            for &c in store.children(nid).iter().rev() {
                dfs.push((c, next_tf));
            }
        }
    }
}
