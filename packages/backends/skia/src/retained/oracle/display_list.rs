//! Ground-truth `#[cfg(test)]` display-list oracle driven from a freshly built [`StackingPlan`].
//!
//! Independently resolves inherited typography, visibility, clips, scrolls, transforms, opacity,
//! CSS 2.1 Appendix E stacking order, and top-layer overlays directly from `&NodeStore` without
//! touching [`crate::CompositorScene`], verifying incremental sync pixel-for-pixel.

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    ClipScrollIdx, ItemPaintPhase, ScopeIdx, ScopeKind, StackingBucket, StackingItem, StackingPlan,
    StoreLayoutEngine,
};
use nativeview_store::{NodeStore, Rgba};
use nativeview_tables::tables::{
    is_translucent_opacity, BackgroundFillRes, BoxShadows, OutlineOuterBox, Overlay,
    TextContent,
};

use nativeview_compositor::{
    for_each_scrollbar_thumb, is_node_display_none_effective, outline_outset_px_of,
    resolve_node_text_style, ResolvedChunkText,
};
use nativeview_layout::{intersect_rects, intersects_clip};

use crate::frame_hook::SkiaFrameHooks;
use crate::retained::CompositorStackingStyleSource;
use crate::table_system::SkiaTableRegistry;
use crate::{DisplayList, PaintOp, SkiaBackend};

struct OracleCtx<'a, L: StoreLayoutEngine> {
    store: &'a NodeStore,
    layout_tree: &'a HeadlessBackend<L>,
    focused_node: Option<NodeId>,
    frame_hooks: &'a SkiaFrameHooks,
    table_registry: &'a SkiaTableRegistry,
    plugin_epochs: &'a [u64],
    base_plugin_epoch: u64,
    plan: StackingPlan,
    resolved_text: Vec<ResolvedChunkText>,
    ops: &'a mut Vec<PaintOp>,
    depth_markers: Vec<usize>,
    clips: Vec<OracleClipEntry>,
    root_clip: LayoutRect,
}

#[derive(Clone, Copy)]
struct OracleClipEntry {
    cs_idx: ClipScrollIdx,
    pushed_clip: bool,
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
        plan.build(store, layout_tree.scene().open_overlays(), &style_src);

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

fn resolve_tree_typography<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    frame_hooks: &SkiaFrameHooks,
    root: NodeId,
    parent_text: Option<ResolvedChunkText>,
    out: &mut [ResolvedChunkText],
    skip_overlays: bool,
) {
    let mut stack = vec![(root, parent_text, true)];
    while let Some((id, pt, is_root)) = stack.pop() {
        if !store.is_live(id) || is_node_display_none_effective(store, layout_tree.scene(), id) {
            continue;
        }
        if (!is_root || skip_overlays) && store.has::<Overlay>(id) && !is_root {
            continue;
        }
        let mut style = layout_tree.effective_visual(store, id);
        frame_hooks.apply_visual(id, &mut style);
        let rt = resolve_node_text_style(store, layout_tree.scene(), frame_hooks, id, &style, pt);
        if id.index() < out.len() {
            out[id.index()] = rt;
        }
        for &cid in store.children(id).iter().rev() {
            stack.push((cid, Some(rt), false));
        }
    }
}

