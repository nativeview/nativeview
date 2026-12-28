//! Inline zero-allocation LCA clip/scroll stack used by [`super::replay`].

use nativeview_engine::LayoutRect;
use nativeview_layout::ClipScrollIdx;

use nativeview_layout::intersect_rects;
use nativeview_tables::tables::{
    FadingEdgeExtents, compute_fading_edge_extents, compute_fading_edge_extents_rtl,
};

use super::{InlineStack, ReplaySink, INLINE_DEPTH};
use crate::property_tree::SCROLL_FLAG_RTL;
use crate::CompositorScene;

#[derive(Clone, Copy, Default)]
pub(super) struct ActiveClipEntry {
    pub(super) cs_idx: ClipScrollIdx,
    pub(super) pushed_clip: bool,
    pub(super) pushed_border_shape_clip: bool,
    pub(super) pushed_fading_edge: bool,
    pub(super) offset_after: (f32, f32),
    pub(super) clip_after: LayoutRect,
    pub(super) empty_clip: bool,
}

/// Inline zero-allocation stack of currently pushed [`ClipScrollIdx`] frames.
pub(super) struct ActiveClipStack {
    frames: InlineStack<ActiveClipEntry, INLINE_DEPTH>,
    base_clip: LayoutRect,
}

impl ActiveClipStack {
    #[inline]
    pub(super) fn new(base_clip: LayoutRect) -> Self {
        Self {
            frames: InlineStack::new(),
            base_clip,
        }
    }

    #[inline]
    fn top(&self) -> Option<ActiveClipEntry> {
        self.frames.top()
    }

    #[inline]
    fn push(&mut self, entry: ActiveClipEntry) {
        self.frames.push(entry);
    }

    #[inline]
    fn pop(&mut self) -> Option<ActiveClipEntry> {
        self.frames.pop()
    }

    #[inline]
    pub(super) fn current_idx(&self) -> ClipScrollIdx {
        self.top().map_or(ClipScrollIdx::NONE, |e| e.cs_idx)
    }

    #[inline]
    pub(super) fn current_offset(&self) -> (f32, f32) {
        self.top().map_or((0.0, 0.0), |e| e.offset_after)
    }

    #[inline]
    pub(super) fn current_clip(&self) -> LayoutRect {
        self.top().map_or(self.base_clip, |e| e.clip_after)
    }

    #[inline]
    pub(super) fn is_empty_clip(&self) -> bool {
        self.top().is_some_and(|e| e.empty_clip)
    }

