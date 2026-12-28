//! Subtree-scoped [`CompositorScene`] synchronization for detached/hoisted overlays (e.g.
//! context-menu previews and accessories) rendered through post-scene `PaintLayer`s.

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    SceneStackingStyleSource, ScopeKind, StackingOverrides, StackingStyleSource, StoreLayoutEngine,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::{is_closed_overlay, BlendMode, TextContent};
use nativeview_tables::transform::Transform2D;

use crate::chunks::{CHUNK_IS_REAL_SC, CHUNK_LIVE};
use crate::emit::helpers::get_or_alloc_chunk;
use crate::emit::{
    compute_inherit_hash, resolve_node_is_dark_color_scheme, resolve_node_is_rtl,
    resolve_top_layer_rtl_dark, SceneSyncEnv,
};
use crate::hooks::{
    is_node_display_contents_effective, is_node_display_none_effective, resolve_node_text_style,
    CompositorFrameHooks, CompositorPlugins, HookOverrides,
};
use crate::property_tree::{ChunkIdx, PropertyTrees};
use crate::CompositorScene;

struct OpaqueRootOverrides<'a, H: CompositorFrameHooks> {
    hooks: &'a H,
    root: NodeId,
    opaque_root: bool,
}

impl<H: CompositorFrameHooks> StackingOverrides for OpaqueRootOverrides<'_, H> {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        HookOverrides(self.hooks).resolve_transform(id, base)
    }

    #[inline]
    fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 {
        if self.opaque_root && id == self.root {
            1.0
        } else {
            HookOverrides(self.hooks).resolve_opacity(id, base)
        }
    }

    #[inline]
    fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        HookOverrides(self.hooks).clip_override(id)
    }

    #[inline]
    fn has_filter_override(&self, id: NodeId) -> bool {
        HookOverrides(self.hooks).has_filter_override(id)
    }

    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        HookOverrides(self.hooks).resolve_mix_blend_mode(id, base)
    }

    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        HookOverrides(self.hooks).has_mask_image_override(id)
    }

    #[inline]
    fn has_border_shape_override(&self, id: NodeId) -> bool {
        HookOverrides(self.hooks).has_border_shape_override(id)
    }
}

impl CompositorScene {
    /// Returns the committed local-space [`LayoutRect`] of live chunk `id`, if present.
    #[inline]
    pub fn node_rect(&self, id: NodeId) -> Option<LayoutRect> {
        let cidx = self.live_chunk_idx(id)?;
        let tf = self.props.transforms[cidx.index()];
        Some(LayoutRect {
            x: tf.base_x,
            y: tf.base_y,
            width: tf.width,
            height: tf.height,
        })
    }

    /// Synchronizes this scene to hold only the laid-out subtree rooted at `root`, translated so
    /// `root`'s box origin is `(0, 0)`.
    ///
    /// When `opaque_root` is `true`, `root`'s opacity is forced to `1.0` so off-screen native
    /// slots (`opacity: 0.0` before presentation commits) paint visibly.
    pub fn sync_subtree<L: StoreLayoutEngine, H: CompositorFrameHooks, P: CompositorPlugins>(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        root: NodeId,
        viewport: Viewport,
        opaque_root: bool,
    ) -> Option<LayoutRect> {
        self.clear();
        if !env.store.is_live(root)
            || is_node_display_none_effective(env.store, env.layout_scene, root)
        {
            return None;
        }
        let root_rect = env.frame_hooks.resolve_rect(root, env.layout_scene.layout_of(root))?;
        let origin_x = root_rect.x;
        let origin_y = root_rect.y;
        self.viewport_width = root_rect.width.max(1.0);
        self.viewport_height = root_rect.height.max(1.0);
        self.scale_factor = viewport.scale_factor;

        let (inherited_rtl, inherited_dark) =
            resolve_top_layer_rtl_dark(env.store, env.layout_scene, env.frame_hooks, root);
        self.walk_scratch.clear();
        self.walk_scratch.push((
            root,
            ChunkIdx::NONE,
            false,
            inherited_rtl,
            inherited_dark,
            false,
            None,
        ));

        let style_src = SceneStackingStyleSource::new(
            env.layout_scene.style_cascade(),
            OpaqueRootOverrides { hooks: env.frame_hooks, root, opaque_root },
        );
        let mut root_chunk = ChunkIdx::NONE;

        while let Some((
            id,
            parent_chunk,
            inherited_hidden,
            cur_rtl,
            cur_dark,
            ancestor_changed,
            parent_text,
        )) = self.walk_scratch.pop()
        {
            if env.store.is_inline(id)
                || is_node_display_none_effective(env.store, env.layout_scene, id)
                || (id != root && is_closed_overlay(env.store, id))
            {
                continue;
            }
            if id != root && is_node_display_contents_effective(env.store, env.layout_scene, id) {
                let mut style = env.layout_scene.effective_visual(env.store, id);
                env.frame_hooks.apply_visual(id, &mut style);
                let eff_hidden = style_src.visibility_hidden(env.store, id, inherited_hidden);
                let is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, id, cur_rtl);
                let is_dark = resolve_node_is_dark_color_scheme(&style, cur_dark);
                let resolved_text = resolve_node_text_style(
                    env.store,
                    env.layout_scene,
                    env.frame_hooks,
                    id,
                    &style,
                    parent_text,
                );
                for &child_id in env.store.children(id).iter().rev() {
                    self.walk_scratch.push((
                        child_id,
                        parent_chunk,
                        eff_hidden,
                        is_rtl,
                        is_dark,
                        ancestor_changed,
                        Some(resolved_text),
                    ));
                }
                continue;
            }

            let Some(mut base_rect) =
                env.frame_hooks.resolve_rect(id, env.layout_scene.layout_of(id))
            else {
                continue;
            };
            base_rect.x -= origin_x;
            base_rect.y -= origin_y;

            let (cidx, _) = get_or_alloc_chunk(
                id,
                parent_chunk,
                &mut self.node_to_chunk,
                &mut self.chunks,
                &mut self.free_chunks,
                &mut self.props,
                &mut self.arenas,
            );
            if id == root {
                root_chunk = cidx;
            }

            let mut meta = self.chunks[cidx.index()];
            meta.flags |= CHUNK_LIVE;
            meta.set_pos_display(
                style_src.position_of(env.store, id),
                style_src.display_of(env.store, id),
            );
            meta.set_has_text_split(
                env.store.has::<TextContent>(id) || env.plugins.has_foreground_on(env.store, id),
            );

            let mut style = env.layout_scene.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);
            if opaque_root && id == root {
                style.opacity = 1.0;
            }

