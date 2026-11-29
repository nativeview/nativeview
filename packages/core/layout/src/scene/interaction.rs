//! Interactive pseudo-state tracking (`:hover`, `:focus`, `:focus-visible`, `:active`,
//! `:disabled`), pointer capture, and ancestor-inheriting [`CursorKind`] resolution shared across
//! [`LaidOutScene`] consumers.

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore, RowPatchView};
use nve_tables::interaction::{
    CursorKind, FocusModality, InteractionState, resolve_cursor_from_view,
    resolve_layout_and_style_from_view, resolve_style_from_view, visit_state_rules_in_cascade,
};
use nve_tables::snapshots::{
    LayoutSnapshot, VisualSnapshot, apply_patch_view_to_layout, apply_patch_view_to_visual,
};
use nve_tables::tables::{
    DragDrop, InputKind, Interaction, Link, PointerCaptureMode, StateRules, StateRulesView,
    TextInput, is_node_display_none, paint_of_box,
};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::{LaidOutScene, layout_snapshot_of, visual_snapshot_of};

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Feeds the tracker's last pseudo-state change to the engine: paragraph `StateRules` and
    /// top-layer `display` patches. When the hoisted set changes, layout and overlays re-run here
    /// and [`Self::take_interaction_relayout`] reports it to retained hosts. Returns whether
    /// layout-affecting paragraphs became dirty.
    pub(crate) fn sync_interaction_dirty(&mut self, store: &NodeStore) -> bool {
        let dirty = self.interaction.last_dirty();
        if dirty.is_empty() {
            return false;
        }
        let generation = self.layout.top_layer().generation();
        let (layout_paras, _) =
            self.layout
                .sync_interaction_paragraphs(store, &self.interaction, dirty);
        let paras_dirty = !layout_paras.is_empty();
        if self.layout.top_layer().generation() != generation {
            let _ = self.recompute_layout(store);
            self.reconcile_overlays_with_transform(store, |_, base| base);
            self.interaction_relayout = true;
        }
        paras_dirty
    }

    /// Returns and clears whether a pseudo-state change re-hoisted a top-layer root (layout and
    /// overlays already re-ran; retained hosts resync their whole scene).
    #[inline]
    pub fn take_interaction_relayout(&mut self) -> bool {
        core::mem::take(&mut self.interaction_relayout)
    }

    #[inline]
    pub fn interaction_tracker(&self) -> &InteractionTracker {
        &self.interaction
    }

    #[inline]
    pub(crate) fn bump_interaction_epoch(&mut self) {
        self.interaction_epoch = self.interaction_epoch.wrapping_add(1).max(1);
    }

    #[inline]
    pub fn interaction_tracker_mut(&mut self) -> &mut InteractionTracker {
        self.bump_interaction_epoch();
        &mut self.interaction
    }

    #[inline]
    pub fn interaction_state(&self, node_id: NodeId) -> InteractionState {
        self.interaction.state(node_id)
    }

    /// Returns `true` when `id` or any ancestor up to root is disabled (via `Interaction::disabled`
    /// or [`InteractionTracker::is_disabled`]).
    #[inline]
    pub fn is_subtree_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = Some(id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if self.interaction.is_disabled(nid)
                || store
                    .try_row::<Interaction>(nid)
                    .is_some_and(|i| i.disabled())
            {
                return true;
            }
            cur = store.parent(nid).filter(|&p| p != nid);
        }
        false
    }

    /// Marks `id` disabled or enabled in the [`InteractionTracker`], returning dirty `NodeId`s.
    pub fn set_node_disabled(&mut self, id: NodeId, disabled: bool) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.set_disabled(id, disabled)
    }

    /// Returns `true` when `id` participates in pointer hover/active/cursor hit-testing.
    #[inline]
    pub fn is_interaction_target(&self, store: &NodeStore, id: NodeId) -> bool {
        if !store.is_live(id) || is_node_display_none(store, id) {
            return false;
        }
        let has_inter = store.try_row::<Interaction>(id).is_some_and(|i| {
            !i.listeners().is_empty()
                || i.cursor() != CursorKind::Auto
                || i.disabled()
                || i.focusable()
                || i.capture_mode() != PointerCaptureMode::None
                || !i.state_rules().is_none()
                || i.tab_index().is_some()
        });
        let has_drag = store.try_row::<DragDrop>(id).is_some_and(|d| {
            d.draggable() || !d.accept().is_empty() || !d.listeners().is_empty()
        });
        let has_visible_input = store
            .try_row::<TextInput>(id)
            .is_some_and(|t| t.input_kind() != InputKind::Hidden);
        has_inter
            || has_drag
            || has_visible_input
            || store.has::<Link>(id)
            || self.interaction.is_disabled(id)
    }

    /// Returns `true` when `id` is an active drop target (`DragDrop::accept != EMPTY`).
    #[inline]
    pub fn is_drop_target(store: &NodeStore, id: NodeId) -> bool {
        if !store.is_live(id) || is_node_display_none(store, id) {
            return false;
        }
        store.try_row::<DragDrop>(id).is_some_and(|d| !d.accept().is_empty())
    }

    /// Returns `true` when `id` is a live visible draggable source (`DragDrop::draggable == true`).
    #[inline]
    pub fn is_draggable_target(store: &NodeStore, id: NodeId) -> bool {
        if !store.is_live(id) || is_node_display_none(store, id) {
            return false;
        }
        store.try_row::<DragDrop>(id).is_some_and(|d| d.draggable())
    }

    /// Hit-tests `(x, y)` in reverse paint order for the deepest interaction-eligible node.
    pub fn hit_test_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |id| self.is_interaction_target(store, id))
    }

    /// Hit-tests `(x, y)` in reverse paint order for the deepest drop-zone target.
    pub fn hit_test_drop_zone(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |id| Self::is_drop_target(store, id))
    }

    /// Hit-tests `(x, y)` in reverse paint order for the deepest draggable source node.
    pub fn hit_test_draggable(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |id| Self::is_draggable_target(store, id))
    }

    fn state_rules_of<'a>(&self, store: &'a NodeStore, id: NodeId) -> StateRulesView<'a> {
        store
            .try_row::<Interaction>(id)
            .map(|i| i.state_rules())
            .filter(|res| !res.is_none())
            .and_then(|res| store.resource::<StateRules>(res))
            .unwrap_or(StateRulesView::EMPTY)
    }

    /// Visits every [`RowPatchView`] overriding `id`'s base style in cascade order: matching
    /// `@media`, then `@container` rules (committed layout env), then state rules matching its
    /// current [`InteractionState`] (zero allocations up to 16 rules).
    pub fn visit_effective_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        mut f: impl FnMut(RowPatchView<'a>),
    ) {
        self.layout.visit_responsive_patches(store, id, &mut f);
        visit_state_rules_in_cascade(self.state_rules_of(store, id), self.interaction.state(id), f);
    }

    /// Resolves the effective [`VisualSnapshot`] for `id` with responsive and pseudo-state rules
    /// applied.
    pub fn effective_visual(&self, store: &NodeStore, id: NodeId) -> VisualSnapshot {
        let mut base = visual_snapshot_of(store, id);
        self.layout
            .visit_responsive_patches(store, id, &mut |pv| apply_patch_view_to_visual(pv, &mut base));
        let rules = self.state_rules_of(store, id);
        paint_of_box(
            store,
            id,
            resolve_style_from_view(&base, rules, self.interaction.state(id)),
        )
    }

    /// Resolves both [`LayoutSnapshot`] and [`VisualSnapshot`] for `id` with active state rules.
    pub fn effective_layout_and_visual(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> (LayoutSnapshot, VisualSnapshot) {
        let mut base_l = layout_snapshot_of(store, id);
        let mut base_v = visual_snapshot_of(store, id);
        self.layout.visit_responsive_patches(store, id, &mut |pv| {
            apply_patch_view_to_layout(pv, &mut base_l);
            apply_patch_view_to_visual(pv, &mut base_v);
        });
        let rules = self.state_rules_of(store, id);
        let (layout, visual) =
            resolve_layout_and_style_from_view(&base_l, &base_v, rules, self.interaction.state(id));
        (layout, paint_of_box(store, id, visual))
    }

    fn local_cursor_of(&self, store: &NodeStore, id: NodeId) -> CursorKind {
        let base_cursor = store
            .try_row::<Interaction>(id)
            .map(|i| i.cursor())
            .unwrap_or(CursorKind::Auto);
        let has_visible_input = store
            .try_row::<TextInput>(id)
            .is_some_and(|t| t.input_kind() != InputKind::Hidden);
        let base = if base_cursor == CursorKind::Auto && has_visible_input {
            CursorKind::Text
        } else if base_cursor == CursorKind::Auto && store.has::<Link>(id) {
            CursorKind::Pointer
        } else {
            base_cursor
        };
        let rules = self.state_rules_of(store, id);
        resolve_cursor_from_view(base, rules, self.interaction.state(id))
    }

    /// Resolves the effective [`CursorKind`] for `id` in a single `O(depth)` leaf-to-root walk,
    /// converting `Pointer` to `NotAllowed` whenever `id` or any ancestor is disabled.
    pub fn effective_cursor(&self, store: &NodeStore, id: NodeId) -> CursorKind {
        if !store.is_live(id) || is_node_display_none(store, id) {
            return CursorKind::Auto;
        }
        let mut cur = Some(id);
        let mut found: Option<CursorKind> = None;
        let mut disabled_seen = false;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if self.interaction.is_disabled(nid)
                || store.try_row::<Interaction>(nid).is_some_and(|i| i.disabled())
            {
                disabled_seen = true;
                if found == Some(CursorKind::Pointer) {
                    return CursorKind::NotAllowed;
                }
            }
            if found.is_none() {
                let resolved = self.local_cursor_of(store, nid);
                if resolved != CursorKind::Auto {
                    if resolved != CursorKind::Pointer {
                        return resolved;
                    }
                    if disabled_seen {
                        return CursorKind::NotAllowed;
                    }
                    found = Some(resolved);
                }
            }
            cur = store.parent(nid).filter(|&p| p != nid);
        }
        found.unwrap_or(CursorKind::Auto)
    }

    /// Resolves the active cursor in `O(depth)`: checks captured node first, then the deepest
    /// live hovered node, then the deepest live active node, falling back to `CursorKind::Default`.
    pub fn current_cursor(&self, store: &NodeStore) -> CursorKind {
        if let Some(cap) = self.interaction.captured_node() {
            let c = self.effective_cursor(store, cap);
            return if c == CursorKind::Auto {
                CursorKind::Default
            } else {
                c
            };
        }
        if let Some(&leaf) = self
            .interaction
            .hovered_chain()
            .iter()
            .find(|&&id| store.is_live(id) && !is_node_display_none(store, id))
        {
            let c = self.effective_cursor(store, leaf);
            if c != CursorKind::Auto {
                return c;
            }
        }
        if let Some(&leaf) = self
            .interaction
            .active_chain()
            .iter()
            .find(|&&id| store.is_live(id) && !is_node_display_none(store, id))
        {
            let c = self.effective_cursor(store, leaf);
            if c != CursorKind::Auto {
                return c;
            }
        }
        CursorKind::Default
    }

    /// Zero-alloc ancestor-chain pointer move against `store`.
    #[inline]
    pub fn pointer_move_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> &[NodeId] {
        self.bump_interaction_epoch();
        let _ = self
            .interaction
            .pointer_move_with(target, |id| store.parent(id));
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    /// Zero-alloc ancestor-chain pointer down against `store`.
    #[inline]
    pub fn pointer_down_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> &[NodeId] {
        self.bump_interaction_epoch();
        let _ = self
            .interaction
            .pointer_down_with(target, |id| store.parent(id));
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    /// Zero-alloc ancestor-chain pointer up against `store`, returning `(clicked_node, dirty)`.
    #[inline]
    pub fn pointer_up_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> (Option<NodeId>, &[NodeId]) {
        self.bump_interaction_epoch();
        let (clicked, _) = self
            .interaction
            .pointer_up_with(target, |id| store.parent(id));
        let _ = self.sync_interaction_dirty(store);
        (clicked, self.interaction.last_dirty())
    }

    /// Zero-alloc pointer leave (preserves active capture).
    #[inline]
    pub fn pointer_leave_slice(&mut self) -> &[NodeId] {
        self.bump_interaction_epoch();
        self.interaction.pointer_leave_slice()
    }

    /// Zero-alloc pointer leave against `store`, syncing any affected inline paragraphs.
    #[inline]
    pub fn pointer_leave_in_store(&mut self, store: &NodeStore) -> &[NodeId] {
        self.bump_interaction_epoch();
        let _ = self.interaction.pointer_leave_slice();
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    /// Zero-alloc pointer cancel (clears capture, active, and hover).
    #[inline]
    pub fn pointer_cancel_slice(&mut self) -> &[NodeId] {
        self.bump_interaction_epoch();
        self.interaction.pointer_cancel_slice()
    }

    /// Zero-alloc pointer cancel against `store`, syncing any affected inline paragraphs.
    #[inline]
    pub fn pointer_cancel_in_store(&mut self, store: &NodeStore) -> &[NodeId] {
        self.bump_interaction_epoch();
        let _ = self.interaction.pointer_cancel_slice();
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    /// Zero-alloc `:drag-over` ancestor-chain update against `store`, syncing inline paragraphs.
    #[inline]
    pub fn set_drag_over_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> &[NodeId] {
        self.bump_interaction_epoch();
        let _ = self
            .interaction
            .set_drag_over_with(target, |id| store.parent(id));
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    /// Zero-alloc `:active` press clear against `store` (used on drag activation).
    #[inline]
    pub fn clear_active_in_store(&mut self, store: &NodeStore) -> &[NodeId] {
        self.bump_interaction_epoch();
        let _ = self.interaction.clear_active_slice();
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    /// Zero-alloc focus update with explicit modality (`Pointer` vs `Keyboard`).
    #[inline]
    pub fn set_focus_slice(
        &mut self,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) -> &[NodeId] {
        self.last_focus_transition = None;
        self.bump_interaction_epoch();
        self.interaction.set_focus(node_id, modality)
    }

    /// Zero-alloc focus update against `store`, syncing any affected inline paragraphs and
    /// capturing the focus anchor for deterministic post-commit unmount recovery.
    #[inline]
    pub fn set_focus_in_store(
        &mut self,
        store: &NodeStore,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) -> &[NodeId] {
        self.last_focus_transition = None;
        self.bump_interaction_epoch();
        let is_text = node_id.is_some_and(|id| nve_engine::is_text_entry_node(store, id));
        let _ = self.interaction.set_focus_ex(node_id, modality, is_text);
        if self.interaction.focused() == node_id {
            nve_engine::snapshot_focus_anchor(
                store,
                self.interaction.focus_anchor_mut(),
                node_id,
                modality,
                &mut self.focus_dfs_scratch,
            );
        }
        let _ = self.sync_interaction_dirty(store);
        self.interaction.last_dirty()
    }

    #[inline]
    pub fn interaction_move(&mut self, target: Option<NodeId>) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.pointer_move(target)
    }

    #[inline]
    pub fn interaction_down(&mut self, target: Option<NodeId>) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.pointer_down(target)
    }

    #[inline]
    pub fn interaction_up(&mut self, target: Option<NodeId>) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.pointer_up(target)
    }

    pub fn dispatch_pointer_move(&mut self, store: &NodeStore, x: f32, y: f32) -> Vec<NodeId> {
        let hit = self.hit_test_interaction(store, x, y);
        self.pointer_move_in_store(store, hit).to_vec()
    }

    pub fn dispatch_pointer_leave(&mut self) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.pointer_leave()
    }

    pub fn dispatch_pointer_down(&mut self, store: &NodeStore, x: f32, y: f32) -> Vec<NodeId> {
        let hit = self.hit_test_interaction(store, x, y);
        self.pointer_down_in_store(store, hit).to_vec()
    }

    pub fn dispatch_pointer_up(&mut self, store: &NodeStore, x: f32, y: f32) -> Vec<NodeId> {
        let hit = self.hit_test_interaction(store, x, y);
        self.pointer_up_in_store(store, hit).1.to_vec()
    }

    pub fn dispatch_pointer_cancel(&mut self) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.pointer_cancel_slice().to_vec()
    }

    pub fn dispatch_focus(
        &mut self,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.set_focus(node_id, modality).to_vec()
    }
}
