//! Interactive pseudo-state tracking (`:hover`, `:focus`, `:focus-visible`, `:active`,
//! `:disabled`), pointer capture, and ancestor-inheriting [`CursorKind`] resolution shared across
//! [`LaidOutScene`] consumers.

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore, ResolvedRow, ResourceId, Rgba, RowPatchView};
use nativeview_tables::interaction::{
    CursorKind, FocusModality, InteractionState, node_selectors_of, style_rules_of,
};
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_engine::snapshots::{
    LayoutSnapshot, VisualSnapshot, apply_patch_view_to_layout,
    apply_patch_view_to_visual_with_palette,
};
use nativeview_tables::tables::{
    DragDrop, Interaction, PointerCaptureMode, TextAlign, Typography, Visual,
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
    /// Nodes whose interaction pseudo-state changed during this transition.
    pub dirty: &'a [NodeId],
    /// `true` if the transition invalidated layout (`StateRules` box/paragraph/overlay changes).
    pub relayout: bool,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Feeds the tracker's last pseudo-state change to the engine (paragraph `StateRules`,
    /// `StateRules` `display` / `position` reflow, top-layer re-hoisting) and runs the engine's
    /// self-gated layout pass plus an overlay reconcile when anything was invalidated. Returns
    /// whether layout ran.
    pub(crate) fn sync_interaction_dirty(&mut self, store: &NodeStore) -> bool {
        if self.interaction.last_dirty().is_empty() {
            return false;
        }
        self.expand_dirty_group_descendants(store);
        let dirty = self.interaction.last_dirty();
        if self.interaction_epochs.record_incremental(store, dirty) {
            self.interaction_epoch = self.interaction_epoch.wrapping_add(1).max(1);
        }
        let _ = self
            .layout
            .sync_interaction_paragraphs(store, &self.interaction, dirty);
        let relayout = self.recompute_layout(store);
        let dirty = self.interaction.last_dirty();
        if dirty
            .iter()
            .any(|&id| super::state_rules_patch_direction(store, id))
        {
            self.scroll_bounds_cache.get_mut().invalidate_all();
        } else {
            let cascade = super::cascade_of(&self.layout, &self.interaction);
            let cache = self.scroll_bounds_cache.get_mut();
            for &id in dirty {
                if super::state_rules_patch_box(store, id) {
                    cache.invalidate_node_and_box_parent(store, id, |nid| {
                        cascade.display(store, nid)
                    });
                }
            }
        }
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

    /// Returns a shared reference to the scene's [`InteractionTracker`].
    #[inline]
    pub fn interaction_tracker(&self) -> &InteractionTracker {
        &self.interaction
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
        self.interaction_epochs.bump_all();
    }

    /// Returns a mutable reference to the scene's [`InteractionTracker`], bumping `interaction_epoch`.
    #[inline]
    pub fn interaction_tracker_mut(&mut self) -> &mut InteractionTracker {
        self.bump_interaction_epoch();
        self.scroll_bounds_cache.get_mut().invalidate_all();
        &mut self.interaction
    }

    /// Returns the current [`InteractionState`] pseudo-state bitflags for `node_id`.
    #[inline]
    pub fn interaction_state(&self, node_id: NodeId) -> InteractionState {
        self.interaction.state(node_id)
    }

    /// Returns the complete effective [`InteractionState`] for `node_id` (including semantic
    /// `Accessibility` states and nearest-`.group` ancestor `GROUP_*` states).
    #[inline]
    pub fn effective_interaction_state(
        &self,
        store: &NodeStore,
        node_id: NodeId,
    ) -> InteractionState {
        self.style_cascade()
            .effective_interaction_state(store, node_id)
    }

    /// Marks `id` disabled or enabled in the [`InteractionTracker`] (dropping `:active`, focus
    /// and every pointer capture on it), returning the dirty `NodeId`s.
    pub fn set_node_disabled(&mut self, id: NodeId, disabled: bool) -> &[NodeId] {
        self.bump_interaction_epoch();
        self.scroll_bounds_cache.get_mut().invalidate_all();
        self.interaction.set_disabled_slice(id, disabled)
    }

    /// Returns `true` when `id` or any ancestor up to root is disabled (via `Interaction::disabled`
    /// or [`InteractionTracker::is_disabled`]).
    #[inline]
    pub fn is_subtree_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = Some(id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else { break };
            if self.interaction.is_disabled(nid)
                || store.try_row::<Interaction>(nid).is_some_and(|i| i.disabled())
            {
                return true;
            }
            cur = store.parent(nid).filter(|&p| p != nid);
        }
        false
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
                || i.is_group()
                || i.is_peer()
                || i.disabled()
                || i.focusable()
                || i.capture_mode() != PointerCaptureMode::None
                || i.captures_text_keys()
                || i.tab_index().is_some()
        });
        let has_rules_or_sel = style_rules_of(store, id)
            .is_some_and(|r| r.summary_mask().has_any_state_dep())
            || node_selectors_of(store, id)
                .is_some_and(|s| s.group_name_key().is_some() || s.peer_name_key().is_some());
        let has_drag = store.try_row::<DragDrop>(id).is_some_and(|d| {
            d.draggable() || !d.accept().is_empty() || !d.listeners().is_empty()
        });
        has_inter
            || has_rules_or_sel
            || has_drag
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
    /// applied (resolving `WordOpKind::SemanticColor` live against `id`'s active `TokenPalette`).
    pub fn effective_visual(&self, store: &NodeStore, id: NodeId) -> VisualSnapshot {
        let mut visual = visual_snapshot_of(store, id);
        let palette = store.resolve_node_palette(id).map(|p| &p.colors);
        self.visit_effective_patches(store, id, |pv| {
            apply_patch_view_to_visual_with_palette(pv, palette, &mut visual);
        });
        if self.style_cascade().is_display_contents(store, id) { visual.without_box_paint() } else { visual }
    }

    /// Resolves both [`LayoutSnapshot`] and [`VisualSnapshot`] for `id` with responsive and
    /// pseudo-state rules applied (resolving `WordOpKind::SemanticColor` live against `id`'s active
    /// `TokenPalette`).
    pub fn effective_layout_and_visual(&self, store: &NodeStore, id: NodeId) -> (LayoutSnapshot, VisualSnapshot) {
        let mut layout = layout_snapshot_of(store, id);
        let mut visual = visual_snapshot_of(store, id);
        let palette = store.resolve_node_palette(id).map(|p| &p.colors);
        self.visit_effective_patches(store, id, |pv| {
            apply_patch_view_to_layout(pv, &mut layout);
            apply_patch_view_to_visual_with_palette(pv, palette, &mut visual);
        });
        let visual = if self.style_cascade().is_display_contents(store, id) { visual.without_box_paint() } else { visual };
        (layout, visual)
    }

    /// Resolves the effective `BoxShadows` resource id for `id`, respecting responsive and
    /// state-rule patches.
    #[inline]
    pub fn effective_box_shadows_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().box_shadows_res(store, id)
    }

    /// Resolves the effective `BoxShapeRes` resource id for `id`, respecting responsive and
    /// state-rule patches.
    #[inline]
    pub fn effective_clip_path_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().visual_res(store, id, Visual::CLIP_PATH, |v| v.clip_path())
    }

    /// Resolves the effective `filter` list resource id (`Visual::filter`) for `id`, respecting
    /// responsive and state-rule patches.
    #[inline]
    pub fn effective_filter_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().visual_res(store, id, Visual::FILTER, |v| v.filter())
    }

    /// Resolves the effective `backdrop-filter` list resource id (`Visual::backdrop_filter`).
    #[inline]
    pub fn effective_backdrop_filter_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().visual_res(store, id, Visual::BACKDROP_FILTER, |v| v.backdrop_filter())
    }

    /// Resolves the effective `mask-image` resource id (`Visual::mask_image`) for `id`, respecting
    /// responsive and state-rule patches.
    #[inline]
    pub fn effective_mask_image_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().visual_res(store, id, Visual::MASK_IMAGE, |v| v.mask_image())
    }

    /// Resolves the effective `BoxShapeRes` resource id for `id` (`Visual::border_shape`),
    /// respecting responsive and state-rule patches.
    #[inline]
    pub fn effective_border_shape_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().visual_res(store, id, Visual::BORDER_SHAPE, |v| v.border_shape())
    }

    /// Resolves the effective `TextHighlights` resource id (`Visual::text_highlights`) for `id`.
    #[inline]
    pub fn effective_text_highlights_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.style_cascade().visual_res(store, id, Visual::TEXT_HIGHLIGHTS, |v| v.text_highlights())
    }

    /// Dynamically composes a [`nativeview_tables::shape::RectShape`] from `(border_radius,
    /// corner_shape, corner_curve, corners_logical, border_shape)` in exact cascade order.
    #[inline]
    pub fn effective_composed_rect_shape(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> Option<nativeview_tables::shape::RectShape> {
        self.style_cascade().effective_composed_rect_shape(store, id)
    }

    /// Resolves the cascaded [`nativeview_tables::tables::BoxBorders`] for `id` (0 allocs).
    #[inline]
    pub fn effective_box_borders(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> Option<nativeview_tables::tables::BoxBorders> {
        self.style_cascade().effective_box_borders(store, id)
    }

    /// Resolves complete physical per-side borders and optional focus ring for `id` (0 allocs).
    #[inline]
    pub fn effective_resolved_box_borders(
        &self,
        store: &NodeStore,
        id: NodeId,
        visual: &VisualSnapshot,
    ) -> nativeview_tables::tables::ResolvedBoxBorders {
        self.style_cascade()
            .effective_resolved_box_borders(store, id, visual)
    }

    /// Resolves whether `id` shows scrollbars after applying cascaded `Scroll::SCROLLBARS` patches.
    #[inline]
    pub fn effective_shows_scrollbars(&self, store: &NodeStore, id: NodeId) -> bool {
        self.style_cascade().shows_scrollbars(store, id)
    }

    /// Resolves the effective `Scroll::fading_edge_length` in logical pixels (`>= 0.0`).
    #[inline]
    pub fn effective_fading_edge_length(&self, store: &NodeStore, id: NodeId) -> f32 {
        let mut len = store.try_row::<nativeview_tables::tables::Scroll>(id).map_or(0.0, |s| s.fading_edge_length());
        self.style_cascade().visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(nativeview_tables::tables::Scroll::FADING_EDGE_LENGTH) { len = v; }
        });
        if len.is_finite() && len > 0.0 { len } else { 0.0 }
    }

    /// Zero-allocation hit-test check against `id`'s cascaded `Visual::clip_path` (`true` if no
    /// clip-path is attached or local `(lx, ly)` lies inside the shape for `(w, h)`).
    #[inline]
    pub fn point_in_clip_path(&self, store: &NodeStore, id: NodeId, lx: f32, ly: f32, w: f32, h: f32) -> bool {
        point_in_box_shape(store, self.effective_clip_path_res(store, id), lx, ly, w, h)
    }

    /// Zero-allocation hit-test check against `id`'s effective `border_shape` (including
    /// concentric, squircle, bevel, scoop, notch, and RTL-mirrored composed rect shapes; `true`
    /// when no shape clips local `(lx, ly)` for `(w, h)`).
    #[inline]
    pub fn point_in_border_shape(&self, store: &NodeStore, id: NodeId, lx: f32, ly: f32, w: f32, h: f32) -> bool {
        if let Some(rect) = self.effective_composed_rect_shape(store, id) {
            return nativeview_engine::shape::rect_shape_contains_point(rect, lx, ly, w, h);
        }
        point_in_box_shape(store, self.effective_border_shape_res(store, id), lx, ly, w, h)
    }

    /// Zero-allocation hit-test check against `id`'s cascaded `Visual::mask_image` cutout holes.
    #[inline]
    pub fn point_in_mask_image(&self, store: &NodeStore, id: NodeId, lx: f32, ly: f32, w: f32, h: f32) -> bool {
        if !nativeview_tables::usage::mask_image_used() {
            return true;
        }
        self.effective_mask_image_res(store, id)
            .is_none_or(|rid| self.point_in_mask_image_res(store, rid, lx, ly, w, h))
    }

    #[inline]
    pub(crate) fn point_in_mask_image_res(&self, store: &NodeStore, rid: ResourceId, lx: f32, ly: f32, w: f32, h: f32) -> bool {
        store
            .resource::<nativeview_tables::tables::MaskImageRes>(rid)
            .is_none_or(|m| nativeview_engine::mask_image_view_contains_point(&m, lx, ly, w, h))
    }

    /// Resolves the effective `(left, top, right, bottom)` paragraph content insets using the CSS
    /// containing-block content-box width when laid out (falling back to `box_w` before layout).
    #[inline]
    pub fn paragraph_content_insets(&self, store: &NodeStore, id: NodeId, box_w: f32) -> (f32, f32, f32, f32) {
        let cascade = self.style_cascade();
        let basis = if self.layout.layout_of(id).is_some() {
            let vp_w = if self.viewport.width.is_finite() && self.viewport.width > 0.0 { self.viewport.width } else { box_w };
            cascade.containing_block_content_width(store, id, vp_w, |n| self.layout.layout_of(n).map(|r| r.width))
        } else { box_w };
        cascade.paragraph_content_insets(store, id, basis)
    }

    /// Resolves `(allow_x, allow_y)` permitted scroll axes for `id` through the full style cascade.
    #[inline]
    pub fn scroll_axes_allow(&self, store: &NodeStore, id: NodeId) -> (bool, bool) {
        self.style_cascade().scroll_axes_allow(store, id)
    }

    /// Resolves the effective `BackgroundFillRes` resource id for `id`, respecting responsive and
    /// state-rule patches (including solid `background` overrides clearing a base gradient).
    #[inline]
    pub fn effective_background_fill_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        let palette = store.resolve_node_palette(id).map(|p| &p.colors);
        let mut patched: Option<ResourceId> = None;
        self.visit_effective_patches(store, id, |pv| {
            if let Some(rid) = pv.get_res_id(Visual::BACKGROUND_FILL) {
                patched = Some(rid);
            } else if pv.get_prop_with_palette(Visual::BACKGROUND, palette).is_some() {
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

    /// Resolves inherited `(font_weight, text_align, text_color, font_size, font_variations)` for
    /// `id` using branchless `ResolvedRow<Typography>` over `parent_text`, layered with
    /// responsive/state patches and an optional animated text color override.
    #[inline]
    pub fn resolve_text_style_fields(
        &self,
        store: &NodeStore,
        id: NodeId,
        style: &VisualSnapshot,
        parent_text: Option<(u16, TextAlign, Rgba, f32, ResourceId)>,
        color_hooked: bool,
    ) -> (u16, TextAlign, Rgba, f32, ResourceId) {
        let mut parent_row = ResolvedRow::<Typography>::root(store);
        let parent_fv = if let Some((w, align, color, size, fv)) = parent_text {
            parent_row.override_prop(Typography::COLOR, color);
            parent_row.override_prop(Typography::FONT_SIZE, size);
            parent_row.override_prop(Typography::FONT_WEIGHT, w);
            parent_row.override_prop(Typography::TEXT_ALIGN, align);
            fv
        } else {
            ResourceId::NONE
        };
        let resolved_typo = ResolvedRow::<Typography>::resolve(store, id, &parent_row);
        let typo = resolved_typo.get();
        let mut fv = store
            .try_row::<Typography>(id)
            .filter(|t| t.is_font_variations_explicit())
            .map_or(parent_fv, |t| t.font_variations());
        let (mut color_ov, mut size_ov, mut weight_ov, mut align_ov) =
            (color_hooked, false, None, None);
        let palette = store.resolve_node_palette(id).map(|p| &p.colors);
        self.visit_effective_patches(store, id, |pv| {
            if pv.get_prop_with_palette(Typography::COLOR, palette).is_some() {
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
            if let Some(rid) = pv.get_res_id(Typography::FONT_VARIATIONS) {
                fv = rid;
            }
        });
        let base_color = if color_ov { Rgba::from(style.text_color) } else {
            store.semantic_color_bindings(id).and_then(|b| store.resolve_semantic_color(id, b.text_color)).map(Rgba::from).unwrap_or_else(|| typo.color())
        };
        (
            weight_ov.unwrap_or_else(|| typo.font_weight()),
            align_ov.unwrap_or_else(|| typo.text_align()),
            base_color,
            if size_ov { style.font_size } else { typo.font_size() },
            fv,
        )
    }

    fn local_cursor_of(&self, store: &NodeStore, id: NodeId) -> CursorKind {
        let inter = store.try_row::<Interaction>(id);
        let base_cursor = inter.map(|i| i.cursor()).unwrap_or(CursorKind::Auto);
        let captures_text = inter.is_some_and(|i| i.captures_text_keys());
        let base = if base_cursor == CursorKind::Auto && captures_text {
            CursorKind::Text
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
        if !self.is_displayed(store, id) { return CursorKind::Auto; }
        let mut cur = Some(id);
        let mut found: Option<CursorKind> = None;
        let mut disabled_seen = false;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else { break };
            if self.interaction.is_disabled(nid)
                || store.try_row::<Interaction>(nid).is_some_and(|i| i.disabled())
            {
                disabled_seen = true;
                if found == Some(CursorKind::Pointer) { return CursorKind::NotAllowed; }
            }
            if found.is_none() {
                let resolved = self.local_cursor_of(store, nid);
                if resolved != CursorKind::Auto {
                    if resolved != CursorKind::Pointer { return resolved; }
                    if disabled_seen { return CursorKind::NotAllowed; }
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

    /// Unit-test driver: moves (`press`: also presses) the mouse onto `target` (`None`: leaves)
    /// without geometry, then syncs the pseudo-state change like the resolver does.
    #[cfg(test)]
    pub(crate) fn hover_for_test(&mut self, store: &NodeStore, target: Option<NodeId>, press: bool) {
        use nativeview_engine::tracker::PointerKey;
        let _ = self.interaction.pointer_move_with(PointerKey::MOUSE, target, |id| store.parent(id));
        let _ = self.sync_interaction_dirty(store);
        if press {
            let _ = self.interaction.pointer_down_with(PointerKey::MOUSE, [0.0; 2], nativeview_abi::TimestampUs::ZERO, target, |id| store.parent(id));
            let _ = self.sync_interaction_dirty(store);
        }
    }

    /// Zero-alloc `:drag-over` ancestor-chain update against `store`, syncing inline paragraphs.
    #[inline]
    pub fn set_drag_over_in_store(
        &mut self,
        store: &NodeStore,
        target: Option<NodeId>,
    ) -> InteractionChange<'_> {
        let _ = self
            .interaction
            .set_drag_over_with(target, |id| store.parent(id));
        self.interaction_change(store)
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
        let is_text = node_id.is_some_and(|id| nativeview_engine::is_text_entry_node(store, id));
        let _ = self
            .interaction
            .set_focus_ex_with(node_id, modality, is_text, |id| store.parent(id));
        if self.interaction.focused() == node_id {
            let mut anchor = core::mem::take(self.interaction.focus_anchor_mut());
            nativeview_engine::snapshot_focus_anchor(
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
}

/// `true` when no `nv.res.box_shape` resource `rid` is attached or local `(lx, ly)` lies inside it
/// for a `(w, h)` box (zero-allocation).
#[inline]
fn point_in_box_shape(store: &NodeStore, rid: Option<ResourceId>, lx: f32, ly: f32, w: f32, h: f32) -> bool {
    rid.and_then(|rid| store.resource::<nativeview_tables::BoxShapeRes>(rid))
        .is_none_or(|s| nativeview_engine::shape::box_shape_view_contains_point(s, lx, ly, w, h))
}
