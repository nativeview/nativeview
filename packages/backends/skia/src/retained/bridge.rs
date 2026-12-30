//! `SkiaBackend` integration helpers bridging `NodeStore`/`HeadlessBackend`/`CompositorFrameHookList` into
//! [`super::CompositorScene`].

use nativeview_abi::NodeId;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

use nativeview_compositor::{HookOverrides, SceneSyncEnv, SyncCommitParams};

use super::{CompositorScene, SceneDirtyKind};
use crate::table_system::SkiaTableRegistry;
use crate::{DisplayList, SkiaBackend};

macro_rules! sync_env {
    ($self:expr, $store:expr) => {
        SceneSyncEnv {
            store: $store,
            layout_scene: $self.layout_tree.scene(),
            focused_node: $self.focused_node,
            frame_hooks: &$self.frame_hooks,
            plugins: $self.table_registry.retained(),
            plugin_epochs: &$self.plugin_epochs,
            base_plugin_epoch: $self.base_plugin_epoch,
        }
    };
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the retained local-space [`CompositorScene`].
    #[inline]
    pub fn scene(&self) -> &CompositorScene {
        &self.scene
    }

    /// Borrows `(scene, table_registry)` for rendering the scene with its plugins.
    #[inline]
    pub fn scene_paint_parts(&self) -> (&CompositorScene, &SkiaTableRegistry) {
        (&self.scene, &self.table_registry)
    }

    /// Materializes the retained [`CompositorScene`] into [`DisplayList`] on demand (for
    /// diagnostics, prerender inspection, and tests).
    pub fn materialize_display_list(&mut self) -> &DisplayList {
        self.scene
            .materialize_display_list(self.viewport.scale_factor, &mut self.display_list);
        &self.display_list
    }

    pub(crate) fn sync_scene_for_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        viewport_dirty: bool,
        layout_ran: bool,
        plugin_dirty_nodes: &[NodeId],
        plugin_base_epoch_changed: bool,
    ) -> SceneDirtyKind {
        let env = sync_env!(self, store);
        self.scene.sync_commit(
            &env,
            SyncCommitParams {
                changes,
                viewport: self.viewport,
                viewport_dirty,
                layout_ran,
                plugin_dirty_nodes,
                plugin_base_epoch_changed,
            },
            None,
        )
    }

    pub(crate) fn update_scene_scroll(&mut self, store: &NodeStore, scroll_id: NodeId, clamped_x: f32, clamped_y: f32) {
        if !self.scene.is_initialized() { return; }
        if !self.frame_hooks.is_empty() {
            let mut comp = std::mem::take(&mut self.motion_scratch);
            let mut paint = std::mem::take(&mut self.motion_paint_scratch);
            let mut param_dirty = std::mem::take(&mut self.param_dirty_scratch);
            comp.clear();
            paint.clear();
            param_dirty.clear();
            let scene = self.layout_tree.scene();
            let offsets_of = |id: NodeId| nativeview_compositor::scene_layout_offsets(scene, store, id);
            self.frame_hooks.on_scroll_with_offsets(store, scroll_id, clamped_x, clamped_y, &offsets_of, &mut comp, &mut paint);
            self.frame_hooks.take_param_dirty(&mut param_dirty);
            if !comp.is_empty() { self.update_scene_composite_nodes(store, &comp); }
            if !paint.is_empty() { self.update_scene_paint_nodes(store, &paint); }
            if !param_dirty.is_empty() {
                self.refresh_param_overrides(true);
                self.update_scene_plugin_epoch_nodes(store, &param_dirty);
            }
            self.motion_scratch = comp;
            self.motion_paint_scratch = paint;
            self.param_dirty_scratch = param_dirty;
        }
        let env = sync_env!(self, store);
        let _ = self.scene.update_scroll(&env, scroll_id, clamped_x, clamped_y);
        if !self.frame_hooks.is_empty() && self.frame_hooks.take_needs_full_sync() {
            self.sync_full_scene(store);
        }
    }

    pub(crate) fn update_scene_composite_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() {
            return;
        }
        let (mut refresh_overlays, mut is_laid_out) = (false, false);
        if self.layout_tree.scene().any_overlay_anchor_affected(store, nodes) {
            let any_tf_changed = nodes.iter().any(|&id| {
                let eff_tf = self
                    .frame_hooks
                    .resolve_transform(id, self.layout_tree.effective_transform(store, id))
                    .filter(|t| !t.is_identity());
                let prev_tf = self.scene.local_transform_for_node(id);
                prev_tf != eff_tf
            });
            if any_tf_changed {
                let frame_hooks = &self.frame_hooks;
                let scene = self.layout_tree.scene_mut();
                scene.clear_changed_rects();
                is_laid_out = scene.reconcile_overlays_with_transform(store, |id, base| {
                    frame_hooks.resolve_transform(id, base)
                });
                refresh_overlays = true;
            }
        }
        let env = sync_env!(self, store);
        if is_laid_out {
            self.scene.sync_layout_delta(&env, &[], None);
        }
        self.scene.update_composite_nodes(&env, nodes, refresh_overlays);
    }

    pub(crate) fn update_scene_paint_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() {
            return;
        }
        let env = sync_env!(self, store);
        self.scene.update_dirty_paint_nodes(&env, nodes, None);
    }

    pub(crate) fn update_scene_rect_override_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() || nodes.is_empty() {
            return;
        }
        let env = sync_env!(self, store);
        self.scene.update_rect_override_nodes(&env, nodes);
    }

    pub(crate) fn refresh_param_overrides(&mut self, force: bool) {
        if force
            || self.frame_hooks.has_param_overrides()
            || !self.table_registry.param_overrides_is_empty()
        {
            self.frame_hooks
                .collect_all_param_overrides(self.table_registry.param_overrides_mut());
        }
    }

    pub(crate) fn patch_scene_plugin_epoch_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if !self.scene.is_initialized() || nodes.is_empty() {
            return;
        }
        let env = sync_env!(self, store);
        self.scene.update_plugin_epoch_nodes(&env, nodes);
    }

    pub(crate) fn update_scene_plugin_epoch_nodes(&mut self, store: &NodeStore, nodes: &[NodeId]) {
        if nodes.is_empty() {
            return;
        }
        for &id in nodes {
            self.bump_plugin_epoch(id);
        }
        self.patch_scene_plugin_epoch_nodes(store, nodes);
    }

    /// What is anchored follows its anchor. Returns whether the contents of an overlay were laid out again, so that the
    /// retained scene needs a layout delta.
    fn follow_anchors(&mut self, store: &NodeStore) -> bool {
        let frame_hooks = &self.frame_hooks;
        let scene = self.layout_tree.scene_mut();
        let is_laid_out = scene.follow_anchors(store, |id, base| frame_hooks.resolve_transform(id, base));
        if is_laid_out || scene.layout_engine().has_in_tree_anchors() {
            let (mut moved, mut paint) = (std::mem::take(&mut self.motion_scratch), std::mem::take(&mut self.motion_paint_scratch));
            moved.clear();
            paint.clear();
            if !self.frame_hooks.is_empty() {
                self.notify_frame_hooks_after_layout(store, true, &mut moved, &mut paint);
                moved.clear();
            }
            if let Some(cr) = self.layout_tree.scene().changed_rects() { moved.extend_from_slice(cr); }
            self.frame_hooks.take_rect_dirty(&mut moved);
            if !moved.is_empty() { self.update_scene_rect_override_nodes(store, &moved); }
            (self.motion_scratch, self.motion_paint_scratch) = (moved, paint);
        }
        is_laid_out
    }

    /// What is anchored follows a container that has scrolled since the last commit.
    pub(crate) fn follow_scroll(&mut self, store: &NodeStore) {
        self.layout_tree.scene_mut().clear_changed_rects();
        if self.follow_anchors(store) && self.scene.is_initialized() {
            let env = sync_env!(self, store);
            self.scene.sync_layout_delta(&env, &[], None);
        }
    }

    pub(crate) fn sync_layout_delta(&mut self, store: &NodeStore, dirty_nodes: &[NodeId]) {
        if !self.scene.is_initialized() {
            self.sync_full_scene(store);
            return;
        }
        if !self.frame_hooks.is_empty() {
            let _ = self.follow_anchors(store);
        }
        let env = sync_env!(self, store);
        self.scene.sync_layout_delta(&env, dirty_nodes, None);
    }

    pub(crate) fn sync_full_scene(&mut self, store: &NodeStore) {
        let empty = ChangeSet::default();
        self.sync_scene_for_commit(store, &empty, true, true, &[], true);
    }
}

