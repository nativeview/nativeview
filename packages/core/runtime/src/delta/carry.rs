//! Incremental delta carry for bounded multi-pass layout-feedback relayouts in
//! `SurfaceRuntime`: preserves prior passes' `changed_rects` and paragraph dirty/transition sets
//! across subsequent same-frame `commit_frame` passes with zero steady-state allocations.

use nativeview_abi::{NV_BOX_KIND_CONTENTS, NvLayoutRect};
use nativeview_layout::{DynLayoutEngine, LaidOutScene};
use nativeview_store::{NodeId, NodeStore};

use super::SceneDelta;

/// Accumulated per-commit incremental sets (`changed_rects` and paragraph transitions)
/// captured immediately before a subsequent same-frame `commit_frame` overwrites them.
#[derive(Default)]
pub(crate) struct Pass0DeltaCarry {
    pub(crate) active: bool,
    pub(crate) layout_ran: bool,
    pub(crate) full_rect_scan: bool,
    pub(crate) changed_rects: Vec<NodeId>,
    pub(crate) changed_concentric: Vec<NodeId>,
    pub(crate) para_dirty: Vec<NodeId>,
    pub(crate) para_inline_to_box: Vec<NodeId>,
    pub(crate) para_box_to_inline: Vec<NodeId>,
}

impl Pass0DeltaCarry {
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.active = false;
        self.layout_ran = false;
        self.full_rect_scan = false;
        self.changed_rects.clear();
        self.changed_concentric.clear();
        self.para_dirty.clear();
        self.para_inline_to_box.clear();
        self.para_box_to_inline.clear();
    }

    /// Accumulates a completed pass's incremental `changed_rects` and paragraph dirty/transition
    /// sets from `scene` into reusable buffers before another same-frame `commit_frame`
    /// overwrites them (zero allocations once warm).
    pub(crate) fn accumulate(
        &mut self,
        scene: &LaidOutScene<DynLayoutEngine>,
        pass_layout_ran: bool,
    ) {
        self.active = true;
        self.layout_ran |= pass_layout_ran;
        if pass_layout_ran && !self.full_rect_scan {
            match scene.changed_rects() {
                Some(rects) => self.changed_rects.extend_from_slice(rects),
                None => {
                    self.full_rect_scan = true;
                    self.changed_rects.clear();
                }
            }
        }
        if let Some(paras) = scene.paragraphs() {
            self.para_dirty
                .extend_from_slice(paras.dirty_paint_paragraphs());
            self.para_dirty
                .extend_from_slice(paras.dirty_layout_paragraphs());
            self.para_inline_to_box
                .extend_from_slice(paras.inline_to_box_transitions());
            for &id in paras.box_to_inline_transitions() {
                if !self.para_box_to_inline.contains(&id) {
                    self.para_box_to_inline.push(id);
                }
            }
        }
        for &id in scene.changed_concentric() {
            if !self.changed_concentric.contains(&id) {
                self.changed_concentric.push(id);
            }
        }
    }
}

impl SceneDelta {
    /// Applies a slice of changed-rect node ids from one commit pass (deduplicated per frame via
    /// `rect_stamp`).
    pub(super) fn record_changed_rect_slice(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        changed_rects: &[NodeId],
    ) {
        let default_rect = NvLayoutRect::default();
        for &id in changed_rects {
            let idx = id.index();
            let prev = self.rects.get(idx).copied().unwrap_or(default_rect);
            let prev_has_layout = self.has_layout.get(idx).copied().unwrap_or(0);
            self.update_rect_slot(store, scene, idx);
            let next = self.rects.get(idx).copied().unwrap_or(default_rect);
            let next_has_layout = self.has_layout.get(idx).copied().unwrap_or(0);
            let origin_or_presence_changed = prev.x.to_bits() != next.x.to_bits()
                || prev.y.to_bits() != next.y.to_bits()
                || prev_has_layout != next_has_layout;
            if origin_or_presence_changed {
                self.update_children_through_contents(store, scene, id);
                if next_has_layout == 0 {
                    self.clear_unlaid_descendants(store, scene, id);
                }
            }
        }
    }

    /// Marks paragraph dirty/transition nodes carried over from Pass 0 against the converged store.
    pub(super) fn record_carry_paragraphs(
        &mut self,
        store: &NodeStore,
        cap: usize,
        carry: &Pass0DeltaCarry,
    ) {
        if !carry.active {
            return;
        }
        for &pid in carry.para_dirty.iter().chain(&carry.para_inline_to_box) {
            if pid.index() < cap && store.is_live(pid) && !store.is_inline(pid) {
                self.mark(pid.index(), true);
            }
        }
        for &id in &carry.para_box_to_inline {
            // Only emit a box-to-inline removal when the node is still live and inline; removed
            // nodes are already in `changes.removed`, and nodes reverted to box are live boxes.
            if store.is_live(id) && store.is_inline(id) {
                let raw = id.raw();
                if !self.removed.contains(&raw) {
                    self.removed.push(raw);
                }
            }
        }
    }

    /// Updates rects for paragraph transition nodes carried over from Pass 0.
    pub(super) fn record_carry_para_rects(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        carry: &Pass0DeltaCarry,
    ) {
        if !carry.active {
            return;
        }
        for &id in carry
            .para_inline_to_box
            .iter()
            .chain(&carry.para_box_to_inline)
        {
            self.update_rect_slot(store, scene, id.index());
        }
    }

    /// Updates `rects`/`locals` for `parent`'s non-inline children, descending through any
    /// `display: contents` wrapper whose zero rect tracks its box ancestor's origin (0-alloc).
    pub(super) fn update_children_through_contents(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        parent: NodeId,
    ) {
        if !store.is_live(parent) || store.is_inline_context_root(parent) {
            return;
        }
        self.inherit_stack.clear();
        self.inherit_stack.extend_from_slice(store.children(parent));
        while let Some(child) = self.inherit_stack.pop() {
            if store.is_inline(child) {
                continue;
            }
            let cidx = child.index();
            self.update_rect_slot(store, scene, cidx);
            if self.box_kinds.get(cidx).copied() == Some(NV_BOX_KIND_CONTENTS)
                && !store.is_inline_context_root(child)
            {
                self.inherit_stack.extend_from_slice(store.children(child));
            }
        }
    }

    /// Clears published `rects`/`locals` across descendants of a live node that is no longer
    /// reached by layout (detached, reparented under an already-detached ancestor, or hidden).
    /// Stops at laid-out children (e.g. under a live `display: contents` wrapper) and deduplicates
    /// via `rect_stamp`.
    pub(super) fn clear_unlaid_descendants(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        root: NodeId,
    ) {
        if root == NodeId::ROOT
            || !store.is_live(root)
            || scene.layout_of(root).is_some()
            || store.is_inline_context_root(root)
            || store.children(root).is_empty()
        {
            return;
        }
        self.inherit_stack.clear();
        self.inherit_stack.extend_from_slice(store.children(root));
        while let Some(desc) = self.inherit_stack.pop() {
            let idx = desc.index();
            if idx >= self.rects.len()
                || !store.is_live(desc)
                || store.is_inline(desc)
                || self.rect_stamp[idx] == self.epoch
                || scene.layout_of(desc).is_some()
            {
                continue;
            }
            self.update_rect_slot(store, scene, idx);
            if !store.is_inline_context_root(desc) {
                self.inherit_stack.extend_from_slice(store.children(desc));
            }
        }
    }
}