            let mut tf_node = self.props.transforms[cidx.index()];
            let mut clip_node = self.props.clips[cidx.index()];
            let mut effect_node = self.props.effects[cidx.index()];
            let next_local_tf = env.fill_property_nodes(
                id,
                base_rect,
                inherited_hidden,
                &style,
                &mut tf_node,
                &mut clip_node,
                &mut effect_node,
                &mut self.props,
            );
            if opaque_root && id == root {
                effect_node.opacity = 1.0;
            }
            PropertyTrees::set_transform_slot(
                &mut self.props.transform_slots,
                &mut self.props.free_transform_slots,
                &mut tf_node,
                next_local_tf,
            );
            self.props.transforms[cidx.index()] = tf_node;
            self.props.clips[cidx.index()] = clip_node;
            self.props.effects[cidx.index()] = effect_node;

            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_scene,
                env.frame_hooks,
                id,
                &style,
                parent_text,
            );
            let is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, id, cur_rtl);
            let is_dark = resolve_node_is_dark_color_scheme(&style, cur_dark);
            meta.set_is_rtl(is_rtl);
            meta.set_is_dark_color_scheme(is_dark);
            meta.resolved_text = resolved_text;
            meta.child_inherit_hash =
                compute_inherit_hash(resolved_text, effect_node.effective_hidden, is_rtl, is_dark);

            env.emit_chunk_local_ops(
                id,
                tf_node.width,
                tf_node.height,
                &style,
                resolved_text,
                effect_node.effective_hidden,
                &mut self.arenas,
                &mut meta,
            );
            self.chunks[cidx.index()] = meta;

            let stack = &mut self.walk_scratch;
            let hidden = effect_node.effective_hidden;
            env.store.for_each_box_child_rev(id, |child_id| {
                stack.push((
                    child_id,
                    cidx,
                    hidden,
                    is_rtl,
                    is_dark,
                    ancestor_changed,
                    Some(resolved_text),
                ));
            });
        }

        self.stacking.build_from_root(env.store, root, &style_src);
        for meta in &mut self.chunks {
            meta.flags &= !CHUNK_IS_REAL_SC;
        }
        for i in 0..self.stacking.scopes.len() {
            let sc = self.stacking.scopes[i];
            if sc.kind == ScopeKind::RealStackingContext
                && let Some(cidx) = self.live_chunk_idx(sc.node_id)
            {
                self.chunks[cidx.index()].flags |= CHUNK_IS_REAL_SC;
            }
        }
        self.rebuild_scope_bands();
        self.root = root_chunk.is_some().then_some(root_chunk);
        self.initialized = true;
        Some(LayoutRect {
            x: 0.0,
            y: 0.0,
            width: root_rect.width,
            height: root_rect.height,
        })
    }
}