impl<L: StoreLayoutEngine> OracleCtx<'_, L> {
    #[inline]
    fn current_clip_idx(&self) -> ClipScrollIdx {
        self.clips.last().map_or(ClipScrollIdx::NONE, |e| e.cs_idx)
    }

    #[inline]
    fn current_offset(&self) -> (f32, f32) {
        self.clips.last().map_or((0.0, 0.0), |e| e.offset_after)
    }

    #[inline]
    fn current_clip_rect(&self) -> LayoutRect {
        self.clips.last().map_or(self.root_clip, |e| e.clip_after)
    }

    #[inline]
    fn is_clipped_empty(&self) -> bool {
        self.clips.last().is_some_and(|e| e.empty_clip)
    }

    fn push_clip_op(&mut self, rect: LayoutRect, radius: f32) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushClip { rect, radius });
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

    fn transition_clips(&mut self, target: ClipScrollIdx, any_tf: bool) {
        if self.current_clip_idx() == target {
            return;
        }
        let lca = self.plan.lca_clip(self.current_clip_idx(), target);
        while self.current_clip_idx() != lca {
            if let Some(entry) = self.clips.pop()
                && entry.pushed_clip
            {
                self.pop_clip_op();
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

            let (owner_rect, delta) = self
                .box_rect_and_delta(cs.owner, cs.is_top_layer(), cs.is_sticky())
                .unwrap_or((LayoutRect::default(), (0.0, 0.0)));
            let world_rect = LayoutRect {
                x: owner_rect.x + prev_off.0 + delta.0,
                y: owner_rect.y + prev_off.1 + delta.1,
                width: owner_rect.width,
                height: owner_rect.height,
            };
            let mut pushed_clip = false;
            let mut clip_after = prev_clip;
            let mut empty_clip = prev_empty;
            if cs.clips() {
                let mut style = self.layout_tree.effective_visual(self.store, cs.owner);
                self.frame_hooks.apply_visual(cs.owner, &mut style);
                self.push_clip_op(world_rect, style.border_radius.max(0.0));
                pushed_clip = true;
                if !any_tf && !prev_empty {
                    if let Some(r) = intersect_rects(prev_clip, world_rect) {
                        clip_after = r;
                    } else {
                        empty_clip = true;
                    }
                }
            }
            let (sx, sy) = if cs.has_scroll() {
                self.layout_tree
                    .scene()
                    .compositor_scroll_shift(self.store, cs.owner)
            } else {
                (0.0, 0.0)
            };
            self.clips.push(OracleClipEntry {
                cs_idx,
                pushed_clip,
                offset_after: (prev_off.0 + delta.0 - sx, prev_off.1 + delta.1 - sy),
                clip_after,
                empty_clip,
            });
        }
    }

    fn emit_scope(&mut self, scope_idx: ScopeIdx, in_transform: bool) {
        let scope = self.plan.scopes[scope_idx.index()];
        let id = scope.node_id;
        let mut style = self.layout_tree.effective_visual(self.store, id);
        self.frame_hooks.apply_visual(id, &mut style);
        if style.opacity <= 0.001 {
            return;
        }
        let pushed_opacity =
            scope.kind == ScopeKind::RealStackingContext && is_translucent_opacity(style.opacity);
        let clip_before_scope = if pushed_opacity && scope.min_descendant_clip != scope.clip_scroll {
            scope.min_descendant_clip
        } else {
            scope.clip_scroll
        };
        self.transition_clips(clip_before_scope, in_transform);
        if pushed_opacity {
            self.push_opacity_op(style.opacity);
        }
        if clip_before_scope != scope.clip_scroll {
            self.transition_clips(scope.clip_scroll, in_transform);
        }

        let off = self.current_offset();
        let Some((base_rect, delta)) =
            self.box_rect_and_delta(id, scope.is_top_layer(), scope.is_sticky())
        else {
            if pushed_opacity {
                self.transition_clips(clip_before_scope, in_transform);
                self.pop_opacity_op();
            }
            return;
        };
        let world_rect = LayoutRect {
            x: base_rect.x + off.0 + delta.0,
            y: base_rect.y + off.1 + delta.1,
            width: base_rect.width,
            height: base_rect.height,
        };
        let eff_tf = self
            .frame_hooks
            .resolve_transform(id, self.layout_tree.effective_transform(self.store, id));
        let pushed_tf = scope.has_transform && eff_tf.is_some_and(|t| !t.is_identity());
        let any_tf = in_transform || pushed_tf;
        if pushed_tf && let Some(tf) = eff_tf {
            self.push_tf_op(tf.to_surface_matrix_2d(
                world_rect.x,
                world_rect.y,
                world_rect.width,
                world_rect.height,
            ));
        }

        let clip_rect = self.current_clip_rect();
        let in_clip = any_tf
            || (!self.is_clipped_empty()
                && intersects_clip(
                    clip_rect,
                    world_rect,
                    1.0 + f32::from(outline_outset_px_of(&style)),
                ));

        let start = scope.items_start as usize;
        let end = start + scope.items_len.as_usize();
        let rt = self.resolved_text.get(id.index()).copied().unwrap_or_default();
        let has_fg_ops = (rt.font_size > 0.0
            && rt.text_color.a > 0
            && self.store.try_row::<TextContent>(id).is_some_and(|tc| !tc.text().is_empty()))
            || self.table_registry.has_foreground_on(self.store, id);
        let split_step7 = has_fg_ops
            && end > start
            && (self.plan.ordered_items[start].bucket as u8) < (StackingBucket::InFlowInline as u8);

        if split_step7 {
            self.emit_node_local(id, world_rect, &style, scope.hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::BgOnly, false);
            let mut emitted_fg = false;
            for i in start..end {
                let item = self.plan.ordered_items[i];
                if !emitted_fg && (item.bucket as u8) >= (StackingBucket::InFlowInline as u8) {
                    emitted_fg = true;
                    self.transition_clips(scope.clip_scroll, any_tf);
                    self.emit_node_local(id, world_rect, &style, scope.hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::FgOnly, false);
                }
                self.emit_item(item, any_tf);
            }
            if !emitted_fg {
                self.transition_clips(scope.clip_scroll, any_tf);
                self.emit_node_local(id, world_rect, &style, scope.hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::FgOnly, false);
            }
        } else {
            self.emit_node_local(id, world_rect, &style, scope.hidden, clip_rect, any_tf, in_clip, ItemPaintPhase::Full, false);
            for i in start..end {
                let item = self.plan.ordered_items[i];
                self.emit_item(item, any_tf);
            }
        }

        self.transition_clips(scope.clip_scroll, any_tf);
        if !scope.hidden && in_clip {
            self.emit_outline_op(world_rect, style.border_radius.max(0.0), &style);
        }
        if !scope.hidden
            && in_clip
            && nativeview_layout::shows_scrollbars(self.store, id)
            && let Some(raw_content) = self.layout_tree.scene().scroll_content_size(self.store, id)
        {
            let axes = self.layout_tree.scene().scroll_axes_allow(self.store, id);
            let content =
                nativeview_layout::effective_scrollbar_content(world_rect, raw_content, axes);
            let offset = self.layout_tree.scene().scroll_offset(id);
            let overscroll = self.layout_tree.scene().scroll_overscroll(id);
            for_each_scrollbar_thumb(world_rect, offset, content, overscroll, |r, rad, col| {
                self.ops.push(PaintOp::FillRoundedRect {
                    rect: r,
                    radius: rad,
                    color: col,
                });
            });
        }

        if pushed_tf {
            self.pop_tf_op();
        }
        if pushed_opacity {
            self.transition_clips(clip_before_scope, in_transform);
            self.pop_opacity_op();
        }
    }

    fn emit_item(&mut self, item: StackingItem, any_tf: bool) {
        if item.child_scope.is_some() {
            self.emit_scope(item.child_scope, any_tf);
            return;
        }
        if item.hidden {
            return;
        }
        self.transition_clips(item.clip_scroll, any_tf);
        let Some(base_rect) = self.layout_tree.layout_of(item.node_id) else {
            return;
        };
        let off = self.current_offset();
        let world_rect = LayoutRect {
            x: base_rect.x + off.0,
            y: base_rect.y + off.1,
            width: base_rect.width,
            height: base_rect.height,
        };
        let mut style = self.layout_tree.effective_visual(self.store, item.node_id);
        self.frame_hooks.apply_visual(item.node_id, &mut style);
        if style.opacity <= 0.001 {
            return;
        }
        let clip_rect = self.current_clip_rect();
        let in_clip = any_tf
            || (!self.is_clipped_empty()
                && intersects_clip(
                    clip_rect,
                    world_rect,
                    1.0 + f32::from(outline_outset_px_of(&style)),
                ));
        self.emit_node_local(
            item.node_id,
            world_rect,
            &style,
            item.hidden,
            clip_rect,
            any_tf,
            in_clip,
            item.paint_phase,
            true,
        );
    }

    fn emit_outline_op(
        &mut self,
        rect: LayoutRect,
        radius: f32,
        style: &nativeview_tables::snapshots::VisualSnapshot,
    ) {
        if style.outline_color.a > 0
            && let Some(ob) = OutlineOuterBox::compute(
                rect.x, rect.y, rect.width, rect.height, radius, style.outline_width, style.outline_offset,
            )
        {
            self.ops.push(PaintOp::StrokeRoundedRect {
                rect: LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height },
                radius: ob.outer_radius,
                width: ob.stroke_width,
                color: style.outline_color,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_node_local(
        &mut self,
        id: NodeId,
        rect: LayoutRect,
        style: &nativeview_tables::snapshots::VisualSnapshot,
        hidden: bool,
        clip_bounds: LayoutRect,
        any_tf: bool,
        in_clip: bool,
        phase: ItemPaintPhase,
        emit_outline: bool,
    ) {
        if hidden {
            return;
        }
        let radius = style.border_radius.max(0.0);
        let shadow_view = self
            .layout_tree
            .scene()
            .effective_box_shadows_res(self.store, id)
            .and_then(|rid| self.store.resource::<BoxShadows>(rid));

        if phase != ItemPaintPhase::FgOnly {
            if let Some(shadows) = shadow_view {
                for sh in shadows.iter().filter(|sh| !sh.inset) {
                    let sb = LayoutRect {
                        x: rect.x + sh.offset_x - sh.spread_radius,
                        y: rect.y + sh.offset_y - sh.spread_radius,
                        width: rect.width + sh.spread_radius * 2.0,
                        height: rect.height + sh.spread_radius * 2.0,
                    };
                    if any_tf
                        || (!self.is_clipped_empty()
                            && intersects_clip(clip_bounds, sb, sh.blur_radius * 1.5 + 1.0))
                    {
                        self.ops.push(PaintOp::DrawShadow {
                            rect,
                            radius,
                            offset_x: sh.offset_x,
                            offset_y: sh.offset_y,
                            blur_radius: sh.blur_radius,
                            spread_radius: sh.spread_radius,
                            color: ColorRgba::from(sh.color),
                            border_width: 0.0,
                            inset: false,
                            corner_curve: style.corner_curve,
                        });
                    }
                }
            }
            if in_clip {
                if self.table_registry.has_before_background_on(self.store, id) {
                    let rt = self.resolved_text.get(id.index()).copied().unwrap_or_default();
                    let plugin_epoch = self.plugin_epochs.get(id.index()).copied().unwrap_or(0).max(self.base_plugin_epoch);
                    let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, id);
                    let is_dark_color_scheme = nativeview_compositor::resolve_effective_is_dark_color_scheme(self.store, self.layout_tree.scene(), self.frame_hooks, Some(id));
                    self.ops.push(PaintOp::PluginBeforeBackground {
                        node_id: id, rect, radius, inherited_text_color: Rgba::from(rt.text_color), plugin_epoch, is_rtl, is_dark_color_scheme,
                    });
                }
                let mut painted_gradient = false;
                if let Some(fill_res) =
                    self.layout_tree.scene().effective_background_fill_res(self.store, id)
                    && let Some(fill) = self.store.resource::<BackgroundFillRes>(fill_res)
                {
                    self.ops.push(PaintOp::FillRoundedRectGradient {
                        rect,
                        radius,
                        gradient: fill.to_owned(),
                        corner_curve: style.corner_curve,
                    });
                    painted_gradient = true;
                }
                if !painted_gradient && style.background.a > 0 {
                    self.ops.push(PaintOp::FillRoundedRect {
                        rect,
                        radius,
                        color: style.background,
                    });
                }
                if self.table_registry.has_before_borders_on(self.store, id) {
                    let rt = self.resolved_text.get(id.index()).copied().unwrap_or_default();
                    let plugin_epoch = self.plugin_epochs.get(id.index()).copied().unwrap_or(0).max(self.base_plugin_epoch);
                    let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, id);
                    let is_dark_color_scheme = nativeview_compositor::resolve_effective_is_dark_color_scheme(self.store, self.layout_tree.scene(), self.frame_hooks, Some(id));
                    self.ops.push(PaintOp::PluginBeforeBorders {
                        node_id: id, rect, radius, inherited_text_color: Rgba::from(rt.text_color), plugin_epoch, is_rtl, is_dark_color_scheme,
                    });
                }
                if let Some(shadows) = shadow_view {
                    for sh in shadows.iter().filter(|sh| sh.inset) {
                        self.ops.push(PaintOp::DrawShadow {
                            rect,
                            radius,
                            offset_x: sh.offset_x,
                            offset_y: sh.offset_y,
                            blur_radius: sh.blur_radius,
                            spread_radius: sh.spread_radius,
                            color: ColorRgba::from(sh.color),
                            border_width: style.border_width.max(0.0),
                            inset: true,
                            corner_curve: style.corner_curve,
                        });
                    }
                }
                if style.border_width > 0.0 && style.border_color.a > 0 {
                    self.ops.push(PaintOp::StrokeRoundedRect {
                        rect,
                        radius,
                        width: style.border_width,
                        color: style.border_color,
                    });
                }
            }
        }

        if phase != ItemPaintPhase::BgOnly && in_clip {
            let rt = self
                .resolved_text
                .get(id.index())
                .copied()
                .unwrap_or_default();
            let active_plugins = self.table_registry.active_mask(self.store, id);
            if (active_plugins & self.table_registry.suppresses_text_mask()) == 0 {
                if let Some(op) = crate::retained::paragraph_arena::build_oracle_paragraph_op(
                    self.store,
                    self.layout_tree.scene(),
                    self.focused_node,
                    self.frame_hooks,
                    id,
                    rect,
                    rt,
                ) {
                    self.ops.push(op);
                } else if let Some(tc) = self.store.try_row::<TextContent>(id) {
                    let text = tc.text();
                    if !text.is_empty() && rt.font_size > 0.0 && rt.text_color.a > 0 {
                        let (cl, ct, cr, cb) = self
                            .layout_tree
                            .scene()
                            .paragraph_content_insets(self.store, id, rect.width);
                        let content_rect = LayoutRect {
                            x: rect.x + cl,
                            y: rect.y + ct,
                            width: (rect.width - cl - cr).max(0.0),
                            height: (rect.height - ct - cb).max(0.0),
                        };
                        self.ops.push(PaintOp::DrawText {
                            rect: content_rect,
                            text: text.to_owned(),
                            font_size: rt.font_size,
                            font_weight: rt.font_weight,
                            text_align: rt.text_align,
                            color: rt.text_color,
                        });
                    }
                }
            }
            if self.table_registry.has_foreground_on(self.store, id) {
                let plugin_epoch = self.plugin_epochs.get(id.index()).copied().unwrap_or(0).max(self.base_plugin_epoch);
                let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, id);
                let is_dark_color_scheme = nativeview_compositor::resolve_effective_is_dark_color_scheme(self.store, self.layout_tree.scene(), self.frame_hooks, Some(id));
                self.ops.push(PaintOp::Plugin {
                    node_id: id, rect, radius, inherited_text_color: Rgba::from(rt.text_color), plugin_epoch, is_rtl, is_dark_color_scheme,
                });
            }
            if emit_outline {
                self.emit_outline_op(rect, radius, style);
            }
        }
    }
}
