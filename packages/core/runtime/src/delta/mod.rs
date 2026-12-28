//! `SceneDelta`: the per-frame node change sets published in `NvSceneView` — content-dirty
//! (`dirty_indices`), geometry-only (`moved_indices`), and `removed_ids` — plus the published rects.
//!
//! The two index sets are exact and disjoint: a node is in `dirty` when it was created or its row,
//! a table row, or its child list changed; otherwise it is in `moved` when its parent-relative box
//! (origin relative to its parent's rect, width, height) changed. Hosts position views relative to
//! their parent, so the descendants of a moved container — whose absolute rects change with it —
//! are not listed (`rects` still carries their new absolute boxes). Both sets are deduplicated
//! through one epoch-stamped slot array, so recording is O(changed) once hydrated (scanning
//! `1..cap` only on initial hydration or fallback passes) with zero heap allocations once warm.
//!
//! Inherited styling is content too: a `Typography` row change / attach / detach, or a subtree
//! moving under another parent, dirties every text / text-input descendant inheriting it
//! (paint-only edits move no rect), so retained hosts restyle exactly `dirty` instead of walking
//! the whole tree.
//!
//! Each frame also publishes every slot's `box_kinds` fact (`NV_BOX_KIND_*`): the node's own
//! effective box under the scene's full style cascade (`show_on`, `@media`, `@container`, state
//! rules, closed overlay, hidden input), like CSS's computed `display`, so hosts never re-derive
//! it from the raw `nv.layout.display` base row. It is per node, not inherited: a native view
//! hierarchy hides a hidden root's subtree, and a kept-alive closed overlay's subtree keeps its
//! kinds (no view churn across close / reopen). A slot whose kind flips joins `dirty`, so hosts
//! re-read its visibility even when its rect did not move. Kinds are re-resolved only where the
//! cascade's inputs changed: created / touched nodes and inline <-> box transitions (their rows),
//! the `Responsive` row owners when the engine's `responsive_epoch` moved (media signature or a
//! committed `@container` env), and the `Interaction` row owners when the scene's
//! `interaction_epoch` moved (pseudo-state). A relayout no longer resolves every slot.

mod carry;
pub(crate) use carry::Pass0DeltaCarry;

use nativeview_abi::table::effect;
use nativeview_abi::{NV_BOX_KIND_BOX, NV_BOX_KIND_CONTENTS, NV_BOX_KIND_NONE, NvLayoutRect};
use nativeview_layout::{DynLayoutEngine, EffectiveBox, LaidOutScene};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, Overlay, Responsive, Typography};

use crate::state::layout_rect_to_abi;

