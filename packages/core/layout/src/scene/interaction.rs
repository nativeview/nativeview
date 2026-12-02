//! Interactive pseudo-state tracking (`:hover`, `:focus`, `:focus-visible`, `:active`,
//! `:disabled`), pointer capture, and ancestor-inheriting [`CursorKind`] resolution shared across
//! [`LaidOutScene`] consumers.

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore, ResolvedRow, ResourceId, Rgba, RowPatchView};
use nve_tables::interaction::{
    CursorKind, FocusModality, InteractionState,
};
use nve_tables::snapshots::{
    LayoutSnapshot, VisualSnapshot, apply_patch_view_to_layout, apply_patch_view_to_visual,
};
use nve_tables::tables::{
    DragDrop, InputKind, Interaction, Link, PointerCaptureMode, TextAlign, TextInput, Typography,
    Visual, paint_of_box,
};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::style_cascade::StyleCascade;
use super::{LaidOutScene, layout_snapshot_of, visual_snapshot_of};

/// One pseudo-state change (`*_in_store`): the nodes whose pseudo-state changed, and whether it
/// re-ran layout (paragraph `StateRules`, `StateRules` box patches, top-layer re-hoisting).
/// Retained hosts must sync layout changes (`changed_rects()` / incremental layout delta or full
/// scene resync) when `relayout` is set; otherwise repainting `dirty` suffices.
#[must_use]
#[derive(Debug, Clone, Copy)]
pub struct InteractionChange<'a> {
    pub dirty: &'a [NodeId],
    pub relayout: bool,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Feeds the tracker's last pseudo-state change to the engine (paragraph `StateRules`,
    /// `StateRules` `display` / `position` reflow, top-layer re-hoisting) and runs the engine's
    /// self-gated layout pass plus an overlay reconcile when anything was invalidated. Returns
    /// whether layout ran.
    pub(crate) fn sync_interaction_dirty(&mut self, store: &NodeStore) -> bool {
        let dirty = self.interaction.last_dirty();
        if dirty.is_empty() {
            return false;
        }
        let _ = self
            .layout
            .sync_interaction_paragraphs(store, &self.interaction, dirty);
        let relayout = self.recompute_layout(store);
        if relayout {
            self.reconcile_overlays_with_transform(store, |_, base| base);
        }
        relayout
    }

    /// Wraps the tracker's last change with whether it re-ran layout.
    #[inline]
    fn interaction_change(&mut self, store: &NodeStore) -> InteractionChange<'_> {
        let relayout = self.sync_interaction_dirty(store);
        InteractionChange {
            dirty: self.interaction.last_dirty(),
            relayout,
        }
    }

    #[inline]
    pub fn interaction_tracker(&self) -> &InteractionTracker {
        &self.interaction
    }

    /// Bumped on every pseudo-state change (pointer, focus, disabled, capture): state-rule
    /// results may differ since a caller last saw another value.
    #[inline]
    pub fn interaction_epoch(&self) -> u64 {
        self.interaction_epoch
    }

    /// The engine's [`StoreLayoutEngine::responsive_epoch`]: `@media` / `@container` results may
    /// differ since a caller last saw another value.
    #[inline]
    pub fn responsive_epoch(&self) -> u64 {
        self.layout.responsive_epoch()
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
        if !self.is_displayed(store, id) {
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
        // Visibility is decided by the cascaded stacking plan the hit test walks.
        store.is_live(id)
            && store.try_row::<DragDrop>(id).is_some_and(|d| !d.accept().is_empty())
    }

    /// Returns `true` when `id` is a live visible draggable source (`DragDrop::draggable == true`).
    #[inline]
    pub fn is_draggable_target(store: &NodeStore, id: NodeId) -> bool {
        // Visibility is decided by the cascaded stacking plan the hit test walks.
        store.is_live(id)
            && store.try_row::<DragDrop>(id).is_some_and(|d| d.draggable())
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

    /// Visits every [`RowPatchView`] overriding `id`'s base style in cascade order: matching
    /// `@media`, then `@container` rules (committed layout env), then state rules matching its
    /// current [`InteractionState`] (zero allocations up to 16 rules).
    pub fn visit_effective_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        mut f: impl FnMut(RowPatchView<'a>),
    ) {
        self.style_cascade().visit(store, id, |_, pv| f(pv));
    }

    /// Whether `id` is live and its cascaded `display` is not `none`.
    #[inline]
    pub fn is_displayed(&self, store: &NodeStore, id: NodeId) -> bool {
        store.is_live(id) && !self.style_cascade().effective_box(store, id).is_none()
    }

    /// The scene's single `base -> @media -> @container -> state` style cascade.
    #[inline]
    pub fn style_cascade(&self) -> StyleCascade<'_, L> {
        StyleCascade {
            responsive: &self.layout,
            interaction: Some(&self.interaction),
            inert: Some(&self.overlays),
        }
    }

    /// Resolves the effective [`VisualSnapshot`] for `id` with responsive and pseudo-state rules
    /// applied.
    pub fn effective_visual(&self, store: &NodeStore, id: NodeId) -> VisualSnapshot {
        let mut visual = visual_snapshot_of(store, id);
        self.visit_effective_patches(store, id, |pv| apply_patch_view_to_visual(pv, &mut visual));
        paint_of_box(store, id, visual)
    }

    /// Resolves both [`LayoutSnapshot`] and [`VisualSnapshot`] for `id` with responsive and
    /// pseudo-state rules applied.
    pub fn effective_layout_and_visual(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> (LayoutSnapshot, VisualSnapshot) {
        let mut layout = layout_snapshot_of(store, id);
        let mut visual = visual_snapshot_of(store, id);
        self.visit_effective_patches(store, id, |pv| {
            apply_patch_view_to_layout(pv, &mut layout);
            apply_patch_view_to_visual(pv, &mut visual);
        });
        (layout, paint_of_box(store, id, visual))
    }

    /// Resolves the effective `BackgroundFillRes` resource id for `id`, respecting responsive and
    /// state-rule patches (including solid `background` overrides clearing a base gradient).
    #[inline]
    pub fn effective_background_fill_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        let mut patched: Option<ResourceId> = None;
        self.visit_effective_patches(store, id, |pv| {
            if let Some(rid) = pv.get_res_id(Visual::BACKGROUND_FILL) {
                patched = Some(rid);
            } else if pv.get_prop(Visual::BACKGROUND).is_some() {
                patched = Some(ResourceId::NONE);
            }
        });
        match patched {
            Some(rid) => (!rid.is_none()).then_some(rid),
            None => store
                .try_row::<Visual>(id)
                .map(|v| v.background_fill())
                .filter(|rid| !rid.is_none()),
        }
    }

    /// Resolves inherited `(font_weight, text_align, text_color, font_size)` for `id` using
    /// branchless `ResolvedRow<Typography>` over `parent_text`, layered with responsive/state
    /// patches and an optional animated text color override.
    #[inline]
    pub fn resolve_text_style_fields(
        &self,
        store: &NodeStore,
        id: NodeId,
        style: &VisualSnapshot,
        parent_text: Option<(u16, TextAlign, Rgba, f32)>,
        color_hooked: bool,
    ) -> (u16, TextAlign, Rgba, f32) {
        let mut parent_row = ResolvedRow::<Typography>::root(store);
        if let Some((w, align, color, size)) = parent_text {
            parent_row.override_prop(Typography::COLOR, color);
            parent_row.override_prop(Typography::FONT_SIZE, size);
            parent_row.override_prop(Typography::FONT_WEIGHT, w);
            parent_row.override_prop(Typography::TEXT_ALIGN, align);
        }
        let resolved_typo = ResolvedRow::<Typography>::resolve(store, id, &parent_row);
        let typo = resolved_typo.get();
        let (mut color_ov, mut size_ov, mut weight_ov, mut align_ov) =
            (color_hooked, false, None, None);
        self.visit_effective_patches(store, id, |pv| {
            if pv.get_prop(Typography::COLOR).is_some() {
                color_ov = true;
            }
            if pv.get_prop(Typography::FONT_SIZE).is_some() {
                size_ov = true;
            }
            if let Some(w) = pv.get_prop(Typography::FONT_WEIGHT) {
                weight_ov = Some(w);
            }
            if let Some(a) = pv.get_prop(Typography::TEXT_ALIGN) {
                align_ov = Some(a);
            }
        });
        (
            weight_ov.unwrap_or_else(|| typo.font_weight()),
            align_ov.unwrap_or_else(|| typo.text_align()),
            if color_ov { Rgba::from(style.text_color) } else { typo.color() },
            if size_ov { style.font_size } else { typo.font_size() },
        )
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
        self.style_cascade()
            .patched(store, id, Interaction::CURSOR)
            .unwrap_or(base)
    }

    /// Resolves the effective [`CursorKind`] for `id` in a single `O(depth)` leaf-to-root walk,
    /// converting `Pointer` to `NotAllowed` whenever `id` or any ancestor is disabled.
    pub fn effective_cursor(&self, store: &NodeStore, id: NodeId) -> CursorKind {
        if !self.is_displayed(store, id) {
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
            .find(|&&id| self.is_displayed(store, id))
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
            .find(|&&id| self.is_displayed(store, id))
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
    ) -> InteractionChange<'_> {
        self.bump_interaction_epoch();
        let _ = self
            .interaction
            .pointer_move_with(target, |id| store.parent(id));
        self.interaction_change(store)
    }

    /// Zero-alloc ancestor-chain pointer down against `store`.
    #[inline]
    pub fn pointer_down_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> InteractionChange<'_> {
        self.bump_interaction_epoch();
        let _ = self
            .interaction
            .pointer_down_with(target, |id| store.parent(id));
        self.interaction_change(store)
    }

    /// Zero-alloc ancestor-chain pointer up against `store`, returning `(clicked_node, dirty)`.
    #[inline]
    pub fn pointer_up_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> (Option<NodeId>, InteractionChange<'_>) {
        self.bump_interaction_epoch();
        let (clicked, _) = self
            .interaction
            .pointer_up_with(target, |id| store.parent(id));
        (clicked, self.interaction_change(store))
    }

    /// Zero-alloc pointer leave (preserves active capture).
    #[inline]
    pub fn pointer_leave_slice(&mut self) -> &[NodeId] {
        self.bump_interaction_epoch();
        self.interaction.pointer_leave_slice()
    }

    /// Zero-alloc pointer leave against `store`, syncing any affected inline paragraphs.
    #[inline]
    pub fn pointer_leave_in_store(&mut self, store: &NodeStore) -> InteractionChange<'_> {
        self.bump_interaction_epoch();
        let _ = self.interaction.pointer_leave_slice();
        self.interaction_change(store)
    }

    /// Zero-alloc pointer cancel (clears capture, active, and hover).
    #[inline]
    pub fn pointer_cancel_slice(&mut self) -> &[NodeId] {
        self.bump_interaction_epoch();
        self.interaction.pointer_cancel_slice()
    }

    /// Zero-alloc pointer cancel against `store`, syncing any affected inline paragraphs.
    #[inline]
    pub fn pointer_cancel_in_store(&mut self, store: &NodeStore) -> InteractionChange<'_> {
        self.bump_interaction_epoch();
        let _ = self.interaction.pointer_cancel_slice();
        self.interaction_change(store)
    }

    /// Zero-alloc `:drag-over` ancestor-chain update against `store`, syncing inline paragraphs.
    #[inline]
    pub fn set_drag_over_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> InteractionChange<'_> {
        self.bump_interaction_epoch();
        let _ = self
            .interaction
            .set_drag_over_with(target, |id| store.parent(id));
        self.interaction_change(store)
    }

    /// Zero-alloc `:active` press clear against `store` (used on drag activation).
    #[inline]
    pub fn clear_active_in_store(&mut self, store: &NodeStore) -> InteractionChange<'_> {
        self.bump_interaction_epoch();
        let _ = self.interaction.clear_active_slice();
        self.interaction_change(store)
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
    ) -> InteractionChange<'_> {
        self.last_focus_transition = None;
        self.bump_interaction_epoch();
        let is_text = node_id.is_some_and(|id| nve_engine::is_text_entry_node(store, id));
        let _ = self.interaction.set_focus_ex(node_id, modality, is_text);
        if self.interaction.focused() == node_id {
            let mut anchor = core::mem::take(self.interaction.focus_anchor_mut());
            nve_engine::snapshot_focus_anchor(
                store,
                &super::cascade_of(&self.layout, &self.interaction),
                &mut anchor,
                node_id,
                modality,
                &mut self.focus_dfs_scratch,
            );
            *self.interaction.focus_anchor_mut() = anchor;
        }
        self.interaction_change(store)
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

    // Headless dispatch: layout already re-ran inside the scene when needed; there is no
    // retained scene to resync, so only the dirty nodes are returned.
    pub fn dispatch_pointer_move(&mut self, store: &NodeStore, x: f32, y: f32) -> Vec<NodeId> {
        let hit = self.hit_test_interaction(store, x, y);
        self.pointer_move_in_store(store, hit).dirty.to_vec()
    }

    pub fn dispatch_pointer_leave(&mut self) -> Vec<NodeId> {
        self.bump_interaction_epoch();
        self.interaction.pointer_leave()
    }

    pub fn dispatch_pointer_down(&mut self, store: &NodeStore, x: f32, y: f32) -> Vec<NodeId> {
        let hit = self.hit_test_interaction(store, x, y);
        self.pointer_down_in_store(store, hit).dirty.to_vec()
    }

    pub fn dispatch_pointer_up(&mut self, store: &NodeStore, x: f32, y: f32) -> Vec<NodeId> {
        let hit = self.hit_test_interaction(store, x, y);
        self.pointer_up_in_store(store, hit).1.dirty.to_vec()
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
