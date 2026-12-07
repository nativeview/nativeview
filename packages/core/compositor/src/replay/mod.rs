//! Zero-allocation iterative CSS 2.1 Appendix E traversal engine over [`super::CompositorScene`]
//! and its embedded [`nativeview_layout::StackingPlan`].
//! Clip stack, DisplayList, software, and Skia Canvas sinks live in sibling modules.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_layout::{ClipScrollIdx, ItemPaintPhase, ScopeIdx, ScopeKind, StackingBucket};
use nativeview_tables::clip::ClipShape;
use nativeview_tables::tables::{CornerCurve, FadingEdgeExtents, is_translucent_opacity};

mod clips;
pub mod display_list;

use nativeview_layout::{intersect_rects, intersects_clip, visible_item_band};

use self::clips::ActiveClipStack;
use crate::chunks::{LocalPaintOp, NodeChunkMeta};
use crate::hooks::{for_each_scrollbar_thumb, sanitize_scale};
use crate::property_tree::{ChunkIdx, TF_SHOW_SCROLLBARS};
use crate::CompositorScene;

pub(super) const INLINE_DEPTH: usize = 64;

/// Translates a node-local `LayoutRect` by world-space origin `(wx, wy)`.
#[inline]
pub fn translate_rect(local: LayoutRect, wx: f32, wy: f32) -> LayoutRect {
    LayoutRect {
        x: local.x + wx,
        y: local.y + wy,
        width: local.width,
        height: local.height,
    }
}

/// Snaps a world-space caret rect to physical device pixels and clamps horizontally inside
/// `[wx + min_local_x, wx + max_local_x - snapped_w]` (assuming axis-aligned ancestor transforms).
#[inline]
pub fn snap_world_rect(
    local: LayoutRect,
    min_local_x: f32,
    max_local_x: f32,
    wx: f32,
    wy: f32,
    scale: f32,
) -> LayoutRect {
    if !local.x.is_finite()
        || !local.y.is_finite()
        || !local.width.is_finite()
        || !local.height.is_finite()
        || !min_local_x.is_finite()
        || !max_local_x.is_finite()
        || !wx.is_finite()
        || !wy.is_finite()
    {
        return LayoutRect::default();
    }
    let s = sanitize_scale(scale);
    let raw_x = local.x + wx;
    let raw_y = local.y + wy;
    let snapped_w = (local.width.max(0.0) * s).round().max(1.0) / s;
    let min_x = wx + min_local_x;
    let max_x = (wx + max_local_x - snapped_w).max(min_x);
    let snapped_x = ((raw_x * s).round() / s).max(min_x).min(max_x);
    LayoutRect {
        x: snapped_x,
        y: (raw_y * s).round() / s,
        width: snapped_w,
        height: (local.height.max(0.0) * s).round().max(1.0) / s,
    }
}

#[derive(Clone, Copy)]
struct ReplayFrame {
    chunk_idx: ChunkIdx,
    cursor: u32,
    items_end: u32,
    clip_before_scope: ClipScrollIdx,
    scope_clip: ClipScrollIdx,
    world_rect: LayoutRect,
    parent_any_tf: bool,
    any_tf: bool,
    in_clip: bool,
    needs_step7_fg: bool,
    pushed_opacity: bool,
    pushed_tf: bool,
    pushed_clip_path: bool,
}

impl Default for ReplayFrame {
    fn default() -> Self {
        Self {
            chunk_idx: ChunkIdx::NONE,
            cursor: 0,
            items_end: 0,
            clip_before_scope: ClipScrollIdx::NONE,
            scope_clip: ClipScrollIdx::NONE,
            world_rect: LayoutRect::default(),
            parent_any_tf: false,
            any_tf: false,
            in_clip: false,
            needs_step7_fg: false,
            pushed_opacity: false,
            pushed_tf: false,
            pushed_clip_path: false,
        }
    }
}

pub(super) struct InlineStack<T: Copy + Default, const N: usize> {
    inline: [T; N],
    len: usize,
    overflow: Vec<T>,
}

