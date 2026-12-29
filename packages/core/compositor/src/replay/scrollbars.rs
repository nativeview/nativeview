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
        bars.clear();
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
            if self.props.effects[child.index()].transparent()
                || (item.hidden
                    && (item.child_scope.is_none()
                        || self.stacking.scopes[item.child_scope.index()]
                            .items_len
                            .is_empty()))
            {
                continue;
            }
            let first = self.scrollbar_order.after.len();
            let mut parent = self.chunks[child.index()].parent_chunk;
            while parent.is_some() {
                let meta = &self.chunks[parent.index()];
                if meta.is_real_sc() {
                    break;
                }
                let transform = &self.props.transforms[parent.index()];
                let scroll = transform.scroll_idx;
                if scroll.is_some()
                    && transform.flags & TF_SHOW_SCROLLBARS != 0
                    && let Some(scope) = self.stacking.scope_for_node(meta.node_id)
                {
                    // An absolute or fixed box can escape this scroller but still
                    // participate in an outer one. Follow its containing-block clips.
                    let clip = self.stacking.scope_child_cs(scope);
                    if clip.is_none() || self.stacking.lca_clip(item.clip_scroll, clip) != clip {
                        parent = meta.parent_chunk;
                        continue;
                    }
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
    pub(crate) fn clear(&mut self) {
        self.after.clear();
        self.deferred.clear();
    }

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
        || effect.transparent()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalPaintOp, SceneSyncEnv, SyncCommitParams, replay_scene_into_clipped};
    use nativeview_abi::ColorRgba;
    use nativeview_engine::Viewport;
    use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Isolation, Layout, Overflow, Position, Scroll, ScrollAxes, Scrollbars, Visibility, Visual,
    };

    fn scene(bars: Scrollbars, hidden_leaf: bool) -> CompositorScene {
        let viewport = Viewport {
            width: 200.0,
            height: 300.0,
            scale_factor: 1.0,
        };
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let clip = tx.create();
        let scroller = tx.create();
        let row = tx.create();
        for (id, height) in [
            (NodeId::ROOT, 300.0),
            (clip, 100.0),
            (scroller, 100.0),
            (row, 400.0),
        ] {
            tx.edit::<Layout>(id)
                .width(Length::points(200.0))
                .height(Length::points(height))
                .flex_shrink(0.0);
        }
        tx.edit::<Visual>(clip)
            .isolation(Isolation::Isolate)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(scroller)
            .axes(ScrollAxes::Vertical)
            .scrollbars(bars);
        tx.edit::<Layout>(row).position(Position::Relative);
        if hidden_leaf {
            tx.edit::<Visual>(row).visibility(Visibility::Hidden);
        }
        tx.set_children(scroller, &[row]);
        tx.set_children(clip, &[scroller]);
        tx.set_children(NodeId::ROOT, &[clip]);
        tx.commit_into(&mut changes);
        let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
        layout.set_viewport(viewport);
        layout.commit_frame(&store, &changes);
        let mut scene = CompositorScene::new();
        scene.sync_commit(
            &SceneSyncEnv::minimal(&store, &layout, None),
            SyncCommitParams {
                changes: &changes,
                viewport,
                viewport_dirty: true,
                layout_ran: true,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        scene
    }

    #[derive(Default)]
    struct Probe {
        clips: usize,
        thumbs: usize,
    }

    impl ReplaySink for Probe {
        fn push_opacity(&mut self, _: f32) {}
        fn pop_opacity(&mut self) {}
        fn push_transform(&mut self, _: [f32; 6]) {}
        fn pop_transform(&mut self) {}
        fn push_clip(&mut self, _: LayoutRect, _: f32) {
            self.clips += 1;
        }
        fn pop_clip(&mut self) {}
        fn paint_local_op(
            &mut self,
            _: &CompositorScene,
            _: LocalPaintOp,
            _: f32,
            _: f32,
            _: f32,
            _: f32,
        ) {
        }
        fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {
            self.thumbs += 1;
        }
        fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
    }

    #[test]
    fn culled_context_skips_deferred_thumb_and_ancestor_clip_transitions() {
        let scene = scene(Scrollbars::Auto, false);
        assert_eq!(scene.scrollbar_order.after.len(), 1);
        let mut probe = Probe::default();
        replay_scene_into_clipped(
            &scene,
            LayoutRect {
                x: 0.0,
                y: 200.0,
                width: 200.0,
                height: 80.0,
            },
            &mut probe,
        );
        assert_eq!((probe.clips, probe.thumbs), (0, 0));
        crate::replay_scene_into(&scene, &mut probe);
        assert!(probe.clips > 0);
        assert_eq!(probe.thumbs, 1);
    }

    #[test]
    fn hidden_leaf_and_never_do_not_schedule_or_disable_band_culling() {
        assert!(
            scene(Scrollbars::Never, false)
                .scrollbar_order
                .after
                .is_empty()
        );
        assert!(
            scene(Scrollbars::Auto, true)
                .scrollbar_order
                .after
                .is_empty()
        );
    }

    #[test]
    fn clearing_the_scene_resets_the_schedule_but_keeps_capacity() {
        let mut scene = scene(Scrollbars::Auto, false);
        let capacity = scene.scrollbar_order.after.capacity();
        assert!(capacity > 0);
        scene.clear();
        assert!(scene.scrollbar_order.after.is_empty());
        assert!(scene.scrollbar_order.deferred.is_empty());
        assert_eq!(scene.scrollbar_order.after.capacity(), capacity);
    }
}
