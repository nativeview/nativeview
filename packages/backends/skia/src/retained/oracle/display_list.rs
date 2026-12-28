//! Ground-truth `#[cfg(test)]` display-list oracle driven from a freshly built [`StackingPlan`].
//!
//! Independently resolves inherited typography, visibility, clips, scrolls, transforms, opacity,
//! CSS 2.1 Appendix E stacking order, and top-layer overlays directly from `&NodeStore` without
//! touching [`crate::CompositorScene`], verifying incremental sync pixel-for-pixel.

use nativeview_abi::NodeId;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    ClipScrollIdx, ItemPaintPhase, ScopeIdx, ScopeKind, StackingBucket, StackingPlan,
    StoreLayoutEngine,
};
use nativeview_store::NodeStore;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::BoxShape;
use nativeview_tables::tables::{
    is_translucent_opacity, BackfaceVisibility, CornerCurve, FadingEdgeExtents, TextContent,
    TransformStyle,
};
use nativeview_tables::transform::{Mat4, Transform2D};

use nativeview_compositor::hooks::for_each_scrollbar_thumb_rtl;
use nativeview_compositor::{
    is_node_display_none_effective, outline_outset_px_of, ResolvedChunkText,
};
use nativeview_layout::{intersect_rects, intersects_clip};

use super::node_ops::resolve_tree_typography;
use nativeview_compositor::CompositorFrameHookList;
use crate::retained::CompositorStackingStyleSource;
use crate::table_system::SkiaTableRegistry;
use crate::{DisplayList, PaintOp, SkiaBackend};

pub(super) struct OracleCtx<'a, L: StoreLayoutEngine> {
    pub(super) store: &'a NodeStore,
    pub(super) layout_tree: &'a HeadlessBackend<L>,
    pub(super) focused_node: Option<NodeId>,
    pub(super) frame_hooks: &'a CompositorFrameHookList,
    pub(super) table_registry: &'a SkiaTableRegistry,
    pub(super) plugin_epochs: &'a [u64],
    pub(super) base_plugin_epoch: u64,
    pub(super) plan: StackingPlan,
    pub(super) resolved_text: Vec<ResolvedChunkText>,
    pub(super) ops: &'a mut Vec<PaintOp>,
    depth_markers: Vec<usize>,
    clips: Vec<OracleClipEntry>,
    tf_stack: Vec<(Mat4, bool, bool)>,
    root_clip: LayoutRect,
}

#[derive(Clone, Copy)]
struct OracleClipEntry {
    cs_idx: ClipScrollIdx,
    pushed_clip: bool,
    pushed_border_shape_clip: bool,
    pushed_fading_edge: bool,
    offset_after: (f32, f32),
    clip_after: LayoutRect,
    empty_clip: bool,
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Compiles a fresh ground-truth [`DisplayList`] directly from `store`.
    pub(crate) fn rebuild_display_list(&mut self, store: &NodeStore) -> &DisplayList {
        let mut ops = std::mem::take(&mut self.display_list.ops);
        ops.clear();
        if store.is_live(NodeId::ROOT) {
            self.emit_oracle(store, &mut ops);
        }
        self.display_list.ops = ops;
        &self.display_list
    }

    fn emit_oracle(&self, store: &NodeStore, ops: &mut Vec<PaintOp>) {
        let (layout_tree, frame_hooks, viewport) = (&self.layout_tree, &self.frame_hooks, self.viewport);
        let style_src = CompositorStackingStyleSource::new(layout_tree.scene(), frame_hooks);
        let mut plan = StackingPlan::default();
        plan.build(store, layout_tree.scene().open_overlays(), &[], &style_src);

        let mut resolved_text = vec![ResolvedChunkText::default(); store.capacity()];
        resolve_tree_typography(store, layout_tree, frame_hooks, NodeId::ROOT, None, &mut resolved_text, true);
        for ro in layout_tree.scene().open_overlays() {
            if store.is_live(ro.node) && !is_node_display_none_effective(store, layout_tree.scene(), ro.node) {
                resolve_tree_typography(store, layout_tree, frame_hooks, ro.node, None, &mut resolved_text, false);
            }
        }

        let root_clip = LayoutRect {
            x: 0.0,
            y: 0.0,
            width: viewport.width.max(1.0),
            height: viewport.height.max(1.0),
        };

        let mut ctx = OracleCtx {
            store,
            layout_tree,
            focused_node: self.focused_node,
            frame_hooks,
            table_registry: &self.table_registry,
            plugin_epochs: &self.plugin_epochs,
            base_plugin_epoch: self.base_plugin_epoch,
            plan,
            resolved_text,
            ops,
            depth_markers: Vec::with_capacity(32),
            clips: Vec::with_capacity(32),
            tf_stack: Vec::with_capacity(16),
            root_clip,
        };

        if let Some(root_scope) = ctx.plan.root {
            ctx.emit_scope(root_scope, false);
            ctx.transition_clips(ClipScrollIdx::NONE, false);
        }

        let tl_count = ctx.plan.top_layers.len();
        for i in 0..tl_count {
            let tl = ctx.plan.top_layers[i];
            if let Some(color) = tl.backdrop {
                ctx.ops.push(PaintOp::FillRoundedRect {
                    rect: ctx.root_clip,
                    radius: 0.0,
                    color,
                });
            }
            ctx.emit_scope(tl.scope, false);
            ctx.transition_clips(ClipScrollIdx::NONE, false);
        }
    }
}