impl<T: Copy + Default, const N: usize> InlineStack<T, N> {
    #[inline]
    pub(super) fn new() -> Self {
        Self {
            inline: [T::default(); N],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn push(&mut self, item: T) {
        if self.len < N {
            self.inline[self.len] = item;
        } else {
            self.overflow.push(item);
        }
        self.len += 1;
    }

    #[inline]
    pub(super) fn top(&self) -> Option<T> {
        if self.len == 0 {
            None
        } else if self.len <= N {
            Some(self.inline[self.len - 1])
        } else {
            self.overflow.last().copied()
        }
    }

    #[inline]
    pub(super) fn top_mut(&mut self) -> Option<&mut T> {
        if self.len == 0 {
            None
        } else if self.len <= N {
            Some(&mut self.inline[self.len - 1])
        } else {
            self.overflow.last_mut()
        }
    }

    #[inline]
    pub(super) fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        if self.len < N {
            Some(self.inline[self.len])
        } else {
            self.overflow.pop()
        }
    }
}

type ReplayStack = InlineStack<ReplayFrame, INLINE_DEPTH>;

/// Renderer-agnostic 2D paint sink driven by [`replay_scene_into`] in exact CSS 2.1 Appendix E
/// stacking order with zero heap allocations.
pub trait ReplaySink {
    /// Pushes a translucent group layer with opacity `alpha` in `[0.0, 1.0]`.
    fn push_opacity(&mut self, alpha: f32);
    /// Pops the most recently pushed opacity group layer.
    fn pop_opacity(&mut self);
    /// Pushes a 2D affine transform matrix (`[a, b, c, d, tx, ty]`).
    fn push_transform(&mut self, matrix: [f32; 6]);
    /// Pops the most recently pushed 2D transform matrix.
    fn pop_transform(&mut self);
    /// Pushes a world-space rounded rectangle clip region.
    fn push_clip(&mut self, rect: LayoutRect, radius: f32);
    /// Pushes a world-space rounded rectangle clip region with explicit [`CornerCurve`].
    #[inline]
    fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, _curve: CornerCurve) {
        self.push_clip(rect, radius);
    }
    /// Pops the most recently pushed clip region.
    fn pop_clip(&mut self);
    /// Pushes a CSS `clip-path` shape clip anchored to `rect`.
    #[inline]
    fn push_clip_path(&mut self, _rect: LayoutRect, _shape: &ClipShape) {}
    /// Pops the most recently pushed `clip-path` clip.
    #[inline]
    fn pop_clip_path(&mut self) {}
    /// Begins a scroll fading-edge alpha-mask layer over `rect`.
    #[inline]
    fn push_fading_edge(&mut self, _rect: LayoutRect, _edges: FadingEdgeExtents) {}
    /// Completes and composites the most recently pushed scroll fading-edge layer.
    #[inline]
    fn pop_fading_edge(&mut self) {}
    /// Paints one node-local [`LocalPaintOp`] anchored at world origin `(wx, wy)` with size `(width, height)`.
    fn paint_local_op(
        &mut self,
        scene: &CompositorScene,
        op: LocalPaintOp,
        wx: f32,
        wy: f32,
        width: f32,
        height: f32,
    );
    /// Paints an overlay scrollbar thumb in world coordinates.
    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba);
    /// Paints a modal top-layer backdrop fill over `rect`.
    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba);
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn paint_chunk_ops<S: ReplaySink>(
    scene: &CompositorScene,
    meta: &NodeChunkMeta,
    wx: f32,
    wy: f32,
    width: f32,
    height: f32,
    clip_rect: LayoutRect,
    clipped_empty: bool,
    any_tf: bool,
    in_clip: bool,
    phase: ItemPaintPhase,
    include_outline: bool,
    sink: &mut S,
) {
    if phase != ItemPaintPhase::FgOnly {
        for &sh_op in scene.arenas.shadow_slice(meta) {
            if let LocalPaintOp::DrawShadow {
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                ..
            } = sh_op
            {
                let sb = LayoutRect {
                    x: wx + offset_x - spread_radius,
                    y: wy + offset_y - spread_radius,
                    width: width + spread_radius * 2.0,
                    height: height + spread_radius * 2.0,
                };
                if any_tf
                    || (!clipped_empty
                        && intersects_clip(clip_rect, sb, blur_radius * 1.5 + 1.0))
                {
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
    let root_clip = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: scene.viewport_width.max(1.0),
        height: scene.viewport_height.max(1.0),
    };
    let mut stack = ReplayStack::new();
    let mut active_clips = ActiveClipStack::new(root_clip);

    if let Some(root_scope) = scene.stacking.root {
        replay_scope_tree(scene, root_scope, &mut active_clips, &mut stack, sink);
        active_clips.transition_to(scene, ClipScrollIdx::NONE, false, sink);
    }

    for i in 0..scene.stacking.top_layers.len() {
        let tl = scene.stacking.top_layers[i];
        if let Some(scrim) = tl.backdrop {
            sink.paint_backdrop(root_clip, scrim);
        }
        replay_scope_tree(scene, tl.scope, &mut active_clips, &mut stack, sink);
        active_clips.transition_to(scene, ClipScrollIdx::NONE, false, sink);
    }
}

fn replay_scope_tree<S: ReplaySink>(
    scene: &CompositorScene,
    start_scope: ScopeIdx,
    active_clips: &mut ActiveClipStack,
    stack: &mut ReplayStack,
    sink: &mut S,
) {
    enter_scope(scene, start_scope, false, active_clips, stack, sink);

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
            if !eff.effective_hidden {
                paint_chunk_ops(
                    scene,
                    &scene.chunks[cidx],
                    wr.x,
                    wr.y,
                    wr.width,
                    wr.height,
                    active_clips.current_clip(),
                    active_clips.is_empty_clip(),
                    any_tf,
                    in_clip,
                    ItemPaintPhase::FgOnly,
                    false,
                    sink,
                );
            }
            continue;
        }
        if top.cursor < top.items_end {
            let item = scene.stacking.ordered_items[top.cursor as usize];
            top.cursor += 1;
            let any_tf = top.any_tf;
            if item.child_scope.is_some() {
                enter_scope(scene, item.child_scope, any_tf, active_clips, stack, sink);
            } else if !item.hidden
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
                let world_rect = LayoutRect {
                    x: wx,
                    y: wy,
                    width: tf.width,
                    height: tf.height,
                };
                let clip_rect = active_clips.current_clip();
                let clipped_empty = active_clips.is_empty_clip();
                let in_clip = any_tf
                    || (!clipped_empty
                        && intersects_clip(
                            clip_rect,
                            world_rect,
                            1.0 + f32::from(eff.outline_outset_px),
                        ));
                paint_chunk_ops(
                    scene,
                    &scene.chunks[cidx.index()],
                    wx,
                    wy,
                    tf.width,
                    tf.height,
                    clip_rect,
                    clipped_empty,
                    any_tf,
                    in_clip,
                    item.paint_phase,
                    true,
                    sink,
                );
            }
        } else if let Some(done) = stack.pop() {
            let cidx = done.chunk_idx.index();
            let tf = &scene.props.transforms[cidx];
            let eff = &scene.props.effects[cidx];
            let meta = &scene.chunks[cidx];
            let draw_outline = !eff.effective_hidden && done.in_clip && meta.has_outline();
            let draw_scrollbars = !eff.effective_hidden
                && done.in_clip
                && (tf.flags & TF_SHOW_SCROLLBARS) != 0
                && tf.scroll_idx.is_some();
            if draw_outline || draw_scrollbars {
                active_clips.transition_to(scene, done.scope_clip, done.any_tf, sink);
                if draw_outline && let Some(op) = scene.arenas.op_outline(meta) {
                    sink.paint_local_op(
                        scene,
                        op,
                        done.world_rect.x,
                        done.world_rect.y,
                        done.world_rect.width,
                        done.world_rect.height,
                    );
                }
                if draw_scrollbars && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index()) {
                    for_each_scrollbar_thumb(
                        done.world_rect,
                        (sc.scroll_raw_x, sc.scroll_raw_y),
                        (sc.content_w, sc.content_h),
                        (sc.overscroll_x, sc.overscroll_y),
                        |r, rad, col| sink.paint_scrollbar_thumb(r, rad, col),
                    );
                }
            }
            if done.pushed_clip_path {
                active_clips.transition_to(scene, done.scope_clip, done.any_tf, sink);
                sink.pop_clip_path();
            }
            if done.pushed_tf {
                active_clips.transition_to(scene, done.scope_clip, done.any_tf, sink);
                sink.pop_transform();
            }
            if done.pushed_opacity {
                active_clips.transition_to(
                    scene,
                    done.clip_before_scope,
                    done.parent_any_tf,
                    sink,
                );
                sink.pop_opacity();
            }
        }
    }
}