/// Complete cache-invalidation fingerprint for post-scene [`crate::PaintLayer`] subtree snapshots
/// (covering interaction state, fonts, plugins, animated frame hooks, `MediaEnv`, and scale).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubtreeCacheFingerprint {
    /// Live `:hover` / `:active` / `:focus` tracker epoch.
    pub interaction_epoch: u64,
    /// Monotonic [`nativeview_engine::InteractionTracker::revision`] (tracks direct tracker edits).
    pub interaction_revision: u64,
    /// Layout-affecting interaction epoch (`HAS_STATE_LAYOUT | BOX | DIRECTION | TYPOGRAPHY`).
    pub interaction_layout_epoch: u64,
    /// `@media` / `@container` responsive layout invalidation epoch.
    pub responsive_epoch: u64,
    /// Font / Dynamic Type / text-scale invalidation epoch.
    pub font_epoch: u64,
    /// Hash of `base_plugin_epoch` and per-node `plugin_epochs`.
    pub plugin_epoch_hash: u64,
    /// Keyed [`CompositorFrameHookList`] override epoch, if all active hooks report one.
    pub frame_hooks_epoch: Option<(nativeview_layout::HitOverrideSourceId, u64)>,
    /// `true` when at least one active frame hook reports no epoch (must re-snapshot every frame).
    pub has_unkeyed_frame_hooks: bool,
    /// Active [`nativeview_tables::media::MediaEnv`] (`dark_mode`, `reduced_motion`, `contrast`, etc.).
    pub media_env: nativeview_tables::media::MediaEnv,
    /// Active surface `(width.to_bits(), height.to_bits())`.
    pub viewport_bits: (u32, u32),
    /// Active surface `scale_factor.to_bits()`.
    pub scale_bits: u32,
}

