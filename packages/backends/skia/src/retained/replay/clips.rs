//! Inline zero-allocation LCA clip/scroll stack used by [`super::replay`].

use nativeview_engine::LayoutRect;
use nativeview_layout::ClipScrollIdx;

use super::{ReplaySink, INLINE_DEPTH};
use crate::retained::CompositorScene;
use crate::display_list::intersect_rects;

#[derive(Clone, Copy, Default)]
pub(super) struct ActiveClipEntry {
    pub(super) cs_idx: ClipScrollIdx,
    pub(super) pushed_clip: bool,
    pub(super) offset_after: (f32, f32),
    pub(super) clip_after: LayoutRect,
    pub(super) empty_clip: bool,
}

/// Inline zero-allocation stack of currently pushed [`ClipScrollIdx`] frames.
pub(super) struct ActiveClipStack {
    inline: [ActiveClipEntry; INLINE_DEPTH],
    len: usize,
    overflow: Vec<ActiveClipEntry>,
    base_clip: LayoutRect,
}

impl ActiveClipStack {
    #[inline]
    pub(super) fn new(base_clip: LayoutRect) -> Self {
        Self {
            inline: [ActiveClipEntry::default(); INLINE_DEPTH],
            len: 0,
            overflow: Vec::new(),
            base_clip,
        }
    }

    #[inline]
    fn top(&self) -> Option<ActiveClipEntry> {
        if self.len == 0 {
            None
        } else if self.len <= INLINE_DEPTH {
            Some(self.inline[self.len - 1])
        } else {
            self.overflow.last().copied()
        }
    }

    #[inline]
    fn push(&mut self, entry: ActiveClipEntry) {
        if self.len < INLINE_DEPTH {
            self.inline[self.len] = entry;
        } else {
            self.overflow.push(entry);
        }
        self.len += 1;
    }

    #[inline]
    fn pop(&mut self) -> Option<ActiveClipEntry> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        if self.len < INLINE_DEPTH {
            Some(self.inline[self.len])
        } else {
            self.overflow.pop()
        }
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
            if let Some(entry) = self.pop()
                && entry.pushed_clip
            {
                sink.pop_clip();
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
                    sink.push_clip(world_rect, clip.radius);
                    pushed_clip = true;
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
                }
            }

            self.push(ActiveClipEntry {
                cs_idx,
                pushed_clip,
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
