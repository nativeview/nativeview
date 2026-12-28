//! Zero-allocation iterative CSS 2.1 Appendix E traversal engine over [`super::CompositorScene`]
//! and its embedded [`nativeview_layout::StackingPlan`].
//! Clip stack, DisplayList, software, and Skia Canvas sinks live in sibling modules.

use nativeview_engine::LayoutRect;
use nativeview_layout::{
    ClipScrollIdx, ItemPaintPhase, ScopeIdx, ScopeKind, StackingBucket, intersect_rects,
    intersects_clip, visible_item_band,
};
use nativeview_tables::tables::{
    is_translucent_opacity, BackfaceVisibility, BlendMode, TransformStyle,
};
use nativeview_tables::transform::Mat4;

mod clips;
pub mod display_list;
pub mod filter;
mod scopes;
pub mod sdf_batch;
mod sink;

pub use self::filter::ReplayFilter;
pub use self::sdf_batch::{
    SDF_KIND_RECT, SDF_KIND_SHADOW, SdfBatchSink, SdfQuadInstance, UNCLIPPED_RECT,
};
pub use self::scopes::{DeferredScope, DeferredScopes, PoppedScope};
pub use self::sink::{ReplaySink, snap_world_rect, translate_rect};

use self::clips::ActiveClipStack;
use self::sink::{INLINE_DEPTH, InlineStack};
use crate::chunks::{LocalPaintOp, NodeChunkMeta};
use crate::hooks::for_each_scrollbar_thumb_rtl;
use crate::property_tree::{ChunkIdx, SCROLL_FLAG_RTL, TF_SHOW_SCROLLBARS};
use crate::CompositorScene;

#[derive(Clone, Copy)]
struct ReplayFrame {
    chunk_idx: ChunkIdx,
    cursor: u32,
    items_end: u32,
    clip_before_scope: ClipScrollIdx,
    scope_clip: ClipScrollIdx,
    world_rect: LayoutRect,
    child_mat: Mat4,
    parent_any_tf: bool,
    any_tf: bool,
    has_3d: bool,
    preserve_3d: bool,
    own_hidden_backface: bool,
    in_clip: bool,
    needs_step7_fg: bool,
    pushed_blend_mode: bool,
    pushed_opacity: bool,
    pushed_tf: bool,
    pushed_clip_path: bool,
    pushed_mask_image: bool,
    pushed_filter: bool,
    has_backdrop: bool,
}