impl<L: StoreLayoutEngine> OracleCtx<'_, L> {
    #[inline]
    fn current_clip_idx(&self) -> ClipScrollIdx {
        self.clips.last().map_or(ClipScrollIdx::NONE, |e| e.cs_idx)
    }

    #[inline]
    pub(super) fn current_offset(&self) -> (f32, f32) {
        self.clips.last().map_or((0.0, 0.0), |e| e.offset_after)
    }

    #[inline]
    pub(super) fn current_clip_rect(&self) -> LayoutRect {
        self.clips.last().map_or(self.root_clip, |e| e.clip_after)
    }

    #[inline]
    pub(super) fn is_clipped_empty(&self) -> bool {
        self.clips.last().is_some_and(|e| e.empty_clip)
    }

    fn push_clip_op(&mut self, rect: LayoutRect, radius: f32, curve: CornerCurve) {
        self.depth_markers.push(self.ops.len());
        if curve == CornerCurve::Continuous && radius > 0.0 {
            self.ops.push(PaintOp::PushContinuousClip { rect, radius });
        } else {
            self.ops.push(PaintOp::PushClip { rect, radius });
        }
    }

    fn pop_clip_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopClip);
            }
        }
    }

    fn push_border_shape_clip_op(
        &mut self,
        rect: LayoutRect,
        shape: nativeview_tables::shape::BoxShape,
        border_width: f32,
    ) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushBorderShapeClip { rect, shape, border_width });
    }

    fn pop_border_shape_clip_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 { self.ops.pop(); } else { self.ops.push(PaintOp::PopBorderShapeClip); }
        }
    }

    fn push_fading_edge_op(&mut self, rect: LayoutRect, edges: FadingEdgeExtents) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushFadingEdge { rect, edges });
    }

    fn pop_fading_edge_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 { self.ops.pop(); } else { self.ops.push(PaintOp::PopFadingEdge); }
        }
    }

    fn push_clip_path_op(&mut self, rect: LayoutRect, shape: BoxShape) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushClipPath { rect, shape });
    }

    fn pop_clip_path_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopClipPath);
            }
        }
    }

    fn push_filter_op(&mut self, stages: FilterStages) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushFilter(stages));
    }

    fn pop_filter_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopFilter);
            }
        }
    }

    fn push_opacity_op(&mut self, alpha: f32) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::SaveOpacity(alpha));
    }

    fn pop_opacity_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::Restore);
            }
        }
    }

    fn push_tf_op(&mut self, matrix: [f32; 6]) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushTransform { matrix });
    }

    fn push_tf_3d_op(&mut self, matrix: [f32; 16]) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushTransform3D { matrix });
    }

    fn pop_tf_op(&mut self) {
        if let Some(m) = self.depth_markers.pop() {
            if self.ops.len() == m + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopTransform);
            }
        }
    }

    fn box_rect_and_delta(&self, id: NodeId, is_top_layer: bool, is_sticky: bool) -> Option<(LayoutRect, (f32, f32))> {
        let mut rect = self.layout_tree.layout_of(id)?;
        if is_top_layer && let Some(ro) = self.layout_tree.scene().resolved_overlay(id) {
            let delta = (ro.origin_x - rect.x, ro.origin_y - rect.y);
            rect.width = ro.width;
            rect.height = ro.height;
            return Some((rect, delta));
        }
        let delta = if is_sticky {
            self.layout_tree.compute_sticky_delta(self.store, id)
        } else {
            (0.0, 0.0)
        };
        Some((rect, delta))
    }

    /// Owner box of clip scope `cs_idx` (enclosing-offset relative), its sticky/top-layer delta,
    /// and the scroll shift it applies to descendants.
    fn clip_step(&self, cs_idx: ClipScrollIdx) -> (LayoutRect, (f32, f32), (f32, f32)) {
        let cs = self.plan.clips[cs_idx.index()];
        let (owner_rect, delta) = self
            .box_rect_and_delta(cs.owner, cs.is_top_layer(), cs.is_sticky())
            .unwrap_or((LayoutRect::default(), (0.0, 0.0)));
        let shift = if cs.has_scroll() {
            self.layout_tree.scene().compositor_scroll_shift(self.store, cs.owner)
        } else {
            (0.0, 0.0)
        };
        (owner_rect, delta, shift)
    }

    /// Paint offset at descendant clip scope `target` of the current one, without pushing it.
    fn offset_at(&self, target: ClipScrollIdx) -> (f32, f32) {
        let base = self.current_clip_idx();
        let mut off = self.current_offset();
        let mut cur = target;
        while cur != base && cur.is_some() {
            let (_, delta, shift) = self.clip_step(cur);
            off.0 += delta.0 - shift.0;
            off.1 += delta.1 - shift.1;
            cur = self.plan.clips[cur.index()].parent;
        }
        off
    }

    pub(super) fn transition_clips(&mut self, target: ClipScrollIdx, any_tf: bool) {
        if self.current_clip_idx() == target {
            return;
        }
        let lca = self.plan.lca_clip(self.current_clip_idx(), target);
        while self.current_clip_idx() != lca {
            if let Some(entry) = self.clips.pop() {
                if entry.pushed_fading_edge { self.pop_fading_edge_op(); }
                if entry.pushed_border_shape_clip { self.pop_border_shape_clip_op(); }
                if entry.pushed_clip { self.pop_clip_op(); }
            }
        }
        let mut to_push = Vec::new();
        let mut cur = target;
        while cur != lca && cur.is_some() {
            to_push.push(cur);
            cur = self.plan.clips[cur.index()].parent;
        }
        for cs_idx in to_push.into_iter().rev() {
            let cs = self.plan.clips[cs_idx.index()];
            let prev_off = self.current_offset();
            let prev_clip = self.current_clip_rect();
            let prev_empty = self.is_clipped_empty();

            let (owner_rect, delta, (sx, sy)) = self.clip_step(cs_idx);
            let world_rect = LayoutRect {
                x: owner_rect.x + prev_off.0 + delta.0,
                y: owner_rect.y + prev_off.1 + delta.1,
                width: owner_rect.width,
                height: owner_rect.height,
            };
            let mut pushed_clip = false;
            let mut pushed_border_shape_clip = false;
            let mut pushed_fading_edge = false;
            let mut clip_after = prev_clip;
            let mut empty_clip = prev_empty;
            if cs.clips() {
                let mut style = self.layout_tree.effective_visual(self.store, cs.owner);
                self.frame_hooks.apply_visual(cs.owner, &mut style);
                if let Some(shape) = self.resolve_border_shape(cs.owner) {
                    self.push_border_shape_clip_op(world_rect, shape, style.border_width.max(0.0));
                    pushed_border_shape_clip = true;
                } else {
                    self.push_clip_op(world_rect, style.border_radius.max(0.0), style.corner_curve);
                    pushed_clip = true;
                }
                if !any_tf && !prev_empty {
                    if let Some(r) = intersect_rects(prev_clip, world_rect) { clip_after = r; }
                    else { empty_clip = true; }
                }
            }
            if cs.has_scroll() && let Some(edges) = self.resolve_scroll_fading_edge(cs.owner, world_rect) {
                self.push_fading_edge_op(world_rect, edges);
                pushed_fading_edge = true;
            }
            self.clips.push(OracleClipEntry {
                cs_idx, pushed_clip, pushed_border_shape_clip, pushed_fading_edge,
                offset_after: (prev_off.0 + delta.0 - sx, prev_off.1 + delta.1 - sy),
                clip_after, empty_clip,
            });
        }
    }

    pub(super) fn emit_scope(&mut self, scope_idx: ScopeIdx, in_transform: bool) {
        let scope = self.plan.scopes[scope_idx.index()];
        let id = scope.node_id;
        let mut style = self.layout_tree.effective_visual(self.store, id);
        self.frame_hooks.apply_visual(id, &mut style);
        if style.opacity <= 0.001 {
            return;
        }
        let Some((base_rect, delta)) =
            self.box_rect_and_delta(id, scope.is_top_layer(), scope.is_sticky())
        else {
            return;
        };
        let pushed_opacity =
            scope.kind == ScopeKind::RealStackingContext && is_translucent_opacity(style.opacity);
        let clip_path = self.resolve_clip_shape(id, base_rect.width, base_rect.height);
        let pushed_clip_path = clip_path.is_some();
        let clip_before_scope = if (pushed_opacity || pushed_clip_path)
            && scope.min_descendant_clip != scope.clip_scroll
        {
            scope.min_descendant_clip
        } else {
            scope.clip_scroll
        };
        self.transition_clips(clip_before_scope, in_transform);

        let off = self.offset_at(scope.clip_scroll);
        let world_rect = LayoutRect {
            x: base_rect.x + off.0 + delta.0,
            y: base_rect.y + off.1 + delta.1,
            width: base_rect.width,
            height: base_rect.height,
        };
        let eff_tf = self
            .frame_hooks
            .resolve_transform(id, self.layout_tree.effective_transform(self.store, id));
        let local_tf = eff_tf.unwrap_or(Transform2D::IDENTITY);
        let (parent_mat, parent_has_3d, parent_preserve_3d) = self
            .tf_stack
            .last()
            .copied()
            .unwrap_or((Mat4::IDENTITY, false, false));
        let own_has_ops = scope.has_transform && local_tf.has_transform_ops();
        let scope_has_3d = parent_has_3d || (scope.has_transform && local_tf.has_3d());
        let own_local_3d = if scope_has_3d && own_has_ops {
            local_tf.to_surface_matrix_3d(
                world_rect.x,
                world_rect.y,
                world_rect.width,
                world_rect.height,
            )
        } else {
            Mat4::IDENTITY
        };
        let own_mat = if scope_has_3d {
            if own_has_ops { parent_mat.mul(&own_local_3d) } else { parent_mat }
        } else {
            Mat4::IDENTITY
        };
        let own_hidden_backface = scope_has_3d
            && local_tf.backface_visibility == BackfaceVisibility::Hidden
            && own_mat.is_backface(
                world_rect.x + world_rect.width * 0.5,
                world_rect.y + world_rect.height * 0.5,
            );
        let scope_preserve_3d =
            scope.has_transform && local_tf.transform_style == TransformStyle::Preserve3d;
        if own_hidden_backface && !scope_preserve_3d {
            return;
        }
        let child_persp = scope
            .has_transform
            .then(|| {
                local_tf.to_child_perspective_matrix(
                    world_rect.x,
                    world_rect.y,
                    world_rect.width,
                    world_rect.height,
                )
            })
            .flatten();
        let pushed_tf = own_has_ops || child_persp.is_some();
        let any_tf = in_transform || pushed_tf;

        // Same push order as the retained replay (`replay::enter_scope`): opacity, then the
        // clip-path (inside the transform when one is pushed), so escaping descendants nest.
        if pushed_opacity {
            self.push_opacity_op(style.opacity);
        }
        let mut clip_path = clip_path;
        if !pushed_tf && let Some(shape) = clip_path.take() {
            self.push_clip_path_op(world_rect, shape);
        }
        if clip_before_scope != scope.clip_scroll {
            self.transition_clips(scope.clip_scroll, in_transform);
        }
        let flatten_prefix = parent_has_3d && !parent_preserve_3d;
        let push_m4 = |m: Mat4| if flatten_prefix { Mat4::IDENTITY.flatten_z().mul(&m) } else { m };
        if own_has_ops {
            if local_tf.has_3d() {
                self.push_tf_3d_op(push_m4(own_local_3d).0);
            } else {
                self.push_tf_op(local_tf.to_surface_matrix_2d(
                    world_rect.x,
                    world_rect.y,
                    world_rect.width,
                    world_rect.height,
                ));
            }
            if let Some(shape) = clip_path.take() {
                self.push_clip_path_op(world_rect, shape);
            }
        } else if let Some(p) = child_persp {
            let p_push = if parent_has_3d && !scope_preserve_3d {
                Mat4::IDENTITY.flatten_z().mul(&p)
            } else {
                p
            };
            self.push_tf_3d_op(p_push.0);
            if let Some(shape) = clip_path.take() {
                self.push_clip_path_op(world_rect, shape);
            }
        }

        let mut child_mat = if scope_has_3d && !scope_preserve_3d { own_mat.flatten_z() } else { own_mat };
        if let Some(p) = child_persp { child_mat = child_mat.mul(&p); }
        let children_keep_z = scope_preserve_3d || child_persp.is_some();
        self.tf_stack.push((child_mat, scope_has_3d, children_keep_z));
        let own_hidden = scope.hidden || own_hidden_backface;

        let filters = (!own_hidden).then(|| self.resolve_filters(id));
        if let Some(ref f) = filters
            && !f.backdrop.is_empty()
        {
            let border_shape = self.resolve_border_shape(id);
            self.ops.push(PaintOp::PaintBackdropFilter {
                rect: world_rect,
                radius: style.border_radius.max(0.0),
                curve: style.corner_curve,
                shape: border_shape,
                stages: f.backdrop,
            });
        }
        let pushed_filter = filters.as_ref().is_some_and(|f| !f.content.is_empty());
        if let Some(ref f) = filters
            && pushed_filter
        {
            self.push_filter_op(f.content);
        }

        let filter_outset = filters.as_ref().map_or(0.0, |f| f.content.paint_outset());
        let clip_rect = self.current_clip_rect();
        let in_clip = any_tf
            || (!self.is_clipped_empty()
                && intersects_clip(
                    clip_rect,
                    world_rect,
                    1.0 + f32::from(outline_outset_px_of(&style)).max(filter_outset),
                ));

        let start = scope.items_start as usize;
        let end = start + scope.items_len.as_usize();
        let rt = self.resolved_text.get(id.index()).copied().unwrap_or_default();
        let has_fg_ops = (rt.font_size > 0.0
            && rt.text_color.a > 0
            && self.store.try_row::<TextContent>(id).is_some_and(|tc| !tc.text().is_empty()))
            || self.table_registry.retained().has_foreground_on(self.store, id);
        let split_step7 = has_fg_ops
            && end > start
            && (self.plan.ordered_items[start].bucket as u8) < (StackingBucket::InFlowInline as u8);

        if split_step7 {
            self.emit_node_local(id, world_rect, &style, own_hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::BgOnly, false);
            let mut emitted_fg = false;
            for i in start..end {
                let item = self.plan.ordered_items[i];
                if !emitted_fg && (item.bucket as u8) >= (StackingBucket::InFlowInline as u8) {
                    emitted_fg = true;
                    self.transition_clips(scope.clip_scroll, any_tf);
                    self.emit_node_local(id, world_rect, &style, own_hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::FgOnly, false);
                }
                self.emit_item(item, any_tf);
            }
            if !emitted_fg {
                self.transition_clips(scope.clip_scroll, any_tf);
                self.emit_node_local(id, world_rect, &style, own_hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::FgOnly, false);
            }
        } else {
            self.emit_node_local(id, world_rect, &style, own_hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::Full, false);
            for i in start..end {
                let item = self.plan.ordered_items[i];
                self.emit_item(item, any_tf);
            }
        }

        self.tf_stack.pop();
        self.transition_clips(scope.clip_scroll, any_tf);
        if !own_hidden && in_clip {
            let border_shape = self.resolve_border_shape(id);
            self.emit_outline_op(
                world_rect,
                style.border_radius.max(0.0),
                &style,
                border_shape.as_ref(),
            );
        }
        if !own_hidden
            && in_clip
            && self.layout_tree.scene().effective_shows_scrollbars(self.store, id)
            && let Some(raw_content) = self.layout_tree.scene().scroll_content_size(self.store, id)
        {
            let axes = self.layout_tree.scene().scroll_axes_allow(self.store, id);
            let content =
                nativeview_layout::effective_scrollbar_content(world_rect, raw_content, axes);
            let offset = self.layout_tree.scene().scroll_offset(id);
            let overscroll = self.layout_tree.scene().scroll_overscroll(id);
            let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, id);
            for_each_scrollbar_thumb_rtl(
                world_rect,
                offset,
                content,
                overscroll,
                is_rtl,
                |r, rad, col| {
                    self.ops.push(PaintOp::FillRoundedRect {
                        rect: r,
                        radius: rad,
                        color: col,
                    });
                },
            );
        }

        if pushed_filter {
            self.transition_clips(scope.clip_scroll, any_tf);
            self.pop_filter_op();
        }
        if pushed_tf {
            if pushed_clip_path {
                self.transition_clips(scope.clip_scroll, any_tf);
                self.pop_clip_path_op();
            }
            self.transition_clips(scope.clip_scroll, any_tf);
            self.pop_tf_op();
            if pushed_opacity {
                self.transition_clips(clip_before_scope, in_transform);
                self.pop_opacity_op();
            }
        } else {
            if pushed_clip_path || pushed_opacity {
                self.transition_clips(clip_before_scope, in_transform);
            }
            if pushed_clip_path {
                self.pop_clip_path_op();
            }
            if pushed_opacity {
                self.pop_opacity_op();
            }
        }
    }
}
