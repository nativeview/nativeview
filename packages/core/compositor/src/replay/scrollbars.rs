//! Schedule a pseudo-stacking context's overlay controls at the end of its painted subtree.
//! Positioned descendants escape to the enclosing real context, including leaves with no scope.
//! Store only the displaced controls, and read geometry from the live property trees at replay.

use nativeview_engine::LayoutRect;
use nativeview_layout::{ScopeIdx, StackingBucket, intersects_clip};

use super::{ActiveClipStack, ReplayFilter, ReplaySink};
use crate::CompositorScene;
use crate::hooks::for_each_scrollbar_thumb_rtl;
use crate::property_tree::{ChunkIdx, SCROLL_FLAG_RTL, TF_SHOW_SCROLLBARS};

#[derive(Clone, Debug, Default)]
pub(crate) struct ScrollbarOrder {
    deferred: Vec<bool>,
    // (cursor immediately after the promoted item, owning scroller), in paint order.
    after: Vec<(u32, ScopeIdx)>,
}

impl CompositorScene {
    /// Called only when the stacking order changes. A reverse pass encounters the last
    /// promoted descendant first. Earlier items can stop at an already scheduled scroller
    /// since every ancestor up to the nearest real context has also been visited.
    pub(crate) fn order_scrollbars(&mut self) {
        let bars = &mut self.scrollbar_order;
        bars.after.clear();
        bars.deferred.clear();
        if self.props.scrolls.is_empty() {
            return;
        }
        bars.deferred.resize(self.props.scrolls.len(), false);
        bars.after.reserve(self.props.scrolls.len());
        for (i, item) in self.stacking.ordered_items.iter().enumerate().rev() {
            if !matches!(item.bucket, StackingBucket::Step8 | StackingBucket::PosSc) {
                continue;
            }
            let Some(child) = self.live_chunk_idx(item.node_id) else {
                continue;
            };
            let first = self.scrollbar_order.after.len();
            let mut parent = self.chunks[child.index()].parent_chunk;
            while parent.is_some() {
                let meta = &self.chunks[parent.index()];
                if meta.is_real_sc() {
                    break;
                }
                let scroll = self.props.transforms[parent.index()].scroll_idx;
                if scroll.is_some()
                    && let Some(scope) = self.stacking.scope_for_node(meta.node_id)
                {
                    if self.scrollbar_order.deferred[scroll.index()] {
                        break;
                    }
                    self.scrollbar_order.deferred[scroll.index()] = true;
                    self.scrollbar_order.after.push((i as u32 + 1, scope));
                }
                parent = meta.parent_chunk;
            }
            // Preserve inner-before-outer order when reversing the whole schedule.
            self.scrollbar_order.after[first..].reverse();
        }
        self.scrollbar_order.after.reverse();
    }
}

impl ScrollbarOrder {
    pub(super) fn first_in(&self, start: u32, end: u32) -> usize {
        let i = self.after.partition_point(|&(cursor, _)| cursor <= start);
        if self.after.get(i).is_some_and(|&(cursor, _)| cursor <= end) {
            i
        } else {
            usize::MAX
        }
    }

    pub(super) fn due(&self, index: usize, cursor: u32) -> Option<ScopeIdx> {
        self.after
            .get(index)
            .filter(|(at, _)| *at <= cursor)
            .map(|&(_, scope)| scope)
    }

    pub(super) fn deferred(&self, scroll: crate::property_tree::ScrollPropIdx) -> bool {
        self.deferred.get(scroll.index()).copied().unwrap_or(false)
    }
}

pub(super) fn paint_deferred<S: ReplaySink>(
    scene: &CompositorScene,
    scope: ScopeIdx,
    any_tf: bool,
    filter: ReplayFilter<'_>,
    clips: &mut ActiveClipStack,
    sink: &mut S,
) {
    let owner = scene.stacking.scopes[scope.index()];
    let Some(cidx) = scene.live_chunk_idx(owner.node_id) else {
        return;
    };
    let effect = &scene.props.effects[cidx.index()];
    let tf = &scene.props.transforms[cidx.index()];
    if effect.effective_hidden
        || effect.opacity <= 0.001
        || tf.flags & TF_SHOW_SCROLLBARS == 0
        || !filter.should_paint_node(scene, owner.node_id)
    {
        return;
    }
    // Leave the child's transform, scrolling clip and fading edge behind. The owner's
    // own clip chain can differ even from the child's ancestors (absolute/fixed content).
    clips.transition_to(scene, owner.clip_scroll, any_tf, sink);
    let (x, y) = clips.current_offset();
    let rect = LayoutRect {
        x: tf.base_x + x + tf.sticky_x,
        y: tf.base_y + y + tf.sticky_y,
        width: tf.width,
        height: tf.height,
    };
    if any_tf || (!clips.is_empty_clip() && intersects_clip(clips.current_clip(), rect, 1.0)) {
        paint(scene, cidx, rect, sink);
    }
}

pub(super) fn paint<S: ReplaySink>(
    scene: &CompositorScene,
    cidx: ChunkIdx,
    rect: LayoutRect,
    sink: &mut S,
) {
    let tf = &scene.props.transforms[cidx.index()];
    if let Some(sc) = scene.props.scrolls.get(tf.scroll_idx.index()) {
        for_each_scrollbar_thumb_rtl(
            rect,
            (sc.scroll_raw_x, sc.scroll_raw_y),
            (sc.content_w, sc.content_h),
            (sc.overscroll_x, sc.overscroll_y),
            (sc.allow_axes & SCROLL_FLAG_RTL) != 0,
            |r, rad, col| sink.paint_scrollbar_thumb(r, rad, col),
        );
    }
}