impl Default for ReplayFrame {
    fn default() -> Self {
        Self {
            chunk_idx: ChunkIdx::NONE, cursor: 0, items_end: 0,
            clip_before_scope: ClipScrollIdx::NONE, scope_clip: ClipScrollIdx::NONE,
            world_rect: LayoutRect::default(), child_mat: Mat4::IDENTITY,
            parent_any_tf: false, any_tf: false, has_3d: false, preserve_3d: false,
            own_hidden_backface: false, in_clip: false, needs_step7_fg: false,
            pushed_blend_mode: false, pushed_opacity: false, pushed_tf: false,
            pushed_clip_path: false, pushed_mask_image: false, pushed_filter: false,
            has_backdrop: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pop_scope_layers<S: ReplaySink>(
    scene: &CompositorScene, active_clips: &mut ActiveClipStack, sink: &mut S,
    scope_clip: ClipScrollIdx, clip_before_scope: ClipScrollIdx, any_tf: bool, parent_any_tf: bool,
    pushed_filter: bool, pushed_mask_image: bool, pushed_clip_path: bool, pushed_tf: bool,
    pushed_opacity: bool, pushed_blend_mode: bool, has_backdrop: bool,
) {
    if pushed_filter {
        active_clips.transition_to(scene, scope_clip, any_tf, sink);
        sink.pop_filter();
    }
    if has_backdrop {
        let clip_after_tf = if pushed_tf { scope_clip } else { clip_before_scope };
        let tf_after_tf = if pushed_tf { any_tf } else { parent_any_tf };
        if pushed_mask_image || pushed_opacity || pushed_blend_mode || pushed_clip_path || pushed_tf {
            active_clips.transition_to(scene, clip_after_tf, tf_after_tf, sink);
        }
        if pushed_mask_image { sink.pop_mask_layer(); }
        if pushed_opacity { sink.pop_opacity(); }
        if pushed_blend_mode { sink.pop_blend_mode(); }
        if pushed_clip_path { sink.pop_clip_path(); }
        if pushed_tf { sink.pop_transform(); }
    } else if pushed_tf {
        if pushed_mask_image {
            active_clips.transition_to(scene, scope_clip, any_tf, sink);
            sink.pop_mask_layer();
        }
        if pushed_clip_path {
            active_clips.transition_to(scene, scope_clip, any_tf, sink);
            sink.pop_clip_path();
        }
        active_clips.transition_to(scene, scope_clip, any_tf, sink);
        sink.pop_transform();
        if pushed_opacity || pushed_blend_mode {
            active_clips.transition_to(scene, clip_before_scope, parent_any_tf, sink);
        }
        if pushed_opacity { sink.pop_opacity(); }
        if pushed_blend_mode { sink.pop_blend_mode(); }
    } else {
        if pushed_mask_image || pushed_clip_path || pushed_opacity || pushed_blend_mode {
            active_clips.transition_to(scene, clip_before_scope, parent_any_tf, sink);
        }
        if pushed_mask_image { sink.pop_mask_layer(); }
        if pushed_clip_path { sink.pop_clip_path(); }
        if pushed_opacity { sink.pop_opacity(); }
        if pushed_blend_mode { sink.pop_blend_mode(); }
    }
}

type ReplayStack = InlineStack<ReplayFrame, INLINE_DEPTH>;

#[inline]
#[allow(clippy::too_many_arguments)]
fn paint_chunk_ops<S: ReplaySink>(
    scene: &CompositorScene, meta: &NodeChunkMeta, wx: f32, wy: f32, width: f32, height: f32,
    clip_rect: LayoutRect, clipped_empty: bool, any_tf: bool, in_clip: bool,
    phase: ItemPaintPhase, include_outline: bool, sink: &mut S,
) {
    if phase != ItemPaintPhase::FgOnly {
        for &sh_op in scene.arenas.shadow_slice(meta) {
            if let LocalPaintOp::DrawShadow { offset_x, offset_y, blur_radius, spread_radius, .. }
            | LocalPaintOp::DrawShapeShadow { offset_x, offset_y, blur_radius, spread_radius, .. } = sh_op
            {
                let sb = LayoutRect {
                    x: wx + offset_x - spread_radius,
                    y: wy + offset_y - spread_radius,
                    width: width + spread_radius * 2.0,
                    height: height + spread_radius * 2.0,
                };
                if any_tf || (!clipped_empty && intersects_clip(clip_rect, sb, blur_radius * 1.5 + 1.0)) {
                    sink.paint_local_op(scene, sh_op, wx, wy, width, height);
                }
            }
        }
    }
    if in_clip {
        let slice = match (phase, include_outline) {
            (ItemPaintPhase::Full, true) => scene.arenas.op_slice(meta),
            (ItemPaintPhase::Full, false) => scene.arenas.op_slice_body(meta),
            (ItemPaintPhase::BgOnly, _) => scene.arenas.op_bg_slice(meta),
            (ItemPaintPhase::FgOnly, true) => scene.arenas.op_fg_slice(meta),
            (ItemPaintPhase::FgOnly, false) => scene.arenas.op_fg_slice_body(meta),
        };
        for &op in slice {
            sink.paint_local_op(scene, op, wx, wy, width, height);
        }
    }
}

/// Replays `scene` into `sink` in exact CSS 2.1 Appendix E stacking order (0 heap allocations up
/// to depth 64).
pub fn replay_scene_into<S: ReplaySink>(scene: &CompositorScene, sink: &mut S) {
    let viewport_rect = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: scene.viewport_width.max(1.0),
        height: scene.viewport_height.max(1.0),
    };
    replay_scene_into_clipped(scene, viewport_rect, sink);
}

/// Replays only the portion of `scene` intersecting `damage_bounds` into `sink` in exact CSS 2.1
/// Appendix E stacking order (0 heap allocations up to depth 64). Short-circuits in O(1) when
/// `damage_bounds` does not intersect the scene viewport.
pub fn replay_scene_into_clipped<S: ReplaySink>(
    scene: &CompositorScene,
    damage_bounds: LayoutRect,
    sink: &mut S,
) {
    replay_scene_into_filtered(scene, damage_bounds, ReplayFilter::NONE, sink);
}

/// Replays `scene` intersecting `damage_bounds` into `sink` while applying [`ReplayFilter`]
/// (subtree isolation and/or node exclusion masks) with zero heap allocations.
pub fn replay_scene_into_filtered<S: ReplaySink>(
    scene: &CompositorScene,
    damage_bounds: LayoutRect,
    filter: ReplayFilter<'_>,
    sink: &mut S,
) {
    let viewport_rect = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: scene.viewport_width.max(1.0),
        height: scene.viewport_height.max(1.0),
    };
    let root_clip = if filter.subtree_root.is_some() {
        if damage_bounds.width.is_finite() && damage_bounds.height.is_finite() && damage_bounds.width > 0.0 && damage_bounds.height > 0.0 {
            damage_bounds
        } else {
            return;
        }
    } else if let Some(rc) = intersect_rects(viewport_rect, damage_bounds) {
        rc
    } else {
        return;
    };
    let mut stack = ReplayStack::new();
    let mut active_clips = ActiveClipStack::new(root_clip);

    if let Some(root_scope) = scene.stacking.root {
        replay_scope_tree(scene, root_scope, filter, &mut active_clips, &mut stack, sink);
        active_clips.transition_to(scene, ClipScrollIdx::NONE, false, sink);
    }

    for i in 0..scene.stacking.top_layers.len() {
        let tl = scene.stacking.top_layers[i];
        let tl_node = scene.stacking.scopes[tl.scope.index()].node_id;
        if filter.subtree_root.is_none()
            && !filter.is_excluded(scene, tl_node)
            && let Some(scrim) = tl.backdrop
        {
            sink.paint_backdrop(viewport_rect, scrim);
        }
        replay_scope_tree(scene, tl.scope, filter, &mut active_clips, &mut stack, sink);
        active_clips.transition_to(scene, ClipScrollIdx::NONE, false, sink);
    }
}

fn replay_scope_tree<S: ReplaySink>(
    scene: &CompositorScene,
    start_scope: ScopeIdx,
    filter: ReplayFilter<'_>,
    active_clips: &mut ActiveClipStack,
    stack: &mut ReplayStack,
    sink: &mut S,
) {
    enter_scope(scene, start_scope, false, filter, active_clips, stack, sink);

    while let Some(top) = stack.top_mut() {
        if top.needs_step7_fg
            && (top.cursor == top.items_end
                || (scene.stacking.ordered_items[top.cursor as usize].bucket as u8)
                    >= (StackingBucket::InFlowInline as u8))
        {
            top.needs_step7_fg = false;
            let scope_clip = top.scope_clip;
            let any_tf = top.any_tf;
            let cidx = top.chunk_idx.index();
            let wr = top.world_rect;
            let in_clip = top.in_clip;
            active_clips.transition_to(scene, scope_clip, any_tf, sink);
            let eff = scene.props.effects[cidx];
            if !eff.effective_hidden
                && !top.own_hidden_backface
                && filter.should_paint_node(scene, scene.chunks[cidx].node_id)
            {
                paint_chunk_ops(
                    scene, &scene.chunks[cidx], wr.x, wr.y, wr.width, wr.height,
                    active_clips.current_clip(), active_clips.is_empty_clip(),
                    any_tf, in_clip, ItemPaintPhase::FgOnly, false, sink,
                );
            }
            continue;
        }
        if top.cursor < top.items_end {
            let item = scene.stacking.ordered_items[top.cursor as usize];
            top.cursor += 1;
            let any_tf = top.any_tf;
            if item.child_scope.is_some() {
                enter_scope(scene, item.child_scope, any_tf, filter, active_clips, stack, sink);
            } else if !item.hidden
                && filter.should_paint_node(scene, item.node_id)
                && let Some(cidx) = scene.live_chunk_idx(item.node_id)
            {
                let eff = scene.props.effects[cidx.index()];
                if eff.opacity <= 0.001 || eff.effective_hidden {
                    continue;
                }
                active_clips.transition_to(scene, item.clip_scroll, any_tf, sink);
                let tf = scene.props.transforms[cidx.index()];
                let off = active_clips.current_offset();
                let wx = tf.base_x + off.0;
                let wy = tf.base_y + off.1;
                let world_rect = LayoutRect { x: wx, y: wy, width: tf.width, height: tf.height };
                let clip_rect = active_clips.current_clip();
                let clipped_empty = active_clips.is_empty_clip();
                let in_clip = any_tf
                    || (!clipped_empty && intersects_clip(clip_rect, world_rect, 1.0 + f32::from(eff.paint_outset_px)));
                paint_chunk_ops(
                    scene, &scene.chunks[cidx.index()], wx, wy, tf.width, tf.height,
                    clip_rect, clipped_empty, any_tf, in_clip, item.paint_phase, true, sink,
                );
            }
        } else if let Some(done) = stack.pop() {
            let cidx = done.chunk_idx.index();
            let tf = &scene.props.transforms[cidx];
            let eff = &scene.props.effects[cidx];
            let meta = &scene.chunks[cidx];
            let paint_self = filter.should_paint_node(scene, meta.node_id);
            let draw_trailing = paint_self
                && !eff.effective_hidden
                && !done.own_hidden_backface
                && done.in_clip
                && meta.trailing_op_count() > 0;
            let draw_scrollbars = paint_self
                && !eff.effective_hidden
                && !done.own_hidden_backface
                && done.in_clip
                && (tf.flags & TF_SHOW_SCROLLBARS) != 0
                && tf.scroll_idx.is_some();
            if draw_trailing || draw_scrollbars {
                active_clips.transition_to(scene, done.scope_clip, done.any_tf, sink);
                if draw_trailing {
                    for &op in scene.arenas.op_trailing(meta) {
                        sink.paint_local_op(
                            scene, op, done.world_rect.x, done.world_rect.y,
                            done.world_rect.width, done.world_rect.height,
                        );
                    }
                }
                if draw_scrollbars && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index()) {
                    for_each_scrollbar_thumb_rtl(
                        done.world_rect,
                        (sc.scroll_raw_x, sc.scroll_raw_y),
                        (sc.content_w, sc.content_h),
                        (sc.overscroll_x, sc.overscroll_y),
                        (sc.allow_axes & SCROLL_FLAG_RTL) != 0,
                        |r, rad, col| sink.paint_scrollbar_thumb(r, rad, col),
                    );
                }
            }
            pop_scope_layers(
                scene, active_clips, sink, done.scope_clip, done.clip_before_scope,
                done.any_tf, done.parent_any_tf, done.pushed_filter, done.pushed_mask_image,
                done.pushed_clip_path, done.pushed_tf, done.pushed_opacity, done.pushed_blend_mode,
                done.has_backdrop,
            );
        }
    }
}

