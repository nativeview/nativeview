//! Per-node typography resolution and local paint-op emission for the display-list oracle.

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_compositor::{
    is_node_display_contents_effective, is_node_display_none_effective, outline_outset_px_of,
    resolve_border_shape, resolve_clip_shape, resolve_filters, resolve_node_text_style,
    FilterSlot, ResolvedChunkText,
};
use nativeview_engine::LayoutRect;
use nativeview_layout::{intersects_clip, ItemPaintPhase, StackingItem, StoreLayoutEngine};
use nativeview_store::{NodeStore, Rgba};
use nativeview_tables::BoxShape;
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, BoxShadows, CornerCurve, FadingEdgeExtents, OutlineOuterBox,
    Overlay, TextContent, compute_fading_edge_extents, compute_fading_edge_extents_rtl,
};

use super::display_list::OracleCtx;
use nativeview_compositor::CompositorFrameHookList;
use crate::PaintOp;

pub(super) fn resolve_tree_typography<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    frame_hooks: &CompositorFrameHookList,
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
    pub(super) fn resolve_scroll_fading_edge(
        &self,
        owner: NodeId,
        world_rect: LayoutRect,
    ) -> Option<FadingEdgeExtents> {
        let fade_len = self.layout_tree.scene().effective_fading_edge_length(self.store, owner);
        if !(fade_len.is_finite() && fade_len > 0.0) {
            return None;
        }
        let (allow_x, allow_y) = self.layout_tree.scene().scroll_axes_allow(self.store, owner);
        let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, owner);
        let (cw, ch) = self
            .layout_tree
            .scene()
            .scroll_content_size(self.store, owner)
            .unwrap_or((world_rect.width, world_rect.height));
        let (sx, sy) = self.layout_tree.scene().scroll_offset(owner);
        let (left, right) = if allow_x {
            compute_fading_edge_extents_rtl(sx, cw, world_rect.width, fade_len, is_rtl)
        } else {
            (0.0, 0.0)
        };
        let (top, bottom) = if allow_y {
            compute_fading_edge_extents(sy, ch, world_rect.height, fade_len)
        } else {
            (0.0, 0.0)
        };
        let edges = FadingEdgeExtents { left, right, top, bottom };
        edges.is_active().then_some(edges)
    }

    pub(super) fn emit_item(&mut self, item: StackingItem, any_tf: bool) {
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

    /// Effective `border-shape` of `id`, `None` for `display: contents` (matches the retained scene).
    pub(super) fn resolve_border_shape(&self, id: NodeId) -> Option<BoxShape> {
        let scene = self.layout_tree.scene();
        let is_contents = is_node_display_contents_effective(self.store, scene, id);
        resolve_border_shape(self.store, scene, self.frame_hooks, id, is_contents)
    }

    /// Effective `clip-path` of `id` at `(width, height)`, `None` for `display: contents`.
    pub(super) fn resolve_clip_shape(&self, id: NodeId, width: f32, height: f32) -> Option<BoxShape> {
        let scene = self.layout_tree.scene();
        let is_contents = is_node_display_contents_effective(self.store, scene, id);
        resolve_clip_shape(self.store, scene, self.frame_hooks, id, is_contents, width, height)
    }

    /// Effective `filter` + `backdrop-filter` of `id`, empty for `display: contents`.
    pub(super) fn resolve_filters(&self, id: NodeId) -> FilterSlot {
        let scene = self.layout_tree.scene();
        let is_contents = is_node_display_contents_effective(self.store, scene, id);
        resolve_filters(self.store, scene, self.frame_hooks, id, is_contents)
    }

    pub(super) fn emit_outline_op(
        &mut self,
        rect: LayoutRect,
        radius: f32,
        style: &nativeview_engine::snapshots::VisualSnapshot,
        border_shape: Option<&BoxShape>,
    ) {
        if style.outline_color.a == 0 {
            return;
        }
        if let Some(shape) = border_shape {
            if !style.outline_width.is_finite()
                || style.outline_width <= 0.0
                || rect.width <= 0.0
                || rect.height <= 0.0
            {
                return;
            }
            let off = if style.outline_offset.is_finite() { style.outline_offset } else { 0.0 };
            let inset_px = -(off + style.outline_width);
            let mid_inset = -(off + 0.5 * style.outline_width);
            let ow = rect.width - 2.0 * inset_px;
            let oh = rect.height - 2.0 * inset_px;
            let sw = rect.width - 2.0 * mid_inset;
            let sh = rect.height - 2.0 * mid_inset;
            if !inset_px.is_finite() || ow <= 0.0 || oh <= 0.0 || sw <= 0.0 || sh <= 0.0 {
                return;
            }
            self.ops.push(PaintOp::StrokeShape {
                rect,
                shape: shape.clone(),
                width: style.outline_width,
                inset_px,
                color: style.outline_color,
                border_style: style.outline_style,
            });
            return;
        }
        if let Some(ob) = OutlineOuterBox::compute(
            rect.x, rect.y, rect.width, rect.height, radius, style.outline_width, style.outline_offset,
        ) {
            let out_rect = LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height };
            if style.corner_curve == CornerCurve::Continuous && ob.outer_radius > 0.0 {
                self.ops.push(PaintOp::StrokeContinuousRoundedRect {
                    rect: out_rect,
                    radius: ob.outer_radius,
                    width: ob.stroke_width,
                    color: style.outline_color,
                    border_style: style.outline_style,
                });
            } else {
                self.ops.push(PaintOp::StrokeRoundedRect {
                    rect: out_rect,
                    radius: ob.outer_radius,
                    width: ob.stroke_width,
                    color: style.outline_color,
                    border_style: style.outline_style,
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_node_local(
        &mut self,
        id: NodeId,
        rect: LayoutRect,
        style: &nativeview_engine::snapshots::VisualSnapshot,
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
        let border_shape = self.resolve_border_shape(id);
        let shadow_view = self
            .layout_tree
            .scene()
            .effective_box_shadows_res(self.store, id)
            .and_then(|rid| self.store.resource::<BoxShadows>(rid));

        if phase != ItemPaintPhase::FgOnly {
            if let Some(shadows) = shadow_view {
                for sh in shadows.iter().rev().filter(|sh| !sh.inset) {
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
                        if let Some(ref shape) = border_shape {
                            self.ops.push(PaintOp::DrawShapeShadow {
                                rect,
                                shape: shape.clone(),
                                offset_x: sh.offset_x,
                                offset_y: sh.offset_y,
                                blur_radius: sh.blur_radius,
                                spread_radius: sh.spread_radius,
                                color: ColorRgba::from(sh.color),
                                border_width: 0.0,
                                inset: false,
                            });
                        } else {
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
            }
            if in_clip {
                if self.table_registry.retained().has_before_background_on(self.store, id) {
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
                    if let Some(ref shape) = border_shape {
                        self.ops.push(PaintOp::FillShapeGradient {
                            rect,
                            shape: shape.clone(),
                            gradient: fill.to_owned(),
                        });
                    } else {
                        self.ops.push(PaintOp::FillRoundedRectGradient {
                            rect,
                            radius,
                            gradient: fill.to_owned(),
                            corner_curve: style.corner_curve,
                        });
                    }
                    painted_gradient = true;
                }
                if !painted_gradient && style.background.a > 0 {
                    if let Some(ref shape) = border_shape {
                        self.ops.push(PaintOp::FillShape {
                            rect,
                            shape: shape.clone(),
                            color: style.background,
                        });
                    } else if style.corner_curve == CornerCurve::Continuous && radius > 0.0 {
                        self.ops.push(PaintOp::FillContinuousRoundedRect {
                            rect,
                            radius,
                            color: style.background,
                            corner_curve: style.corner_curve,
                        });
                    } else {
                        self.ops.push(PaintOp::FillRoundedRect {
                            rect,
                            radius,
                            color: style.background,
                        });
                    }
                }
                if self.table_registry.retained().has_before_borders_on(self.store, id) {
                    let rt = self.resolved_text.get(id.index()).copied().unwrap_or_default();
                    let plugin_epoch = self.plugin_epochs.get(id.index()).copied().unwrap_or(0).max(self.base_plugin_epoch);
                    let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, id);
                    let is_dark_color_scheme = nativeview_compositor::resolve_effective_is_dark_color_scheme(self.store, self.layout_tree.scene(), self.frame_hooks, Some(id));
                    self.ops.push(PaintOp::PluginBeforeBorders {
                        node_id: id, rect, radius, inherited_text_color: Rgba::from(rt.text_color), plugin_epoch, is_rtl, is_dark_color_scheme,
                    });
                }
                if let Some(shadows) = shadow_view {
                    let inset_bw = if style.border_style == BorderStyle::None {
                        0.0
                    } else {
                        style.border_width.max(0.0)
                    };
                    for sh in shadows.iter().rev().filter(|sh| sh.inset) {
                        if let Some(ref shape) = border_shape {
                            self.ops.push(PaintOp::DrawShapeShadow {
                                rect,
                                shape: shape.clone(),
                                offset_x: sh.offset_x,
                                offset_y: sh.offset_y,
                                blur_radius: sh.blur_radius,
                                spread_radius: sh.spread_radius,
                                color: ColorRgba::from(sh.color),
                                border_width: inset_bw,
                                inset: true,
                            });
                        } else {
                            self.ops.push(PaintOp::DrawShadow {
                                rect,
                                radius,
                                offset_x: sh.offset_x,
                                offset_y: sh.offset_y,
                                blur_radius: sh.blur_radius,
                                spread_radius: sh.spread_radius,
                                color: ColorRgba::from(sh.color),
                                border_width: inset_bw,
                                inset: true,
                                corner_curve: style.corner_curve,
                            });
                        }
                    }
                }
                if style.border_width > 0.0
                    && style.border_color.a > 0
                    && style.border_style != BorderStyle::None
                {
                    if let Some(ref shape) = border_shape {
                        self.ops.push(PaintOp::StrokeShape {
                            rect,
                            shape: shape.clone(),
                            width: style.border_width,
                            inset_px: 0.0,
                            color: style.border_color,
                            border_style: style.border_style,
                        });
                    } else if style.corner_curve == CornerCurve::Continuous && radius > 0.0 {
                        self.ops.push(PaintOp::StrokeContinuousRoundedRect {
                            rect,
                            radius,
                            width: style.border_width,
                            color: style.border_color,
                            border_style: style.border_style,
                        });
                    } else {
                        self.ops.push(PaintOp::StrokeRoundedRect {
                            rect,
                            radius,
                            width: style.border_width,
                            color: style.border_color,
                            border_style: style.border_style,
                        });
                    }
                }
            }
        }

        if phase != ItemPaintPhase::BgOnly && in_clip {
            let rt = self
                .resolved_text
                .get(id.index())
                .copied()
                .unwrap_or_default();
            let active_plugins = self.table_registry.retained().active_mask(self.store, id);
            if (active_plugins & self.table_registry.retained().suppresses_text_mask()) == 0 {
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
            if self.table_registry.retained().has_foreground_on(self.store, id) {
                let plugin_epoch = self.plugin_epochs.get(id.index()).copied().unwrap_or(0).max(self.base_plugin_epoch);
                let is_rtl = self.layout_tree.scene().style_cascade().is_rtl(self.store, id);
                let is_dark_color_scheme = nativeview_compositor::resolve_effective_is_dark_color_scheme(self.store, self.layout_tree.scene(), self.frame_hooks, Some(id));
                self.ops.push(PaintOp::Plugin {
                    node_id: id, rect, radius, inherited_text_color: Rgba::from(rt.text_color), plugin_epoch, is_rtl, is_dark_color_scheme,
                });
            }
            if emit_outline {
                self.emit_outline_op(rect, radius, style, border_shape.as_ref());
            }
        }
    }
}