fn enter_scope<S: ReplaySink>(
    scene: &CompositorScene,
    scope_idx: ScopeIdx,
    parent_any_tf: bool,
    active_clips: &mut ActiveClipStack,
    stack: &mut ReplayStack,
    sink: &mut S,
) {
    let Some(scope) = scene.stacking.scopes.get(scope_idx.index()).copied() else {
        return;
    };
    let Some(cidx) = scene.live_chunk_idx(scope.node_id) else {
        return;
    };
    let ci = cidx.index();
    let eff = scene.props.effects[ci];
    if eff.opacity <= 0.001 {
        return;
    }

    let pushed_opacity =
        scope.kind == ScopeKind::RealStackingContext && is_translucent_opacity(eff.opacity);
    let clip_before_scope = if pushed_opacity && scope.min_descendant_clip != scope.clip_scroll {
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
    if pushed_opacity {
        sink.push_opacity(eff.opacity);
    }
    if clip_before_scope != scope.clip_scroll {
        active_clips.transition_to(scene, scope.clip_scroll, parent_any_tf, sink);
    }

    let tf = scene.props.transforms[ci];
    let off = active_clips.current_offset();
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

    let pushed_tf = scope.has_transform && tf.has_transform();
    let any_tf = parent_any_tf || pushed_tf;
    if pushed_tf {
        sink.push_transform(
            tf.local_transform
                .to_surface_matrix_2d(wx, wy, tf.width, tf.height),
        );
    }
    let clip_node = scene.props.clips[ci];
    let pushed_clip_path = if clip_node.has_clip_path()
        && let Some(shape) = scene.props.clip_path(clip_node.clip_path_idx)
    {
        sink.push_clip_path(world_rect, shape);
        true
    } else {
        false
    };

    let clip_rect = active_clips.current_clip();
    let clipped_empty = active_clips.is_empty_clip();
    let in_clip = any_tf
        || (!clipped_empty
            && intersects_clip(
                clip_rect,
                world_rect,
                1.0 + f32::from(eff.outline_outset_px),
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

    if !eff.effective_hidden {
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
        if !eff.effective_hidden
            && in_clip
            && (tf.flags & TF_SHOW_SCROLLBARS) != 0
            && tf.scroll_idx.is_some()
            && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index())
        {
            for_each_scrollbar_thumb(
                world_rect,
                (sc.scroll_raw_x, sc.scroll_raw_y),
                (sc.content_w, sc.content_h),
                (sc.overscroll_x, sc.overscroll_y),
                |r, rad, col| sink.paint_scrollbar_thumb(r, rad, col),
            );
        }
        if pushed_clip_path {
            sink.pop_clip_path();
        }
        if pushed_tf {
            sink.pop_transform();
        }
        if pushed_opacity {
            active_clips.transition_to(scene, clip_before_scope, parent_any_tf, sink);
            sink.pop_opacity();
        }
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
        parent_any_tf,
        any_tf,
        in_clip,
        needs_step7_fg: split_step7,
        pushed_opacity,
        pushed_tf,
        pushed_clip_path,
    });
}
