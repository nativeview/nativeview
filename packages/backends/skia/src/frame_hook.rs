//! [`SkiaBackend`] integration for renderer-neutral [`CompositorFrameHook`]s from
//! `nativeview-compositor`.

use nativeview_compositor::{node_targets, CompositorFrameHook};
use nativeview_engine::LayoutRect;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore};
use nativeview_engine::semantics::is_subtree_closed_overlay;
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::transform::Transform2D;

use crate::SkiaBackend;

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Installs a per-frame animation hook (e.g. `nativeview_motion_skia::MotionDriver`).
    pub fn register_frame_hook<H: CompositorFrameHook>(&mut self, hook: H) -> &mut Self {
        hook.register_tables();
        self.frame_hooks.register(hook);
        self
    }

    /// Whether any hook still animates (`false` lets the host's display link sleep at 0% idle CPU).
    #[inline]
    pub fn needs_next_frame(&self) -> bool {
        self.frame_hooks.needs_next_frame() || self.has_active_scroll_physics()
    }

    /// Applies the reduce-animations preference to every hook and updates `MediaEnv::reduced_motion`,
    /// re-evaluating conditional `motion-reduce:` / `motion-safe:` rules and updating the retained
    /// scene when values changed.
    pub fn set_reduce_animations(&mut self, store: &NodeStore, reduced: bool) {
        let mut env = self.layout_tree.scene().media_env();
        let media_changed = env.reduced_motion != reduced;
        if media_changed {
            env.reduced_motion = reduced;
            self.set_media_env(env);
        }
        if self
            .layout_tree
            .scene_mut()
            .set_scroll_reduced_motion(reduced)
        {
            self.sync_scroll_physics_nodes(store, true);
        }
        let mut composite_dirty = std::mem::take(&mut self.motion_scratch);
        let mut paint_dirty = std::mem::take(&mut self.motion_paint_scratch);
        let mut rect_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        let mut param_dirty = std::mem::take(&mut self.param_dirty_scratch);
        composite_dirty.clear();
        paint_dirty.clear();
        rect_dirty.clear();
        param_dirty.clear();
        let (mut changed, mut needs_full) = self.frame_hooks.set_reduce_animations_collecting(
            store,
            reduced,
            &mut composite_dirty,
            &mut paint_dirty,
            &mut rect_dirty,
            &mut param_dirty,
        );
        if media_changed && !self.frame_hooks.is_empty() {
            let before_epoch = self.frame_hooks.overrides_epoch();
            let scene = self.layout_tree.scene();
            let targets = |id| node_targets(scene, store, id);
            let cascade = scene.style_cascade();
            let erased: nativeview_compositor::StyleCascade<'_> =
                nativeview_compositor::StyleCascade {
                    responsive: cascade.responsive,
                    interaction: cascade.interaction,
                    inert: cascade.inert,
                };
            let empty = nativeview_store::ChangeSet::default();
            self.frame_hooks
                .after_commit_with_cascade(store, &empty, &targets, &erased);
            self.frame_hooks.take_param_dirty(&mut param_dirty);
            if self.frame_hooks.overrides_epoch() != before_epoch {
                changed = true;
                needs_full = true;
            }
        }
        if !param_dirty.is_empty() || (changed && needs_full) {
            self.refresh_param_overrides(true);
        }
        if changed || !param_dirty.is_empty() {
            if needs_full {
                for &id in &param_dirty {
                    self.bump_plugin_epoch(id);
                }
                self.sync_full_scene(store);
            } else {
                if !composite_dirty.is_empty() {
                    self.update_scene_composite_nodes(store, &composite_dirty);
                }
                if !paint_dirty.is_empty() {
                    self.update_scene_paint_nodes(store, &paint_dirty);
                }
                if !rect_dirty.is_empty() {
                    self.update_scene_rect_override_nodes(store, &rect_dirty);
                }
                if !param_dirty.is_empty() {
                    self.update_scene_plugin_epoch_nodes(store, &param_dirty);
                }
            }
        }
        self.motion_scratch = composite_dirty;
        self.motion_paint_scratch = paint_dirty;
        self.plugin_dirty_scratch = rect_dirty;
        self.param_dirty_scratch = param_dirty;
    }

    /// Effective visual of `node` including in-flight animated values.
    pub fn animated_style(&self, store: &NodeStore, node: NodeId) -> Option<VisualSnapshot> {
        if !store.is_live(node) {
            return None;
        }
        let mut style = self.layout_tree.effective_visual(store, node);
        self.frame_hooks.apply_visual(node, &mut style);
        Some(style)
    }

    /// Effective 2D transform of `node` including in-flight animated overrides.
    pub fn animated_transform(&self, store: &NodeStore, node: NodeId) -> Option<Transform2D> {
        if !store.is_live(node) {
            return None;
        }
        self.frame_hooks
            .resolve_transform(node, self.layout_tree.effective_transform(store, node))
            .or(Some(Transform2D::IDENTITY))
    }

    /// Effective non-identity 2D transform of `node` including any in-flight animated override.
    #[inline]
    pub fn effective_transform(&self, store: &NodeStore, node: NodeId) -> Option<Transform2D> {
        let base = self.layout_tree.effective_transform(store, node);
        self.frame_hooks
            .resolve_transform(node, base)
            .filter(|tf| !tf.is_identity())
    }

    /// Advances every hook by `dt_s`, applying zero-alloc composite or incremental paint updates
    /// when values changed; returns whether another frame is needed.
    pub fn advance_animations(&mut self, store: &NodeStore, dt_s: f32) -> bool {
        self.advance_animations_tracking(store, dt_s, None).0
    }

    /// Like [`Self::advance_animations`], optionally recording deduplicated nodes whose effective
    /// transform changed (including settling back to [`Transform2D::IDENTITY`]) into
    /// `transform_dirty` and returning `(still_animating, needs_full_sync)`.
    pub fn advance_animations_tracking(
        &mut self,
        store: &NodeStore,
        dt_s: f32,
        transform_dirty: Option<&mut Vec<NodeId>>,
    ) -> (bool, bool) {
        let mut composite_dirty = std::mem::take(&mut self.motion_scratch);
        let mut paint_dirty = std::mem::take(&mut self.motion_paint_scratch);
        let mut rect_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        let mut param_dirty = std::mem::take(&mut self.param_dirty_scratch);
        composite_dirty.clear();
        paint_dirty.clear();
        rect_dirty.clear();
        param_dirty.clear();
        let (stepped, needs_full) = self.frame_hooks.advance_collecting(
            dt_s,
            &mut composite_dirty,
            &mut paint_dirty,
            &mut rect_dirty,
            &mut param_dirty,
        );
        if !param_dirty.is_empty() || (stepped && needs_full) {
            self.refresh_param_overrides(true);
        }
        if stepped {
            if needs_full {
                for &id in &param_dirty {
                    self.bump_plugin_epoch(id);
                }
                self.sync_full_scene(store);
            } else {
                if !composite_dirty.is_empty() {
                    if let Some(out) = transform_dirty {
                        for &id in &composite_dirty {
                            let prev_tf = self.scene.local_transform_for_node(id);
                            let next_tf = self.effective_transform(store, id);
                            if prev_tf != next_tf && !out.contains(&id) {
                                out.push(id);
                            }
                        }
                    }
                    self.update_scene_composite_nodes(store, &composite_dirty);
                }
                if !paint_dirty.is_empty() {
                    self.update_scene_paint_nodes(store, &paint_dirty);
                }
                if !rect_dirty.is_empty() {
                    self.update_scene_rect_override_nodes(store, &rect_dirty);
                }
                if !param_dirty.is_empty() {
                    self.update_scene_plugin_epoch_nodes(store, &param_dirty);
                }
            }
        }
        let still_animating = self.frame_hooks.needs_next_frame();
        self.motion_scratch = composite_dirty;
        self.motion_paint_scratch = paint_dirty;
        self.plugin_dirty_scratch = rect_dirty;
        self.param_dirty_scratch = param_dirty;
        (still_animating, stepped && needs_full)
    }

    pub(crate) fn notify_frame_hooks_after_layout(
        &mut self,
        store: &NodeStore,
        scroll_only: bool,
        comp: &mut Vec<NodeId>,
        paint: &mut Vec<NodeId>,
    ) {
        if self.frame_hooks.is_empty() {
            return;
        }
        let scene = self.layout_tree.scene();
        let layout_of = |id: NodeId| -> Option<LayoutRect> {
            if !store.is_connected(id)
                || store.is_inline(id)
                || nativeview_compositor::is_subtree_display_none_effective(store, scene, id)
                || is_subtree_closed_overlay(store, id)
                || nativeview_compositor::is_node_display_contents_effective(store, scene, id)
            {
                return None;
            }
            scene.layout_of(id)
        };
        let scroll_of = |id: NodeId| {
            scene
                .scroll_container_state(store, id)
                .map(|c| (c, scene.scroll_offset(id)))
        };
        let offsets_of = |id: NodeId| nativeview_compositor::scene_layout_offsets(scene, store, id);
        self.frame_hooks.after_layout_with_offsets(
            store,
            &layout_of,
            &scroll_of,
            &offsets_of,
            scroll_only,
            comp,
            paint,
        );
    }

    pub(crate) fn sync_frame_hooks(&mut self, store: &NodeStore, dirty: &[NodeId]) {
        if self.frame_hooks.is_empty() {
            return;
        }
        let scene = self.layout_tree.scene();
        let targets = |id| node_targets(scene, store, id);
        let cascade = scene.style_cascade();
        let erased: nativeview_compositor::StyleCascade<'_> = nativeview_compositor::StyleCascade {
            responsive: cascade.responsive,
            interaction: cascade.interaction,
            inert: cascade.inert,
        };
        self.frame_hooks
            .sync_nodes_with_cascade(store, dirty, &targets, &erased);
    }
}
