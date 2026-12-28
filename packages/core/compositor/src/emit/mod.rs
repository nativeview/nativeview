//! Node-local paint-chunk emission and property-node population for [`super::CompositorScene`].

use nativeview_abi::num::canonical_f32;
use nativeview_abi::{xxh64, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    paragraph_runs, paragraph_text_str, LaidOutScene, StackingStyleSource, StoreLayoutEngine,
};
use nativeview_store::{NodeStore, Rgba};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, BoxShadows, Position, Scroll, TextContent,
};
use nativeview_tables::transform::Transform2D;

pub(crate) mod helpers;
mod promote;

pub use promote::{resolve_border_shape, resolve_clip_shape, resolve_filters, resolve_mask_image};

use self::helpers::{push_border_op, push_outline_op, push_ring_op, push_shadow_op, NodeShape};
use crate::chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
use crate::hooks::{
    normalize_text_align, CompositorFrameHooks, CompositorPlugins, NoFrameHooks,
    NoPlugins, PluginPaintPhase,
};
use crate::paragraph_arena::{has_focused_inline_run, is_plain_single_run_paragraph};
use crate::property_tree::{
    outline_outset_px_of, ring_outset_px_of, ClipNode, EffectNode, PropertyTrees, ScrollPropIdx,
    ScrollPropertyNode, TransformNode, SCROLL_FLAG_RTL, TF_HAS_TRANSFORM, TF_IS_STICKY,
    TF_IS_TOP_LAYER, TF_SHOW_SCROLLBARS,
};
use crate::sync::CompositorStackingStyleSource;

/// Deterministic `xxh64` digest of inherited text style + visibility + layout direction + color
/// scheme propagated to children, used to stop-prune subtree repaints whenever a descendant
/// overrides all changed fields.
#[inline]
pub fn compute_inherit_hash(
    text: ResolvedChunkText,
    effective_hidden: bool,
    is_rtl: bool,
    is_dark_color_scheme: bool,
) -> u64 {
    let mut bytes = [0u8; 20];
    bytes[0..2].copy_from_slice(&text.font_weight.to_le_bytes());
    bytes[2] = normalize_text_align(text.text_align) as u8;
    bytes[3] = u8::from(effective_hidden);
    bytes[4..8].copy_from_slice(&text.text_color.to_u32().to_le_bytes());
    let font_size_bits = canonical_f32(text.font_size).to_bits();
    bytes[8..12].copy_from_slice(&font_size_bits.to_le_bytes());
    bytes[12] = u8::from(is_rtl);
    bytes[13] = u8::from(is_dark_color_scheme);
    bytes[16..20].copy_from_slice(&text.font_variations.raw().to_le_bytes());
    xxh64(&bytes, 0)
}

/// Resolves `id`'s inherited layout direction from `inherited_rtl` and its cascaded `Layout::DIRECTION`.
#[inline]
pub(crate) fn resolve_node_is_rtl<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    id: NodeId,
    inherited_rtl: bool,
) -> bool {
    match layout_scene.style_cascade().own_direction(store, id) {
        nativeview_tables::tables::Direction::Ltr => false,
        nativeview_tables::tables::Direction::Rtl => true,
        nativeview_tables::tables::Direction::Inherit => inherited_rtl,
    }
}

/// Resolves a node's effective dark color-scheme state from `VisualSnapshot::color_scheme` and
/// its inherited parent state (`Auto` inherits, `Light`/`Dark` override for the subtree).
#[inline]
pub(crate) fn resolve_node_is_dark_color_scheme(
    style: &VisualSnapshot,
    inherited_dark: bool,
) -> bool {
    match style.color_scheme {
        nativeview_tables::tables::ColorSchemeHint::Light => false,
        nativeview_tables::tables::ColorSchemeHint::Dark => true,
        nativeview_tables::tables::ColorSchemeHint::Auto => inherited_dark,
    }
}