/// Reusable subtree layout & compositor scratch owned by post-scene [`crate::PaintLayer`]s so
/// repeated subtree captures reuse existing Taffy and [`CompositorScene`] capacity.
pub struct SubtreeScratch {
    laid: nativeview_layout::LaidOutScene<nativeview_layout::TaffyStoreLayout>,
    scene: CompositorScene,
    dirty_scratch: Vec<NodeId>,
}

impl std::fmt::Debug for SubtreeScratch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubtreeScratch")
            .field("viewport", &self.scene.viewport_size())
            .finish()
    }
}

impl Default for SubtreeScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl SubtreeScratch {
    /// Creates a new reusable [`SubtreeScratch`] backed by the shared [`crate::CosmicTextEngine`].
    #[must_use]
    pub fn new() -> Self {
        let measurer = crate::CosmicTextEngine::shared()
            as std::sync::Arc<dyn nativeview_layout::TextMeasurer>;
        Self {
            laid: nativeview_layout::LaidOutScene::with_text_measurer(
                nativeview_layout::TaffyStoreLayout::new(),
                measurer,
            ),
            scene: CompositorScene::new(),
            dirty_scratch: Vec::new(),
        }
    }

    /// Borrows the captured [`CompositorScene`] rooted at `(0, 0)`.
    #[inline]
    pub fn scene(&self) -> &CompositorScene {
        &self.scene
    }

    /// Swaps the internal [`CompositorScene`] with `other` (preserving allocated capacities so
    /// `Send + Sync` paint layers can hold immutable snapshots lock-free with zero allocations).
    #[inline]
    pub fn swap_scene(&mut self, other: &mut CompositorScene) {
        std::mem::swap(&mut self.scene, other);
    }