#[derive(Default)]
pub(crate) struct SceneDelta {
    /// Published absolute layout rect per node slot.
    pub(crate) rects: Vec<NvLayoutRect>,
    /// Published box of each node slot relative to its parent's rect (absolute for roots).
    locals: Vec<NvLayoutRect>,
    /// Published `NV_BOX_KIND_*` per node slot (the `box_kinds` scene fact).
    pub(crate) box_kinds: Vec<u8>,
    /// `1` when slot `idx` had a live layout rect (`scene.layout_of(id).is_some()`) on the last
    /// recorded rect pass, `0` otherwise.
    pub(super) has_layout: Vec<u8>,
    /// Reusable effective laid-out visibility slab passed to `FrameTickHook::on_layout`
    /// (`NV_BOX_KIND_BOX` only when effectively visible and laid out; `NV_BOX_KIND_NONE` when
    /// hidden, inside a `Display::None` ancestor / closed `Overlay`, detached, or unlaid-out).
    layout_box_kinds: Vec<u8>,
    /// Cache key for `layout_box_kinds` so layout ticks without visibility/topology changes skip
    /// the O(visible) tree walk.
    layout_box_kinds_key: Option<(u64, usize, u64, u64, u64, u64, bool)>,
    /// Monotonic counter bumped whenever any slot in `box_kinds` changes or resets.
    pub(crate) box_kinds_epoch: u64,
    /// Monotonic counter bumped whenever a full rect scan, top-layer transition, or layout
    /// presence flip may alter which nodes carry a live layout rect.
    pub(crate) layout_presence_epoch: u64,
    /// The top-layer roots hoisted by the last recorded frame, and this frame's (reused).
    hoisted: Vec<NodeId>,
    hoisted_next: Vec<NodeId>,
    /// Nodes whose top-layer hoisted membership transitioned this frame (reused).
    top_layer_changed: Vec<NodeId>,
    /// The scene's `(responsive_epoch, interaction_global_epoch, interaction_box_epoch)` that
    /// `box_kinds` reflects; `None` until the first frame after a reset, which resolves every slot.
    kind_epochs: Option<(u64, u64, u64)>,
    /// `true` once a full `1..cap` pass has hydrated `rects`/`locals` since the last reset.
    rects_hydrated: bool,
    pub(crate) dirty: Vec<u32>,
    pub(crate) moved: Vec<u32>,
    pub(crate) removed: Vec<u32>,
    /// `epoch` (`dirty`) or `epoch + 1` (`moved`) once a slot joined this frame's change sets.
    stamp: Vec<u32>,
    /// Index of each `moved` slot inside `self.moved` so later content-dirty promotion removes it
    /// in O(1) while keeping `dirty` and `moved` strictly disjoint.
    moved_pos: Vec<u32>,
    /// `epoch` once a slot's `rects`/`locals` were updated this frame.
    rect_stamp: Vec<u32>,
    /// Even nonzero per-frame epoch (`dirty = epoch`, `moved = epoch + 1`).
    epoch: u32,
    /// `epoch` once a slot is a root of, or was visited by, this frame's inherited-typography
    /// walk.
    inherit_stamp: Vec<u32>,
    /// Deduplicated roots of this frame's inherited-typography walk (reused).
    inherit_roots: Vec<NodeId>,
    /// Reusable DFS stack of the inherited-typography and detached-subtree walks.
    inherit_stack: Vec<NodeId>,
    /// Count of O(changed) incremental rect passes taken (diagnostic/test assertion).
    pub(crate) incremental_rect_passes: u64,
    /// Monotonic counter bumped whenever canonical `rects` change (keys `RectShadow` cache).
    pub(crate) rects_epoch: u64,
}

impl SceneDelta {
    /// Drops this frame's sets (the published view is invalidated).
    pub(crate) fn clear_sets(&mut self) {
        self.dirty.clear();
        self.moved.clear();
        self.removed.clear();
    }

    /// Forgets every published rect and origin (the store is replaced).
    pub(crate) fn reset(&mut self) {
        self.clear_sets();
        self.rects.clear();
        self.locals.clear();
        self.box_kinds.clear();
        self.has_layout.clear();
        self.layout_box_kinds.clear();
        self.layout_box_kinds_key = None;
        self.kind_epochs = None;
        self.rects_hydrated = false;
        self.box_kinds_epoch = self.box_kinds_epoch.wrapping_add(1).max(1);
        self.layout_presence_epoch = self.layout_presence_epoch.wrapping_add(1).max(1);
        self.rects_epoch = self.rects_epoch.wrapping_add(1).max(1);
        self.hoisted.clear();
        self.top_layer_changed.clear();
    }

    /// Records one committed frame of `scene`. Rects are re-read only when `laid_out`
    /// (otherwise every rect is unchanged). Hoisted top-layer roots publish their absolute rect
    /// as their local box (their containing block is the viewport).
    #[cfg(test)]
    pub(crate) fn record(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        scene: &LaidOutScene<DynLayoutEngine>,
        laid_out: bool,
    ) {
        self.record_with_carry(store, changes, scene, laid_out, laid_out, &Pass0DeltaCarry::default());
    }