/// Walks ancestors from `start` up to root to resolve effective dark color scheme, falling back
/// to `layout_scene.media_env().color_scheme == ColorScheme::Dark`.
pub fn resolve_effective_is_dark_color_scheme<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    start: Option<NodeId>,
) -> bool {
    let mut cur = start;
    let mut hops = 0usize;
    while let Some(nid) = cur {
        if hops >= 256 {
            break;
        }
        hops += 1;
        let mut style = layout_scene.effective_visual(store, nid);
        frame_hooks.apply_visual(nid, &mut style);
        match style.color_scheme {
            nativeview_tables::tables::ColorSchemeHint::Light => return false,
            nativeview_tables::tables::ColorSchemeHint::Dark => return true,
            nativeview_tables::tables::ColorSchemeHint::Auto => {}
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    layout_scene.media_env().dark_mode
}

/// `(is_rtl, is_dark_color_scheme)` a top-layer root `id` inherits from its DOM ancestors,
/// including inline runs between it and its nearest box (an overlay card under an `rtl` link).
/// The full and dirty walks both resolve top-layer roots through it, so they always agree.
pub(crate) fn resolve_top_layer_rtl_dark<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    id: NodeId,
) -> (bool, bool) {
    let parent = store.parent(id).filter(|&p| p != id);
    (
        parent.is_some_and(|p| layout_scene.style_cascade().is_rtl(store, p)),
        resolve_effective_is_dark_color_scheme(store, layout_scene, frame_hooks, parent),
    )
}

/// Shared read-only inputs threaded into chunk emission and sync passes.
pub struct SceneSyncEnv<
    'a,
    L: StoreLayoutEngine,
    H: CompositorFrameHooks = NoFrameHooks,
    P: CompositorPlugins = NoPlugins,
> {
    /// Backing `NodeStore` containing all node tables and text/resource arenas.
    pub store: &'a NodeStore,
    /// Synchronized layout engine and computed style cascade.
    pub layout_scene: &'a LaidOutScene<L>,
    /// Currently keyboard-focused node, if any (used for inline focus rings and run styling).
    pub focused_node: Option<NodeId>,
    /// Static-dispatch animation and visual-override hooks.
    pub frame_hooks: &'a H,
    /// Static-dispatch table-system paint plugin provider.
    pub plugins: &'a P,
    /// Per-node plugin invalidation epochs indexed by `NodeId::index()`.
    pub plugin_epochs: &'a [u64],
    /// Global baseline plugin invalidation epoch.
    pub base_plugin_epoch: u64,
}

impl<'a, L: StoreLayoutEngine> SceneSyncEnv<'a, L, NoFrameHooks, NoPlugins> {
    /// Convenience constructor for renderers without custom frame hooks or table-system plugins.
    #[inline]
    pub const fn minimal(
        store: &'a NodeStore,
        layout_scene: &'a LaidOutScene<L>,
        focused_node: Option<NodeId>,
    ) -> Self {
        Self {
            store,
            layout_scene,
            focused_node,
            frame_hooks: &NoFrameHooks,
            plugins: &NoPlugins,
            plugin_epochs: &[],
            base_plugin_epoch: 0,
        }
    }
}

/// Resolves the effective plugin epoch for `id`, taking the max of its per-node slot and `base`.
#[inline]
pub fn resolve_plugin_epoch(epochs: &[u64], base: u64, id: NodeId) -> u64 {
    epochs.get(id.index()).copied().unwrap_or(0).max(base)
}

impl<L: StoreLayoutEngine, H: CompositorFrameHooks, P: CompositorPlugins>
    SceneSyncEnv<'_, L, H, P>
{
    #[inline]
    pub(crate) fn plugin_epoch_of(&self, id: NodeId) -> u64 {
        resolve_plugin_epoch(self.plugin_epochs, self.base_plugin_epoch, id)
    }

    #[inline]
    pub(crate) fn build_scroll_property_node(
        &self,
        id: NodeId,
        fallback_w: f32,
        fallback_h: f32,
    ) -> ScrollPropertyNode {
        let (scroll_shift_x, scroll_shift_y) =
            self.layout_scene.compositor_scroll_shift(self.store, id);
        let (scroll_raw_x, scroll_raw_y) = self.layout_scene.scroll_offset(id);
        let (overscroll_x, overscroll_y) = self.layout_scene.scroll_overscroll(id);
        let raw_content = self
            .layout_scene
            .scroll_content_size(self.store, id)
            .unwrap_or((fallback_w, fallback_h));
        let axes = self.layout_scene.scroll_axes_allow(self.store, id);
        let (content_w, content_h) = nativeview_layout::effective_scrollbar_content(
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: fallback_w,
                height: fallback_h,
            },
            raw_content,
            axes,
        );
        let fading_edge_length = self.layout_scene.effective_fading_edge_length(self.store, id);
        let is_rtl = self.layout_scene.style_cascade().is_rtl(self.store, id);
        let allow_axes = u8::from(axes.0)
            | (u8::from(axes.1) << 1)
            | if is_rtl { SCROLL_FLAG_RTL } else { 0 };
        ScrollPropertyNode {
            scroll_shift_x,
            scroll_shift_y,
            scroll_raw_x,
            scroll_raw_y,
            content_w,
            content_h,
            overscroll_x,
            overscroll_y,
            fading_edge_length,
            allow_axes,
        }
    }

    /// Populates `TransformNode`, `ClipNode`, `EffectNode`, and (sparsely) `scrolls` for `id`,
    /// returning the resolved non-identity local transform (if any) so callers can compare/damage
    /// before committing it via [`PropertyTrees::set_transform_slot`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_property_nodes(
        &self,
        id: NodeId,
        base_rect: LayoutRect,
        inherited_hidden: bool,
        style: &VisualSnapshot,
        tf_node: &mut TransformNode,
        clip_node: &mut ClipNode,
        effect_node: &mut EffectNode,
        props: &mut PropertyTrees,
    ) -> Option<Transform2D> {
        let style_src = CompositorStackingStyleSource::new(self.layout_scene, self.frame_hooks);
        let top_layer_box = self.top_layer_box(id);
        let (stx, sty, eff_w, eff_h, is_sticky) = if let Some(tl) = top_layer_box {
            (tl.x - base_rect.x, tl.y - base_rect.y, tl.width, tl.height, false)
        } else {
            let (sx, sy) = self.layout_scene.compute_sticky_delta(self.store, id);
            (sx, sy, base_rect.width, base_rect.height, style_src.position_of(self.store, id) == Position::Sticky)
        };
        let effective_tf = self
            .frame_hooks
            .resolve_transform(id, self.layout_scene.effective_transform(self.store, id))
            .filter(|t| !t.is_identity());

        let has_scroll_table = self.store.has::<Scroll>(id);
        let scroll_idx = if has_scroll_table || style_src.is_scrollable(self.store, id) {
            props.push_scroll(self.build_scroll_property_node(id, eff_w, eff_h))
        } else {
            ScrollPropIdx::NONE
        };

        tf_node.base_x = base_rect.x;
        tf_node.base_y = base_rect.y;
        tf_node.width = eff_w;
        tf_node.height = eff_h;
        tf_node.sticky_x = stx;
        tf_node.sticky_y = sty;
        tf_node.scroll_idx = scroll_idx;
        tf_node.flags = 0;
        if effective_tf.is_some() {
            tf_node.flags |= TF_HAS_TRANSFORM;
        }
        if is_sticky {
            tf_node.flags |= TF_IS_STICKY;
        }
        if style_src.shows_scrollbars(self.store, id) {
            tf_node.flags |= TF_SHOW_SCROLLBARS;
        }
        if top_layer_box.is_some() {
            tf_node.flags |= TF_IS_TOP_LAYER;
        }

        let is_contents = style_src.is_display_contents(self.store, id);
        clip_node.clips_children = !is_contents && style_src.clips_overflow(self.store, id);
        clip_node.radius = style.border_radius.max(0.0);
        clip_node.corner_curve = style.corner_curve;
        let clip_shape = self.resolve_clip_shape(id, is_contents, eff_w, eff_h);
        let border_shape = self.resolve_border_shape(id, is_contents);
        PropertyTrees::set_clip_slot(
            &mut props.clip_slots,
            &mut props.free_clip_slots,
            clip_node,
            clip_shape,
            border_shape,
            style.border_width.max(0.0),
        );

        let effective_hidden = style_src.visibility_hidden(self.store, id, inherited_hidden);
        effect_node.opacity = style.opacity;
        effect_node.mix_blend_mode = style.mix_blend_mode;
        let filters = self.resolve_filters(id, is_contents);
        let mask_image = self.resolve_mask_image(id, is_contents);
        let ring_outset = ring_outset_px_of(self.store, self.layout_scene, id);
        effect_node.paint_outset_px = outline_outset_px_of(style)
            .max(ring_outset)
            .saturating_add(filters.outset_px());
        effect_node.effective_hidden = effective_hidden;
        PropertyTrees::set_filter_slot(&mut props.filter_slots, &mut props.free_filter_slots, effect_node, filters);
        PropertyTrees::set_mask_slot(&mut props.mask_slots, &mut props.free_mask_slots, effect_node, mask_image);
        effective_tf
    }

    /// Re-emits all node-local shadow and body paint ops for `meta` into `arenas`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_chunk_local_ops(
        &self,
        id: NodeId,
        width: f32,
        height: f32,
        style: &VisualSnapshot,
        resolved_text: ResolvedChunkText,
        effective_hidden: bool,
        arenas: &mut ChunkArenas,
        meta: &mut NodeChunkMeta,
    ) {
        let prev_total = meta.shadow_len.as_usize() + meta.op_len.as_usize();
        let prev_cap = usize::from(meta.op_cap).max(prev_total);
        let prev_slot = (prev_cap > 0)
            .then_some((meta.shadow_start as usize, prev_cap))
            .filter(|&(start, cap)| {
                (meta.shadow_start as usize).saturating_add(meta.shadow_len.as_usize())
                    == meta.op_start as usize
                    && start.saturating_add(cap) <= arenas.ops.len()
            });
        arenas.retire_chunk_ops(meta);

        let local_rect = LayoutRect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let radius = style.border_radius.max(0.0);
        let corner_curve = style.corner_curve;
        let plugin_epoch = self.plugin_epoch_of(id);
        meta.plugin_epoch = plugin_epoch;

        if effective_hidden {
            return;
        }

        let shadow_view = self
            .layout_scene
            .effective_box_shadows_res(self.store, id)
            .and_then(|rid| self.store.resource::<BoxShadows>(rid));
        let mut border_shape = self.resolve_border_shape(id, false).map(NodeShape::Pending);
        let resolved_box_borders = self
            .layout_scene
            .style_cascade()
            .effective_box_borders(self.store, id)
            .map(|_| {
                self.layout_scene
                    .style_cascade()
                    .effective_resolved_box_borders(self.store, id, style)
            });
        let mut shared_borders_idx: Option<u32> = None;

        // Emit into `ops_scratch` by swapping with `ops`, then overwrite the chunk's prior slot
        // in-place when `new_total <= prev_total` so `:hover`/`:active`/`:focus`/`:drag-over`
        // transitions incur 0 arena churn and 0 heap allocations in steady state.
        arenas.ops_scratch.clear();
        std::mem::swap(&mut arenas.ops, &mut arenas.ops_scratch);

        // 1. Outer box shadows (CSS paints list back-to-front so index 0 is topmost).
        let shadow_start = arenas.ops.len() as u32;
        if let Some(shadows) = shadow_view {
            for sh in shadows.iter().rev().filter(|sh| !sh.inset) {
                push_shadow_op(arenas, border_shape.as_mut(), sh, radius, 0.0, false, corner_curve);
            }
        }
        let shadow_len = (arenas.ops.len() as u32) - shadow_start;

        // 2. Body ops in CSS paint order: BeforeBackground plugins -> background gradient/fill ->
        //    BeforeBorders plugins -> inset shadows -> border -> text -> Foreground plugins.
        let op_start = arenas.ops.len() as u32;

        let active_plugins = self.plugins.active_mask(self.store, id);
        let plugin_rtl = active_plugins != 0 && self.layout_scene.style_cascade().is_rtl(self.store, id);
        let plugin_dark = meta.is_dark_color_scheme();
        if (active_plugins & self.plugins.before_background_mask()) != 0 {
            arenas.ops.push(LocalPaintOp::Plugin {
                node_id: id,
                local_rect,
                radius,
                inherited_text_color: Rgba::from(resolved_text.text_color),
                plugin_epoch,
                phase: PluginPaintPhase::BeforeBackground,
                is_rtl: plugin_rtl,
                is_dark_color_scheme: plugin_dark,
            });
        }

        let mut painted_gradient = false;
        if let Some(fill_res) = self.layout_scene.effective_background_fill_res(self.store, id)
            && let Some(fill) = self.store.resource::<BackgroundFillRes>(fill_res)
        {
            let gradient_idx = arenas.push_gradient(fill.to_owned());
            if let Some(ref mut shape) = border_shape {
                let shape_idx = shape.idx(arenas);
                arenas.ops.push(LocalPaintOp::FillShapeGradient {
                    local_rect,
                    shape_idx,
                    gradient_idx,
                });
            } else {
                arenas.ops.push(LocalPaintOp::FillRoundedRectGradient {
                    local_rect,
                    radius,
                    gradient_idx,
                    corner_curve,
                });
            }
            painted_gradient = true;
        }
        if !painted_gradient && style.background.a > 0 {
            if let Some(ref mut shape) = border_shape {
                let shape_idx = shape.idx(arenas);
                arenas.ops.push(LocalPaintOp::FillShape {
                    local_rect,
                    shape_idx,
                    color: style.background,
                });
            } else {
                arenas.ops.push(LocalPaintOp::FillRoundedRect {
                    local_rect,
                    radius,
                    color: style.background,
                    corner_curve,
                });
            }
        }

        if (active_plugins & self.plugins.before_borders_mask()) != 0 {
            arenas.ops.push(LocalPaintOp::Plugin {
                node_id: id,
                local_rect,
                radius,
                inherited_text_color: Rgba::from(resolved_text.text_color),
                plugin_epoch,
                phase: PluginPaintPhase::BeforeBorders,
                is_rtl: plugin_rtl,
                is_dark_color_scheme: plugin_dark,
            });
        }

        if let Some(shadows) = shadow_view {
            let inset_bw = resolved_box_borders.as_ref().map_or_else(
                || if style.border_style == BorderStyle::None { 0.0 } else { style.border_width.max(0.0) },
                |rb| rb.uniform_width(),
            );
            for sh in shadows.iter().rev().filter(|sh| sh.inset) {
                push_shadow_op(arenas, border_shape.as_mut(), sh, radius, inset_bw, true, corner_curve);
            }
        }

        push_border_op(
            arenas,
            border_shape.as_mut(),
            local_rect,
            radius,
            corner_curve,
            style,
            resolved_box_borders.as_ref(),
            &mut shared_borders_idx,
        );

        let fg_op_offset = ((arenas.ops.len() as u32) - op_start).min(u16::MAX as u32) as u16;

        if (active_plugins & self.plugins.suppresses_text_mask()) == 0
            && self.store.has::<TextContent>(id)
        {
            let text_highlights = self.layout_scene.effective_text_highlights_res(self.store, id);
            let mut emitted_paragraph = false;
            if let Some(paras) = self.layout_scene.paragraphs()
                && let Some(&span) = paras.paragraph_of(id)
                && let Some(view) = paras.paragraph_view(self.store, id)
            {
                let runs = paragraph_runs(&view);
                if !runs.is_empty() && !paragraph_text_str(&view).is_empty() {
                    let has_focused = has_focused_inline_run(
                        self.store,
                        id,
                        runs,
                        self.focused_node,
                    );
                    let text_color_hooked = self.frame_hooks.overrides_text_color(id);
                    if !is_plain_single_run_paragraph(
                        self.store,
                        id,
                        &view,
                        resolved_text,
                        has_focused,
                        text_color_hooked,
                        text_highlights.is_some(),
                    ) {
                        let (cl, ct, cr, cb) =
                            self.layout_scene.paragraph_content_insets(self.store, id, width);
                        let content_rect = LayoutRect {
                            x: cl,
                            y: ct,
                            width: (width - cl - cr).max(0.0),
                            height: (height - ct - cb).max(0.0),
                        };
                        let para_slot = arenas.alloc_paragraph_slot();
                        let entry = &mut arenas.paragraphs[para_slot as usize];
                        entry.update_from_view(
                            self.store,
                            id,
                            &view,
                            span,
                            self.focused_node,
                            text_color_hooked.then_some((id, resolved_text.text_color)),
                            text_highlights,
                            plugin_dark,
                        );
                        let paint_hash = entry.paint_hash;
                        arenas.ops.push(LocalPaintOp::DrawParagraph { local_rect: content_rect, para_slot, paint_hash });
                        emitted_paragraph = true;
                    }
                }
            }
            if !emitted_paragraph && let Some(tc) = self.store.try_row::<TextContent>(id) {
                let text = tc.text();
                if !text.is_empty() && resolved_text.font_size > 0.0 && resolved_text.text_color.a > 0 {
                    let (cl, ct, cr, cb) = self.layout_scene.paragraph_content_insets(self.store, id, width);
                    let content_rect = LayoutRect {
                        x: local_rect.x + cl,
                        y: local_rect.y + ct,
                        width: (local_rect.width - cl - cr).max(0.0),
                        height: (local_rect.height - ct - cb).max(0.0),
                    };
                    if text_highlights.is_some() {
                        let para_slot = arenas.alloc_paragraph_slot();
                        let entry = &mut arenas.paragraphs[para_slot as usize];
                        entry.update_from_plain_text(
                            self.store, id, text, resolved_text.font_size, resolved_text.font_weight,
                            resolved_text.text_align, resolved_text.text_color, plugin_dark,
                            text_highlights,
                        );
                        let paint_hash = entry.paint_hash;
                        arenas.ops.push(LocalPaintOp::DrawParagraph { local_rect: content_rect, para_slot, paint_hash });
                    } else {
                        let (str_off, str_len) = arenas.push_str(text);
                        arenas.ops.push(LocalPaintOp::DrawText {
                            local_rect: content_rect, str_off, str_len,
                            font_size: resolved_text.font_size, font_weight: resolved_text.font_weight,
                            text_align: resolved_text.text_align, color: resolved_text.text_color,
                        });
                    }
                }
            }
        }

        if (active_plugins & self.plugins.foreground_mask()) != 0 {
            arenas.ops.push(LocalPaintOp::Plugin {
                node_id: id,
                local_rect,
                radius,
                inherited_text_color: Rgba::from(resolved_text.text_color),
                plugin_epoch,
                phase: PluginPaintPhase::Foreground,
                is_rtl: plugin_rtl,
                is_dark_color_scheme: plugin_dark,
            });
        }

        let has_ring = push_ring_op(
            arenas,
            border_shape.as_mut(),
            local_rect,
            radius,
            corner_curve,
            resolved_box_borders.as_ref(),
            &mut shared_borders_idx,
        );
        let has_outline = push_outline_op(
            arenas,
            border_shape.as_mut(),
            local_rect,
            radius,
            corner_curve,
            style,
        );
        meta.set_has_ring(has_ring);
        meta.set_has_outline(has_outline);

        let op_len = (arenas.ops.len() as u32) - op_start;
        std::mem::swap(&mut arenas.ops, &mut arenas.ops_scratch);
        let new_total = (shadow_len as usize) + (op_len as usize);
        if new_total == 0 {
            if let Some((slot_start, slot_cap)) = prev_slot {
                let base = slot_start as u32;
                meta.shadow_start = base;
                meta.op_start = base;
                meta.op_cap = u16::try_from(slot_cap).unwrap_or(u16::MAX);
            } else {
                meta.shadow_start = 0;
                meta.op_start = 0;
                meta.op_cap = 0;
            }
            meta.shadow_len = crate::chunks::OpCount::ZERO;
            meta.op_len = crate::chunks::OpCount::ZERO;
            meta.fg_op_offset = 0;
        } else if let Some((slot_start, slot_cap)) = prev_slot
            && new_total <= slot_cap
        {
            arenas.ops[slot_start..slot_start + new_total]
                .copy_from_slice(&arenas.ops_scratch[..new_total]);
            let base = slot_start as u32;
            meta.shadow_start = base;
            meta.shadow_len = crate::chunks::OpCount(shadow_len);
            meta.op_start = base + shadow_len;
            meta.op_len = crate::chunks::OpCount(op_len);
            meta.fg_op_offset = fg_op_offset;
            meta.op_cap = u16::try_from(slot_cap).unwrap_or(u16::MAX);
            arenas.dead_ops = arenas.dead_ops.saturating_sub(new_total);
            arenas.live_op_count += new_total;
        } else {
            let base = arenas.ops.len() as u32;
            arenas.ops.extend_from_slice(&arenas.ops_scratch[..new_total]);
            meta.shadow_start = base;
            meta.shadow_len = crate::chunks::OpCount(shadow_len);
            meta.op_start = base + shadow_len;
            meta.op_len = crate::chunks::OpCount(op_len);
            meta.fg_op_offset = fg_op_offset;
            meta.op_cap = u16::try_from(new_total).unwrap_or(u16::MAX);
            arenas.live_op_count += new_total;
        }
    }
}