    /// Borrows the laid-out [`nativeview_layout::LaidOutScene`] for reverse-paint-order hit queries.
    #[inline]
    pub fn laid_out(&self) -> &nativeview_layout::LaidOutScene<nativeview_layout::TaffyStoreLayout> {
        &self.laid
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns a zero-allocation [`SubtreeCacheFingerprint`] capturing every backend invalidation
    /// signal that can alter subtree layout, hit geometry, or painted output.
    #[must_use]
    pub fn subtree_cache_fingerprint(&self) -> SubtreeCacheFingerprint {
        let mut h = self.base_plugin_epoch ^ 0x9E37_79B9_7F4A_7C15;
        for (idx, &ep) in self.plugin_epochs.iter().enumerate() {
            if ep != 0 {
                h = h.rotate_left(13) ^ ((idx as u64).wrapping_mul(0x517C_C1B7_2722_0A95)) ^ ep;
            }
        }
        let frame_hooks_epoch = self.frame_hooks.overrides_epoch();
        SubtreeCacheFingerprint {
            interaction_epoch: self.layout_tree.scene().interaction_epoch(),
            interaction_revision: self.layout_tree.scene().interaction_tracker().revision(),
            interaction_layout_epoch: self.layout_tree.scene().interaction_layout_epoch(),
            responsive_epoch: self.layout_tree.scene().responsive_epoch(),
            font_epoch: self.text_engine.font_epoch(),
            plugin_epoch_hash: h,
            frame_hooks_epoch,
            has_unkeyed_frame_hooks: !self.frame_hooks.is_empty() && frame_hooks_epoch.is_none(),
            media_env: self.layout_tree.scene().media_env(),
            viewport_bits: (self.viewport.width.to_bits(), self.viewport.height.to_bits()),
            scale_bits: self.viewport.scale_factor.to_bits(),
        }
    }

    /// Hit-tests subtree-local `(local_x, local_y)` against `root` in a previously captured
    /// `scratch` using the engine's full transform-, rounded-clip-, `clip-path`-, and live
    /// [`CompositorFrameHookList`] (`HookOverrides`)-aware walker.
    pub fn hit_test_subtree_in_scratch(
        &self,
        store: &NodeStore,
        root: NodeId,
        local_x: f32,
        local_y: f32,
        scratch: &SubtreeScratch,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let origin = self
            .frame_hooks
            .resolve_rect(root, scratch.laid.layout_of(root))?;
        scratch.laid.hit_test_subtree_with_overrides(
            store,
            root,
            origin.x + local_x,
            origin.y + local_y,
            HookOverrides(&self.frame_hooks),
            accepts,
        )
    }

    /// Lays out and snapshots `root`'s live subtree into reusable `scratch` using this backend's
    /// text measurer, `MediaEnv`, `InteractionTracker`, `LeafMeasureHook`s, frame hooks, and table
    /// plugins. Set `opaque_root` to `true` only for engine-owned hidden off-screen slots (not
    /// lifted triggers or target nodes whose own opacity should be preserved).
    pub fn snapshot_subtree_into(
        &self,
        store: &NodeStore,
        root: NodeId,
        bounds: (f32, f32),
        fill_bounds: bool,
        opaque_root: bool,
        scratch: &mut SubtreeScratch,
    ) -> Option<nativeview_engine::LayoutRect> {
        scratch.laid.copy_hooks_from(self.layout_tree.scene());
        let _ = scratch.laid.set_media_env(self.layout_tree.scene().media_env());
        scratch.laid.interaction_tracker_mut().copy_from(self.layout_tree.scene().interaction_tracker());
        let interaction = self.layout_tree.scene().interaction_tracker();
        let rect = scratch.laid.layout_engine_mut().compute_subtree_layout(
            store,
            root,
            bounds,
            fill_bounds,
            self.viewport.scale_factor,
            Some(interaction),
        )?;
        scratch.laid.set_viewport(nativeview_engine::Viewport {
            width: rect.width.max(1.0),
            height: rect.height.max(1.0),
            scale_factor: self.viewport.scale_factor,
        });
        let env = SceneSyncEnv {
            store,
            layout_scene: &scratch.laid,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: self.table_registry.retained(),
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        scratch.scene.sync_subtree(&env, root, scratch.laid.viewport(), opaque_root)
    }

    /// Re-snapshots `root`'s already laid-out subtree inside `scratch` for paint-only interaction
    /// state changes (`:hover` / `:active` / `:focus`) without re-running Taffy layout (0-alloc),
    /// recompiling inline paragraphs affected by state transitions so `:hover`/`:active` text
    /// colors update live.
    pub fn resync_subtree_paint_into(
        &self,
        store: &NodeStore,
        root: NodeId,
        opaque_root: bool,
        scratch: &mut SubtreeScratch,
    ) -> Option<nativeview_engine::LayoutRect> {
        let src = self.layout_tree.scene().interaction_tracker();
        let prev = scratch.laid.interaction_tracker();
        scratch.dirty_scratch.clear();
        for &id in prev.hovered_chain().iter()
            .chain(prev.active_chain())
            .chain(prev.focus_chain())
            .chain(prev.drag_over_chain())
            .chain(src.hovered_chain())
            .chain(src.active_chain())
            .chain(src.focus_chain())
            .chain(src.drag_over_chain())
            .chain(src.last_dirty())
        {
            if prev.state(id) != src.state(id) && !scratch.dirty_scratch.contains(&id) {
                scratch.dirty_scratch.push(id);
            }
        }
        scratch.laid.interaction_tracker_mut().copy_from(src);
        if !scratch.dirty_scratch.is_empty() {
            let _ = scratch.laid.layout_engine_mut().sync_interaction_paragraphs(
                store,
                src,
                &scratch.dirty_scratch,
            );
        }
        let env = SceneSyncEnv {
            store,
            layout_scene: &scratch.laid,
            focused_node: self.focused_node,
            frame_hooks: &self.frame_hooks,
            plugins: self.table_registry.retained(),
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
        };
        scratch.scene.sync_subtree(&env, root, scratch.laid.viewport(), opaque_root)
    }

    /// Mirrors live interaction state into `scratch` without running Taffy layout or compositor
    /// sync (0-alloc helper for live hit-testing caches on paint-only interaction transitions).
    #[inline]
    pub fn sync_scratch_interaction_only(&self, scratch: &mut SubtreeScratch) {
        scratch
            .laid
            .interaction_tracker_mut()
            .copy_from(self.layout_tree.scene().interaction_tracker());
    }

    /// Lays out and snapshots `root`'s live subtree into a fresh [`CompositorScene`].
    pub fn snapshot_subtree(
        &self,
        store: &NodeStore,
        root: NodeId,
        bounds: (f32, f32),
        fill_bounds: bool,
        opaque_root: bool,
    ) -> Option<CompositorScene> {
        let mut scratch = SubtreeScratch::new();
        self.snapshot_subtree_into(store, root, bounds, fill_bounds, opaque_root, &mut scratch)?;
        Some(scratch.scene)
    }
}

/// Lays out and snapshots `root`'s live subtree directly from `store` into reusable `scratch`.
#[allow(clippy::too_many_arguments)]
pub fn snapshot_subtree_from_store_into(
    store: &NodeStore,
    root: NodeId,
    bounds: (f32, f32),
    fill_bounds: bool,
    opaque_root: bool,
    scale_factor: f32,
    is_dark: bool,
    scratch: &mut SubtreeScratch,
) -> Option<nativeview_engine::LayoutRect> {
    let media = nativeview_tables::media::MediaEnv { dark_mode: is_dark, ..Default::default() };
    let _ = scratch.laid.set_media_env(media);
    let rect = scratch.laid.layout_engine_mut().compute_subtree_layout(
        store,
        root,
        bounds,
        fill_bounds,
        scale_factor,
        None,
    )?;
    scratch.laid.set_viewport(nativeview_engine::Viewport {
        width: rect.width.max(1.0),
        height: rect.height.max(1.0),
        scale_factor,
    });
    let env = SceneSyncEnv::minimal(store, &scratch.laid, None);
    scratch.scene.sync_subtree(&env, root, scratch.laid.viewport(), opaque_root)
}

/// Lays out and snapshots the live subtree rooted at `root` directly from `store` using
/// [`nativeview_layout::TaffyStoreLayout`] and the shared [`crate::CosmicTextEngine`], without
/// requiring a live [`SkiaBackend`] (e.g. standalone popup layout or unit tests).
pub fn snapshot_subtree_from_store(
    store: &NodeStore,
    root: NodeId,
    bounds: (f32, f32),
    fill_bounds: bool,
    opaque_root: bool,
    scale_factor: f32,
    is_dark: bool,
) -> Option<CompositorScene> {
    let mut scratch = SubtreeScratch::new();
    snapshot_subtree_from_store_into(
        store,
        root,
        bounds,
        fill_bounds,
        opaque_root,
        scale_factor,
        is_dark,
        &mut scratch,
    )?;
    Some(scratch.scene)
}