    /// Records one published frame, merging any Pass-0 incremental sets in `carry` when a
    /// bounded 2-pass layout-feedback relayout ran a second `commit_frame` before publish.
    pub(crate) fn record_with_carry(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        scene: &LaidOutScene<DynLayoutEngine>,
        laid_out: bool,
        latest_layout_ran: bool,
        carry: &Pass0DeltaCarry,
    ) {
        let paragraphs = scene.paragraphs();
        let cap = store.capacity();
        self.rects.resize(cap, NvLayoutRect::default());
        self.locals.resize(cap, NvLayoutRect::default());
        self.box_kinds.resize(cap, NV_BOX_KIND_BOX);
        self.has_layout.resize(cap, 0);
        if self.stamp.len() < cap {
            self.stamp.resize(cap, 0);
        }
        if self.moved_pos.len() < cap {
            self.moved_pos.resize(cap, 0);
        }
        if self.rect_stamp.len() < cap {
            self.rect_stamp.resize(cap, 0);
        }
        self.epoch = self.epoch.wrapping_add(2);
        if self.epoch == 0 {
            self.stamp.fill(0);
            self.rect_stamp.fill(0);
            self.inherit_stamp.fill(0);
            self.epoch = 2;
        }
        self.clear_sets();

        for &id in changes
            .created
            .iter()
            .chain(&changes.touched)
            .chain(&changes.children)
        {
            if id.index() < cap && store.is_live(id) && !store.is_inline(id) {
                self.mark(id.index(), true);
            }
        }
        self.mark_inherited_typography(store, changes);
        self.removed.extend(changes.removed.iter().map(|id| id.raw()));

        if let Some(paras) = paragraphs {
            for &pid in paras
                .dirty_paint_paragraphs()
                .iter()
                .chain(paras.dirty_layout_paragraphs())
                .chain(paras.inline_to_box_transitions())
            {
                if pid.index() < cap && store.is_live(pid) && !store.is_inline(pid) {
                    self.mark(pid.index(), true);
                }
            }
            for &id in paras.box_to_inline_transitions() {
                self.removed.push(id.raw());
            }
        }
        self.record_carry_paragraphs(store, cap, carry);
        self.record_box_kinds(store, changes, scene, carry);
        self.mark_list_sibling_deltas(store, changes);
        self.mark_top_layer_transitions(store, scene);

        if !laid_out {
            return;
        }
        self.rects_epoch = self.rects_epoch.wrapping_add(1).max(1);
        let latest_rects = latest_layout_ran.then(|| scene.changed_rects());
        let needs_full_scan = !self.rects_hydrated
            || (carry.active && carry.full_rect_scan)
            || matches!(latest_rects, Some(None));
        if needs_full_scan {
            for idx in 1..cap {
                self.update_rect_slot(store, scene, idx);
            }
            self.rects_hydrated = true;
            self.layout_presence_epoch = self.layout_presence_epoch.wrapping_add(1).max(1);
            return;
        }
        self.incremental_rect_passes += 1;
        if carry.active && carry.layout_ran {
            self.record_changed_rect_slice(store, scene, &carry.changed_rects);
        }
        if let Some(Some(changed_rects)) = latest_rects {
            self.record_changed_rect_slice(store, scene, changed_rects);
        }
        for &id in changes
            .created
            .iter()
            .chain(&changes.removed)
            .chain(&changes.touched)
        {
            self.update_rect_slot(store, scene, id.index());
            self.clear_unlaid_descendants(store, scene, id);
        }
        for &id in &changes.children {
            self.update_rect_slot(store, scene, id.index());
            self.clear_unlaid_descendants(store, scene, id);
            self.update_children_through_contents(store, scene, id);
        }
        for i in 0..self.top_layer_changed.len() {
            let id = self.top_layer_changed[i];
            self.update_rect_slot(store, scene, id.index());
            self.clear_unlaid_descendants(store, scene, id);
        }
        if let Some(paras) = paragraphs {
            for &id in paras
                .inline_to_box_transitions()
                .iter()
                .chain(paras.box_to_inline_transitions())
            {
                self.update_rect_slot(store, scene, id.index());
            }
        }
        self.record_carry_para_rects(store, scene, carry);
    }