fn enter_scope<S: ReplaySink>(
    scene: &CompositorScene,
    scope_idx: ScopeIdx,
    parent_any_tf: bool,
    filter: ReplayFilter<'_>,
    active_clips: &mut ActiveClipStack,
    stack: &mut ReplayStack,
    sink: &mut S,
) {
    let Some(scope) = scene.stacking.scopes.get(scope_idx.index()).copied() else {
        return;
    };
    if filter.is_excluded(scene, scope.node_id) {
        return;
    }
    let Some(cidx) = scene.live_chunk_idx(scope.node_id) else {
        return;
    };
    let ci = cidx.index();
    let eff = scene.props.effects[ci];
    if eff.opacity <= 0.001 {
        return;
    }

    let pushed_blend_mode = scope.kind == ScopeKind::RealStackingContext
        && eff.mix_blend_mode != BlendMode::Normal;
    let pushed_opacity =
        scope.kind == ScopeKind::RealStackingContext && is_translucent_opacity(eff.opacity);
    let tf = scene.props.transforms[ci];
    let local_tf = scene.props.local_transform_or_identity(&tf);
    let (parent_mat, parent_has_3d, parent_preserve_3d) = stack
        .top()
        .map_or((Mat4::IDENTITY, false, false), |f| (f.child_mat, f.has_3d, f.preserve_3d));
    let own_has_ops = scope.has_transform && local_tf.has_transform_ops();
    let scope_has_3d = parent_has_3d || (scope.has_transform && local_tf.has_3d());
    let clip_node = scene.props.clips[ci];
    let clip_path_shape = clip_node
        .has_clip_path()
        .then(|| scene.props.clip_path(clip_node.clip_path_idx))
        .flatten();
    let pushed_clip_path = clip_path_shape.is_some();
    let mask_image = (scope.kind == ScopeKind::RealStackingContext)
        .then(|| scene.props.mask_image(&eff))
        .flatten();
    let pushed_mask_image = mask_image.is_some();

    let clip_before_scope = if (pushed_blend_mode || pushed_opacity || pushed_clip_path || pushed_mask_image)
        && scope.min_descendant_clip != scope.clip_scroll
    {
        scope.min_descendant_clip
    } else {
        scope.clip_scroll
    };
    active_clips.transition_to(scene, clip_before_scope, parent_any_tf, sink);
    // O(1) fast clip-walk skip: when the enclosing clip is already empty and no descendant escapes
    // `scope.clip_scroll`, neither `scope` nor any descendant can paint a single visible pixel.
    if !parent_any_tf && active_clips.is_empty_clip() && scope.min_descendant_clip == scope.clip_scroll
    {
        return;
    }

    let off = active_clips.offset_at(scene, scope.clip_scroll);
    let delta = if scope.is_sticky() || scope.is_top_layer() {
        (tf.sticky_x, tf.sticky_y)
    } else {
        (0.0, 0.0)
    };
    let wx = tf.base_x + off.0 + delta.0;
    let wy = tf.base_y + off.1 + delta.1;
    let world_rect = LayoutRect {
        x: wx,
        y: wy,
        width: tf.width,
        height: tf.height,
    };

    let own_local_3d = if scope_has_3d && own_has_ops {
        local_tf.to_surface_matrix_3d(wx, wy, tf.width, tf.height)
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
        && own_mat.is_backface(wx + tf.width * 0.5, wy + tf.height * 0.5);
    let scope_preserve_3d =
        scope.has_transform && local_tf.transform_style == TransformStyle::Preserve3d;
    if own_hidden_backface && !scope_preserve_3d {
        return;
    }

    let child_persp = scope.has_transform
        .then(|| local_tf.to_child_perspective_matrix(wx, wy, tf.width, tf.height))
        .flatten();
    let pushed_tf = own_has_ops || child_persp.is_some();

    let own_hidden = eff.effective_hidden
        || own_hidden_backface
        || !filter.should_paint_node(scene, scope.node_id);
    let filters = scene.props.filters(&eff).filter(|_| !own_hidden);
    let has_backdrop = filters.is_some_and(|f| !f.backdrop.is_empty());
    let pushed_opacity = pushed_opacity || has_backdrop;

    if !has_backdrop && pushed_blend_mode { sink.push_blend_mode(eff.mix_blend_mode); }
    if !has_backdrop && pushed_opacity { sink.push_opacity(eff.opacity); }
    if !pushed_tf {
        if let Some(shape) = clip_path_shape { sink.push_clip_path(world_rect, shape); }
        if has_backdrop && pushed_blend_mode { sink.push_blend_mode(eff.mix_blend_mode); }
        if has_backdrop { sink.push_opacity(eff.opacity); }
        if let Some(mask) = mask_image { sink.push_mask_layer(world_rect, mask); }
    }
    if clip_before_scope != scope.clip_scroll {
        active_clips.transition_to(scene, scope.clip_scroll, parent_any_tf, sink);
    }

    let any_tf = parent_any_tf || pushed_tf;
    let flatten_prefix = parent_has_3d && !parent_preserve_3d;
    let push_m4 = |m: Mat4| if flatten_prefix { Mat4::IDENTITY.flatten_z().mul(&m) } else { m };
    if own_has_ops {
        if local_tf.has_3d() { sink.push_transform_3d(push_m4(own_local_3d).0); }
        else { sink.push_transform(local_tf.to_surface_matrix_2d(wx, wy, tf.width, tf.height)); }
        if let Some(shape) = clip_path_shape { sink.push_clip_path(world_rect, shape); }
        if has_backdrop && pushed_blend_mode { sink.push_blend_mode(eff.mix_blend_mode); }
        if has_backdrop { sink.push_opacity(eff.opacity); }
        if let Some(mask) = mask_image { sink.push_mask_layer(world_rect, mask); }
    } else if let Some(p) = child_persp {
        let p_push = if parent_has_3d && !scope_preserve_3d { Mat4::IDENTITY.flatten_z().mul(&p) } else { p };
        sink.push_transform_3d(p_push.0);
        if let Some(shape) = clip_path_shape { sink.push_clip_path(world_rect, shape); }
        if has_backdrop && pushed_blend_mode { sink.push_blend_mode(eff.mix_blend_mode); }
        if has_backdrop { sink.push_opacity(eff.opacity); }
        if let Some(mask) = mask_image { sink.push_mask_layer(world_rect, mask); }
    }

    let mut child_mat = if scope_has_3d && !scope_preserve_3d { own_mat.flatten_z() } else { own_mat };
    if let Some(p) = child_persp { child_mat = child_mat.mul(&p); }
    let children_keep_z = scope_preserve_3d || child_persp.is_some();

    // `backdrop-filter` samples what is behind the node before its own paint; `filter` then
    // groups the node's paint and subtree (innermost, in its transformed local space).
    if let Some(f) = filters
        && !f.backdrop.is_empty()
    {
        let border_shape = clip_node
            .has_clip_slot()
            .then(|| &scene.props.clip_slots[clip_node.clip_path_idx as usize].border_shape)
            .filter(|s| !s.is_none());
        sink.paint_backdrop_filter(world_rect, clip_node.radius, clip_node.corner_curve, border_shape, &f.backdrop);
    }
    let pushed_filter = filters.is_some_and(|f| !f.content.is_empty());
    if let Some(f) = filters.filter(|_| pushed_filter) {
        sink.push_filter(&f.content);
    }

    let clip_rect = active_clips.current_clip();
    let clipped_empty = active_clips.is_empty_clip();
    let in_clip = any_tf
        || (!clipped_empty
            && intersects_clip(
                clip_rect,
                world_rect,
                1.0 + f32::from(eff.paint_outset_px),
            ));

    let meta = &scene.chunks[ci];
    let has_fg_ops = (meta.fg_op_offset as usize) < (meta.body_op_len() as usize);
    let has_pre_step7 = !scope.items_len.is_empty()
        && (scene.stacking.ordered_items[scope.items_start as usize].bucket as u8)
            < (StackingBucket::InFlowInline as u8);
    let split_step7 = has_fg_ops && has_pre_step7;
    let initial_phase = if split_step7 {
        ItemPaintPhase::BgOnly
    } else {
        ItemPaintPhase::Full
    };

    if !own_hidden {
        paint_chunk_ops(
            scene,
            meta,
            wx,
            wy,
            tf.width,
            tf.height,
            clip_rect,
            clipped_empty,
            any_tf,
            in_clip,
            initial_phase,
            scope.items_len.is_empty(),
            sink,
        );
    }

    if scope.items_len.is_empty() {
        if !own_hidden
            && in_clip
            && (tf.flags & TF_SHOW_SCROLLBARS) != 0
            && tf.scroll_idx.is_some()
            && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index())
        {
            for_each_scrollbar_thumb_rtl(
                world_rect,
                (sc.scroll_raw_x, sc.scroll_raw_y),
                (sc.content_w, sc.content_h),
                (sc.overscroll_x, sc.overscroll_y),
                (sc.allow_axes & SCROLL_FLAG_RTL) != 0,
                |r, rad, col| sink.paint_scrollbar_thumb(r, rad, col),
            );
        }
        pop_scope_layers(
            scene, active_clips, sink, scope.clip_scroll, clip_before_scope,
            any_tf, parent_any_tf, pushed_filter, pushed_mask_image,
            pushed_clip_path, pushed_tf, pushed_opacity, pushed_blend_mode,
            has_backdrop,
        );
        return;
    }

    let mut cursor = scope.items_start;
    let mut items_end = scope.items_start + scope.items_len.get();
    if !any_tf && scope.clips() {
        let child_clip = if clipped_empty {
            None
        } else {
            intersect_rects(clip_rect, world_rect)
        };
        if let Some(c_clip) = child_clip {
            let band = scene.stacking.scope_band(scope_idx);
            if !split_step7 && scope.neg_end == 0 && band.is_active() {
                let scroll_shift = if tf.scroll_idx.is_some()
                    && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index())
                {
                    (sc.scroll_shift_x, sc.scroll_shift_y)
                } else {
                    (0.0, 0.0)
                };
                let child_off = (
                    off.0 + delta.0 - scroll_shift.0,
                    off.1 + delta.1 - scroll_shift.1,
                );
                let span = &scene.stacking.ordered_items[cursor as usize..items_end as usize];
                let (lo, hi) = visible_item_band(band, span, c_clip, child_off, 0.0, |nid| {
                    let nci = scene.live_chunk_idx(nid)?.index();
                    let ntf = scene.props.transforms[nci];
                    Some(LayoutRect {
                        x: ntf.base_x,
                        y: ntf.base_y,
                        width: ntf.width,
                        height: ntf.height,
                    })
                });
                cursor = scope.items_start + lo as u32;
                items_end = scope.items_start + hi as u32;
            }
        } else if scope.all_descendants_clipped_by_self() {
            // Scope clips all descendants to `world_rect`, which is disjoint from `clip_rect`.
            cursor = items_end;
        }
    }

    stack.push(ReplayFrame {
        chunk_idx: cidx,
        cursor,
        items_end,
        clip_before_scope,
        scope_clip: scope.clip_scroll,
        world_rect,
        child_mat,
        parent_any_tf,
        any_tf,
        has_3d: scope_has_3d,
        preserve_3d: children_keep_z,
        own_hidden_backface,
        in_clip,
        needs_step7_fg: split_step7,
        pushed_blend_mode,
        pushed_opacity,
        pushed_tf,
        pushed_clip_path,
        pushed_mask_image,
        pushed_filter,
        has_backdrop,
    });
}