    /// Resolves the accumulated scroll/sticky/top-layer offset at `target` without mutating the
    /// active clip stack (zero heap allocations up to depth 64).
    pub(super) fn offset_at(&self, scene: &CompositorScene, target: ClipScrollIdx) -> (f32, f32) {
        let cur_idx = self.current_idx();
        if target == cur_idx {
            return self.current_offset();
        }
        let mut chain_buf = [ClipScrollIdx::NONE; INLINE_DEPTH];
        let mut chain_len = 0usize;
        let mut chain_overflow: Option<Vec<ClipScrollIdx>> = None;
        let mut cur = target;
        let mut reached_cur = false;
        while cur.is_some() {
            if cur == cur_idx {
                reached_cur = true;
                break;
            }
            if chain_len < INLINE_DEPTH {
                chain_buf[chain_len] = cur;
                chain_len += 1;
            } else {
                let v = chain_overflow.get_or_insert_with(|| chain_buf.to_vec());
                v.push(cur);
            }
            cur = scene.stacking.clips[cur.index()].parent;
        }
        let mut off = if reached_cur {
            self.current_offset()
        } else {
            (0.0, 0.0)
        };
        let chain: &[ClipScrollIdx] = match chain_overflow.as_deref() {
            Some(v) => v,
            None => &chain_buf[..chain_len],
        };
        for &cs_idx in chain.iter().rev() {
            let cs = scene.stacking.clips[cs_idx.index()];
            if let Some(cidx) = scene.live_chunk_idx(cs.owner) {
                let tf = scene.props.transforms[cidx.index()];
                let delta = if cs.is_sticky() || cs.is_top_layer() {
                    (tf.sticky_x, tf.sticky_y)
                } else {
                    (0.0, 0.0)
                };
                let scroll_shift = if cs.has_scroll()
                    && tf.scroll_idx.is_some()
                    && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index())
                {
                    (sc.scroll_shift_x, sc.scroll_shift_y)
                } else {
                    (0.0, 0.0)
                };
                off = (
                    off.0 + delta.0 - scroll_shift.0,
                    off.1 + delta.1 - scroll_shift.1,
                );
            }
        }
        off
    }

    /// Transitions the active clip stack to `target` via LCA pop + top-down push (0 heap allocs
    /// up to depth 64).
    pub(super) fn transition_to<S: ReplaySink>(
        &mut self,
        scene: &CompositorScene,
        target: ClipScrollIdx,
        any_tf: bool,
        sink: &mut S,
    ) {
        if self.current_idx() == target {
            return;
        }
        let lca = scene.stacking.lca_clip(self.current_idx(), target);
        while self.current_idx() != lca {
            if let Some(entry) = self.pop() {
                if entry.pushed_fading_edge {
                    sink.pop_fading_edge();
                }
                if entry.pushed_border_shape_clip {
                    sink.pop_border_shape_clip();
                }
                if entry.pushed_clip {
                    sink.pop_clip();
                }
            }
        }
        let mut chain_buf = [ClipScrollIdx::NONE; INLINE_DEPTH];
        let mut chain_len = 0usize;
        let mut chain_overflow: Option<Vec<ClipScrollIdx>> = None;
        let mut cur = target;
        while cur != lca && cur.is_some() {
            if chain_len < INLINE_DEPTH {
                chain_buf[chain_len] = cur;
                chain_len += 1;
            } else {
                let v = chain_overflow.get_or_insert_with(|| chain_buf.to_vec());
                v.push(cur);
            }
            cur = scene.stacking.clips[cur.index()].parent;
        }
        let chain: &[ClipScrollIdx] = match chain_overflow.as_deref() {
            Some(v) => v,
            None => &chain_buf[..chain_len],
        };
        for &cs_idx in chain.iter().rev() {
            let cs = scene.stacking.clips[cs_idx.index()];
            let prev_off = self.current_offset();
            let prev_clip = self.current_clip();
            let prev_empty = self.is_empty_clip();

            let mut pushed_clip = false;
            let mut pushed_border_shape_clip = false;
            let mut pushed_fading_edge = false;
            let mut clip_after = prev_clip;
            let mut empty_clip = prev_empty;
            let mut delta = (0.0f32, 0.0f32);
            let mut scroll_shift = (0.0f32, 0.0f32);

            if let Some(cidx) = scene.live_chunk_idx(cs.owner) {
                let tf = scene.props.transforms[cidx.index()];
                let clip = scene.props.clips[cidx.index()];
                if cs.is_sticky() || cs.is_top_layer() {
                    delta = (tf.sticky_x, tf.sticky_y);
                }
                let world_rect = LayoutRect {
                    x: tf.base_x + prev_off.0 + delta.0,
                    y: tf.base_y + prev_off.1 + delta.1,
                    width: tf.width,
                    height: tf.height,
                };
                if cs.clips() {
                    if let Some((shape, bw)) = scene.props.border_shape(clip.clip_path_idx) {
                        sink.push_border_shape_clip(world_rect, shape, bw);
                        pushed_border_shape_clip = true;
                    } else {
                        sink.push_clip_curved(world_rect, clip.radius, clip.corner_curve);
                        pushed_clip = true;
                    }
                    if !any_tf && !prev_empty {
                        if let Some(inter) = intersect_rects(prev_clip, world_rect) {
                            clip_after = inter;
                        } else {
                            empty_clip = true;
                        }
                    }
                }
                if cs.has_scroll()
                    && tf.scroll_idx.is_some()
                    && let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index())
                {
                    scroll_shift = (sc.scroll_shift_x, sc.scroll_shift_y);
                    if sc.fading_edge_length > 0.0 {
                        let is_rtl = (sc.allow_axes & SCROLL_FLAG_RTL) != 0;
                        let (left, right) = if (sc.allow_axes & 1) != 0 {
                            compute_fading_edge_extents_rtl(
                                sc.scroll_raw_x,
                                sc.content_w,
                                tf.width,
                                sc.fading_edge_length,
                                is_rtl,
                            )
                        } else {
                            (0.0, 0.0)
                        };
                        let (top, bottom) = if (sc.allow_axes & 2) != 0 {
                            compute_fading_edge_extents(
                                sc.scroll_raw_y,
                                sc.content_h,
                                tf.height,
                                sc.fading_edge_length,
                            )
                        } else {
                            (0.0, 0.0)
                        };
                        let edges = FadingEdgeExtents { left, right, top, bottom };
                        if edges.is_active() {
                            sink.push_fading_edge(world_rect, edges);
                            pushed_fading_edge = true;
                        }
                    }
                }
            }

            self.push(ActiveClipEntry {
                cs_idx,
                pushed_clip,
                pushed_border_shape_clip,
                pushed_fading_edge,
                offset_after: (
                    prev_off.0 + delta.0 - scroll_shift.0,
                    prev_off.1 + delta.1 - scroll_shift.1,
                ),
                clip_after,
                empty_clip,
            });
        }
    }
}