    /// Updates published `rects[idx]` and `locals[idx]` once per frame (deduplicated via
    /// `rect_stamp`), resetting dead and inline slots to default so reused or promoted slots
    /// compare against nothing.
    #[inline]
    pub(super) fn update_rect_slot(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        idx: usize,
    ) {
        if idx == 0 || idx >= self.rects.len() || self.rect_stamp[idx] == self.epoch {
            return;
        }
        self.rect_stamp[idx] = self.epoch;
        let top_layer = scene.top_layer();
        let layout_of = |id| scene.layout_of(id).map(layout_rect_to_abi);
        let id = store.id_at(idx).filter(|&nid| !store.is_inline(nid));
        let layout_rect = id.and_then(layout_of);
        let has_layout = u8::from(layout_rect.is_some());
        if self.has_layout[idx] != has_layout {
            self.has_layout[idx] = has_layout;
            self.layout_presence_epoch = self.layout_presence_epoch.wrapping_add(1).max(1);
        }
        let r = layout_rect.unwrap_or_default();
        self.rects[idx] = r;
        let local = match id {
            None => NvLayoutRect::default(),
            Some(id) if top_layer.is_hoisted(id) => r,
            Some(id) => match store.parent(id).and_then(layout_of) {
                Some(p) => NvLayoutRect { x: r.x - p.x, y: r.y - p.y, ..r },
                None => r,
            },
        };
        if !same_bits(&self.locals[idx], &local) {
            self.locals[idx] = local;
            if id.is_some() {
                self.mark(idx, false);
            }
        }
    }

    /// Re-resolves `box_kinds` where the cascade's inputs changed (module docs): O(changed +
    /// `Responsive` rows on a responsive epoch + `Interaction` rows on an interaction epoch),
    /// every slot only on the first frame after a reset. Zero heap allocations.
    fn record_box_kinds(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        scene: &LaidOutScene<DynLayoutEngine>,
        carry: &Pass0DeltaCarry,
    ) {
        let cascade = scene.style_cascade();
        let effective_box = |id| cascade.effective_box(store, id);
        let epochs = (
            scene.responsive_epoch(),
            scene.interaction_global_epoch(),
            scene.interaction_box_epoch(),
        );
        let Some((responsive, interaction_global, interaction_box)) = self.kind_epochs.replace(epochs) else {
            for idx in 1..store.capacity() {
                if let Some(id) = store.id_at(idx) {
                    self.refresh_box_kind(store, id, effective_box);
                }
            }
            self.box_kinds_epoch = self.box_kinds_epoch.wrapping_add(1).max(1);
            return;
        };
        // Freed slots first: a slot freed and reused this frame resets before its new node
        // resolves (dead slots publish `BOX`).
        for &id in &changes.removed {
            if let Some(kind) = self.box_kinds.get_mut(id.index())
                && !store.is_live(id)
                && *kind != NV_BOX_KIND_BOX
            {
                *kind = NV_BOX_KIND_BOX;
                self.box_kinds_epoch = self.box_kinds_epoch.wrapping_add(1).max(1);
            }
        }
        for &id in changes.created.iter().chain(&changes.touched) {
            self.refresh_box_kind(store, id, effective_box);
        }
        if let Some(paras) = scene.paragraphs() {
            for &id in paras
                .inline_to_box_transitions()
                .iter()
                .chain(paras.box_to_inline_transitions())
            {
                self.refresh_box_kind(store, id, effective_box);
            }
        }
        if carry.active {
            for &id in carry
                .para_inline_to_box
                .iter()
                .chain(&carry.para_box_to_inline)
            {
                self.refresh_box_kind(store, id, effective_box);
            }
        }
        if responsive != epochs.0 {
            for &id in store.row_owners::<Responsive>() {
                self.refresh_box_kind(store, id, effective_box);
            }
        }
        if interaction_global != epochs.1 {
            for &id in store.row_owners::<Interaction>() {
                self.refresh_box_kind(store, id, effective_box);
            }
        } else if interaction_box != epochs.2 {
            for &id in scene.pending_interaction_dirty() {
                self.refresh_box_kind(store, id, effective_box);
            }
        }
    }

    /// A node entering or leaving the top layer moves between `overlays` and its DOM parent's
    /// native children, also when only an ancestor changed (an ancestor's `display: none`
    /// un-hoists an open overlay): the node and its parent join `dirty`, so hosts relink and
    /// re-place them through their ordinary dirty path instead of each diffing the hoisted set.
    /// O(open overlays²), zero allocations once warm.
    fn mark_top_layer_transitions(&mut self, store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>) {
        self.top_layer_changed.clear();
        self.hoisted_next.clear();
        self.hoisted_next.extend(scene.open_overlays().iter().map(|ro| ro.node));
        let (prev, next) = (std::mem::take(&mut self.hoisted), std::mem::take(&mut self.hoisted_next));
        let entered = next.iter().filter(|id| !prev.contains(id));
        let left = prev.iter().filter(|id| !next.contains(id));
        for &id in entered.chain(left) {
            self.top_layer_changed.push(id);
            if !store.is_live(id) {
                continue;
            }
            for node in [Some(id), store.parent(id)].into_iter().flatten() {
                if node.index() < self.stamp.len() && !store.is_inline(node) {
                    self.mark(node.index(), true);
                }
            }
        }
        if !self.top_layer_changed.is_empty() {
            self.layout_presence_epoch = self.layout_presence_epoch.wrapping_add(1).max(1);
        }
        self.hoisted = next;
        self.hoisted_next = prev;
    }

    /// Re-resolves live `id`'s published kind, dirtying it when it flips. Inline nodes publish
    /// `BOX` (their runs render through the paragraph root, whose hidden runs carry
    /// `NV_TEXT_RUN_FLAG_HIDDEN`), and so does the root (the viewport box).
    #[inline]
    fn refresh_box_kind(&mut self, store: &NodeStore, id: NodeId, effective_box: impl Fn(NodeId) -> EffectiveBox) {
        let idx = id.index();
        if idx >= self.box_kinds.len() || !store.is_live(id) {
            return;
        }
        let boxed = !store.is_inline(id);
        let kind = if boxed && id != NodeId::ROOT {
            box_kind(effective_box(id))
        } else {
            NV_BOX_KIND_BOX
        };
        if self.box_kinds[idx] != kind {
            self.box_kinds[idx] = kind;
            self.box_kinds_epoch = self.box_kinds_epoch.wrapping_add(1).max(1);
            if boxed {
                self.mark(idx, true);
                if store.try_row::<Accessibility>(id).is_some_and(|a| a.role() == Some(AriaRole::ListItem))
                    && let Some(p) = store.parent(id).filter(|&p| p != id) { self.mark_list_items_dirty(store, p); }
            }
        }
    }

    fn mark_list_items_dirty(&mut self, store: &NodeStore, list: NodeId) {
        let cap = self.stamp.len();
        if list.index() < cap && store.is_live(list) && !store.is_inline(list) { self.mark(list.index(), true); }
        for &c in store.children(list) {
            if c.index() < cap && store.is_live(c) && !store.is_inline(c) && store.try_row::<Accessibility>(c).is_some_and(|a| a.role() == Some(AriaRole::ListItem)) { self.mark(c.index(), true); }
        }
    }

    fn mark_list_sibling_deltas(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let is_li = |c| store.try_row::<Accessibility>(c).is_some_and(|a| a.role() == Some(AriaRole::ListItem));
        for &p in &changes.children { if store.is_live(p) && (store.try_row::<Accessibility>(p).is_some_and(|a| a.role() == Some(AriaRole::List)) || store.children(p).iter().any(|&c| is_li(c))) { self.mark_list_items_dirty(store, p); } }
        if let Some(a11y) = changes.table(Accessibility::slot()) {
            let bit = 1u32 << Accessibility::ROLE.word();
            for &id in a11y.nodes.iter().zip(&a11y.masks).filter(|&(_, &m)| m & bit != 0).map(|(n, _)| n).chain(&a11y.detached) { if let Some(p) = store.parent(id).filter(|&p| p != id) { self.mark_list_items_dirty(store, p); } }
        }
    }

    /// Roots are the nodes whose `Typography` row changed / attached / detached and the
    /// containers that moved under another parent (touched with `MEASURE`; leaves have nothing
    /// to walk). O(union of the roots' subtrees): roots are deduplicated and stamped first, and
    /// every visited node is stamped, so a walk never enters another root's subtree (that root
    /// walks it) and nested or repeated roots visit each node once.
    fn mark_inherited_typography(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let cap = self.stamp.len();
        if self.inherit_stamp.len() < cap {
            self.inherit_stamp.resize(cap, 0);
        }
        let epoch = self.epoch;
        let typo = changes
            .table(Typography::slot())
            .map(|t| (t.nodes.as_slice(), t.detached.as_slice()))
            .unwrap_or_default();
        let moved = changes
            .touched
            .iter()
            .zip(&changes.effects)
            .filter(|&(&id, &fx)| fx & effect::MEASURE != 0 && !store.children(id).is_empty())
            .map(|(&id, _)| id);
        self.inherit_roots.clear();
        for id in typo.0.iter().chain(typo.1).copied().chain(moved) {
            let idx = id.index();
            if idx < cap
                && store.is_live(id)
                && self.inherit_stamp[idx] != epoch
            {
                self.inherit_stamp[idx] = epoch;
                self.inherit_roots.push(id);
            }
        }
        let roots = std::mem::take(&mut self.inherit_roots);
        for &root in &roots {
            self.mark_inheriting_box_descendants(store, root);
        }
        self.inherit_roots = roots;
    }

    /// Marks every unstamped live box descendant of `root` carrying an `INHERITS_TYPOGRAPHY`
    /// table content-dirty. `root` may be a paragraph or an inline run: its box descendants are
    /// then the out-of-flow roots nested in its runs (open overlay cards), which inherit from it.
    fn mark_inheriting_box_descendants(&mut self, store: &NodeStore, root: NodeId) {
        let cap = self.stamp.len();
        if self.inherit_stamp.len() < cap {
            self.inherit_stamp.resize(cap, 0);
        }
        let epoch = self.epoch;
        let inherits_typo = store.inherits_typography_slots();
        self.inherit_stack.clear();
        let stack = &mut self.inherit_stack;
        store.for_each_box_child_rev(root, |c| stack.push(c));
        while let Some(id) = self.inherit_stack.pop() {
            let idx = id.index();
            if idx >= cap || !store.is_live(id) || self.inherit_stamp[idx] == epoch {
                continue;
            }
            self.inherit_stamp[idx] = epoch;
            if store.node_tables(id).intersects(inherits_typo) {
                self.mark(idx, true);
            }
            let stack = &mut self.inherit_stack;
            store.for_each_box_child_rev(id, |c| stack.push(c));
        }
    }

    /// Builds the effective laid-out `NV_BOX_KIND_*` slab for `FrameTickHook::on_layout` in
    /// O(1) when visibility/topology epochs are unchanged, or O(visible nodes) with 0 heap
    /// allocations once warm: `NV_BOX_KIND_BOX` iff `id` is connected, has no `Display::None` or
    /// closed `Overlay` ancestor, has own kind `NV_BOX_KIND_BOX`, and produced a live layout rect
    /// (`scene.layout_of(id).is_some()`).
    pub(crate) fn prepare_layout_box_kinds(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
    ) -> (&[NvLayoutRect], &[u8]) {
        let cap = self.rects.len();
        let root_hidden = cap <= NodeId::ROOT.index()
            || !store.is_live(NodeId::ROOT)
            || scene.style_cascade().effective_box(store, NodeId::ROOT).is_none();
        let key = (
            store.instance_id(),
            cap,
            store.structure_epoch(),
            self.box_kinds_epoch,
            self.layout_presence_epoch,
            store.table_epoch(Overlay::slot()),
            root_hidden,
        );
        if self.layout_box_kinds_key == Some(key)
            && key.0 != 0
            && self.layout_box_kinds.len() == cap
        {
            return (&self.rects, &self.layout_box_kinds);
        }
        self.layout_box_kinds.resize(cap, NV_BOX_KIND_NONE);
        self.layout_box_kinds.fill(NV_BOX_KIND_NONE);
        if root_hidden {
            self.layout_box_kinds_key = Some(key);
            return (&self.rects, &self.layout_box_kinds);
        }
        self.inherit_stack.clear();
        self.inherit_stack.push(NodeId::ROOT);
        while let Some(id) = self.inherit_stack.pop() {
            let idx = id.index();
            if idx >= cap || !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let kind = self.box_kinds.get(idx).copied().unwrap_or(NV_BOX_KIND_NONE);
            if kind == NV_BOX_KIND_NONE {
                continue;
            }
            if kind == NV_BOX_KIND_CONTENTS {
                self.layout_box_kinds[idx] = NV_BOX_KIND_CONTENTS;
            } else if scene.layout_of(id).is_some() {
                self.layout_box_kinds[idx] = NV_BOX_KIND_BOX;
            }
            // Paragraph roots yield the open overlays nested in their runs.
            let stack = &mut self.inherit_stack;
            store.for_each_box_child_rev(id, |c| stack.push(c));
        }
        self.layout_box_kinds_key = Some(key);
        (&self.rects, &self.layout_box_kinds)
    }

    /// Marks live non-inline node `id` content-dirty on the current frame (zero allocations).
    #[inline]
    pub(crate) fn mark_dirty_node(&mut self, store: &NodeStore, id: NodeId) {
        let idx = id.index();
        if idx < self.stamp.len() && store.is_live(id) && !store.is_inline(id) {
            self.mark(idx, true);
        }
    }

    /// Marks live non-inline node `id` geometry-moved on the current frame (zero allocations).
    #[inline]
    pub(crate) fn mark_moved_node(&mut self, store: &NodeStore, id: NodeId) {
        let idx = id.index();
        if idx < self.stamp.len() && store.is_live(id) && !store.is_inline(id) {
            self.mark(idx, false);
        }
    }

    /// Marks `root` and every live non-inline descendant inheriting `Typography` content-dirty
    /// on the current frame (zero allocations once warm).
    pub(crate) fn mark_inherited_typography_node(&mut self, store: &NodeStore, root: NodeId) {
        let cap = self.stamp.len();
        let ridx = root.index();
        if ridx >= cap || !store.is_live(root) || store.is_inline(root) {
            return;
        }
        self.mark(ridx, true);
        if !store.children(root).is_empty() {
            self.mark_inheriting_box_descendants(store, root);
        }
    }

    #[inline]
    pub(super) fn mark(&mut self, idx: usize, content: bool) {
        let dirty_tag = self.epoch;
        let moved_tag = self.epoch + 1;
        let cur = self.stamp[idx];
        if cur == dirty_tag {
            return;
        }
        if content {
            if cur == moved_tag {
                let pos = self.moved_pos[idx] as usize;
                let last = self.moved.pop().expect("moved_tag implies slot in moved");
                if pos < self.moved.len() {
                    self.moved[pos] = last;
                    self.moved_pos[last as usize] = pos as u32;
                }
            }
            self.stamp[idx] = dirty_tag;
            self.dirty.push(idx as u32);
        } else if cur != moved_tag {
            self.stamp[idx] = moved_tag;
            self.moved_pos[idx] = self.moved.len() as u32;
            self.moved.push(idx as u32);
        }
    }
}

#[cfg(test)]
mod tests;

/// The `NV_BOX_KIND_*` of an effective box.
#[inline]
fn box_kind(b: EffectiveBox) -> u8 {
    if b.is_none() { NV_BOX_KIND_NONE } else if b.is_contents() { NV_BOX_KIND_CONTENTS } else { NV_BOX_KIND_BOX }
}

/// Bit equality: total and reflexive (a NaN box equals itself; `-0.0` differs from `0.0`), so a
/// non-finite rect can neither re-list a node every frame nor hide a real change.
#[inline]
fn same_bits(a: &NvLayoutRect, b: &NvLayoutRect) -> bool {
    [a.x, a.y, a.width, a.height].map(f32::to_bits) == [b.x, b.y, b.width, b.height].map(f32::to_bits)
}
