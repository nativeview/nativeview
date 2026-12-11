//! Viewport-banded culling metadata (`ScopeBand`) maintenance for [`crate::CompositorScene`].
//!
//! Computes exact per-node visual outset pads (`outline_outset_px` + outer `box-shadow` blur/spread/
//! offset extents) so [`nativeview_layout::visible_item_band`] produces bit-exact `DisplayList`
//! parity with an unculled walk while visiting `O(log N + visible)` items per scroll frame.

use nativeview_engine::LayoutRect;
use nativeview_layout::{BAND_CULL_MIN_ITEMS, ItemOutsetPads, SPATIAL_GRID_THRESHOLD};
use nativeview_store::{NodeId, NodeStore};

use crate::chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta};
use crate::property_tree::{ChunkIdx, PropertyTrees};
use crate::CompositorScene;

#[inline]
fn live_chunk_idx_raw(
    node_to_chunk: &[ChunkIdx],
    chunks: &[NodeChunkMeta],
    id: NodeId,
) -> Option<ChunkIdx> {
    let &cidx = node_to_chunk.get(id.index())?;
    if cidx.is_none() {
        return None;
    }
    let meta = chunks.get(cidx.index())?;
    (meta.is_live() && meta.node_id == id).then_some(cidx)
}

#[inline]
fn chunk_rect_raw(
    node_to_chunk: &[ChunkIdx],
    chunks: &[NodeChunkMeta],
    props: &PropertyTrees,
    id: NodeId,
) -> Option<LayoutRect> {
    let cidx = live_chunk_idx_raw(node_to_chunk, chunks, id)?;
    let tf = props.transforms[cidx.index()];
    Some(LayoutRect {
        x: tf.base_x,
        y: tf.base_y,
        width: tf.width,
        height: tf.height,
    })
}

/// Computes exact `(left, top, right, bottom)` visual outset pads for `id`, matching
/// `paint_chunk_ops` (`1.0 + outline_outset_px` plus every outer `DrawShadow` expansion).
#[inline]
fn chunk_outset_raw(
    node_to_chunk: &[ChunkIdx],
    chunks: &[NodeChunkMeta],
    props: &PropertyTrees,
    arenas: &ChunkArenas,
    id: NodeId,
) -> ItemOutsetPads {
    let Some(cidx) = live_chunk_idx_raw(node_to_chunk, chunks, id) else {
        return ItemOutsetPads::ZERO;
    };
    let ci = cidx.index();
    let base = 1.0 + f32::from(props.effects[ci].outline_outset_px);
    let mut pads = ItemOutsetPads::uniform(base);
    for &sh_op in arenas.shadow_slice(&chunks[ci]) {
        if let LocalPaintOp::DrawShadow {
            offset_x,
            offset_y,
            blur_radius,
            spread_radius,
            ..
        }
        | LocalPaintOp::DrawShapeShadow {
            offset_x,
            offset_y,
            blur_radius,
            spread_radius,
            ..
        } = sh_op
        {
            let extra = blur_radius * 1.5 + 1.0;
            let l = (-offset_x + spread_radius + extra).max(0.0);
            let t = (-offset_y + spread_radius + extra).max(0.0);
            let r = (offset_x + spread_radius + extra).max(0.0);
            let b = (offset_y + spread_radius + extra).max(0.0);
            if l.is_finite() {
                pads.left = pads.left.max(l);
            }
            if t.is_finite() {
                pads.top = pads.top.max(t);
            }
            if r.is_finite() {
                pads.right = pads.right.max(r);
            }
            if b.is_finite() {
                pads.bottom = pads.bottom.max(b);
            }
        }
    }
    pads
}

impl CompositorScene {
    /// Rebuilds [`nativeview_layout::StackingPlan::scope_bands`] for every clipping scroll scope
    /// in-place with **0 steady-state heap allocations**.
    pub(crate) fn rebuild_scope_bands(&mut self) {
        let node_to_chunk = &self.node_to_chunk;
        let chunks = &self.chunks;
        let props = &self.props;
        let arenas = &self.arenas;
        self.stacking.build_scope_bands(
            BAND_CULL_MIN_ITEMS,
            |id| chunk_rect_raw(node_to_chunk, chunks, props, id),
            |id| chunk_outset_raw(node_to_chunk, chunks, props, arenas, id),
        );
    }

    /// Refreshes [`nativeview_layout::ScopeBand`] and [`nativeview_layout::ScopeSpatialGrid`] for
    /// any enclosing scope of a node in `dirty_nodes` after an incremental `LAYOUT` delta sync.
    pub(crate) fn refresh_scope_bands_for_dirty(&mut self, store: &NodeStore, dirty_len: usize) {
        if (!self.stacking.has_any_clip() && !self.stacking.has_any_spatial_grid())
            || self.stacking.scopes.is_empty()
        {
            return;
        }
        self.live_epoch = self.live_epoch.wrapping_add(1).max(1);
        let mark_epoch = self.live_epoch;
        let count = dirty_len.min(self.dirty_nodes_scratch.len());
        for i in 0..count {
            let start = self.dirty_nodes_scratch[i];
            let mut cur = store.parent(start);
            while let Some(nid) = cur {
                let nidx = nid.index();
                if nidx >= self.live_epoch_marks.len() {
                    self.live_epoch_marks.resize(nidx + 1, 0);
                }
                if self.live_epoch_marks[nidx] == mark_epoch {
                    break;
                }
                self.live_epoch_marks[nidx] = mark_epoch;
                if let Some(scope_idx) = self.stacking.scope_for_node(nid) {
                    let sc = self.stacking.scopes[scope_idx.index()];
                    let needs_refresh = self.stacking.scope_band(scope_idx).is_active()
                        || self.stacking.scope_spatial_grid(scope_idx).is_some()
                        || (sc.clips()
                            && sc.all_descendants_clipped_by_self()
                            && sc.items_len.as_usize() >= BAND_CULL_MIN_ITEMS)
                        || sc.items_len.as_usize() >= SPATIAL_GRID_THRESHOLD;
                    if needs_refresh {
                        let node_to_chunk = &self.node_to_chunk;
                        let chunks = &self.chunks;
                        let props = &self.props;
                        let arenas = &self.arenas;
                        self.stacking.refresh_single_scope_band(
                            scope_idx,
                            BAND_CULL_MIN_ITEMS,
                            |id| chunk_rect_raw(node_to_chunk, chunks, props, id),
                            |id| chunk_outset_raw(node_to_chunk, chunks, props, arenas, id),
                        );
                    }
                    if sc.clips() && sc.all_descendants_clipped_by_self() {
                        break;
                    }
                }
                cur = store.parent(nid).filter(|&p| p != nid);
            }
        }
    }

    /// Monotonically widens enclosing scroll scope band pads in O(depth) when a paint-only edit
    /// increases `id`'s `outline` or outer `box-shadow` extent.
    pub(crate) fn expand_enclosing_bands_for_paint(&mut self, id: NodeId) {
        if !self.stacking.has_any_clip() {
            return;
        }
        let Some(id_rect) = chunk_rect_raw(&self.node_to_chunk, &self.chunks, &self.props, id)
        else {
            return;
        };
        let id_pads =
            chunk_outset_raw(&self.node_to_chunk, &self.chunks, &self.props, &self.arenas, id);
        let eff_x0 = id_rect.x - id_pads.left;
        let eff_y0 = id_rect.y - id_pads.top;
        let eff_x1 = id_rect.x + id_rect.width + id_pads.right;
        let eff_y1 = id_rect.y + id_rect.height + id_pads.bottom;

        // Walk `StackingPlan` scope ownership so `child_box` is always the exact `StackingItem`
        // rect binary-searched by `visible_item_band` in each enclosing scope (never overwritten
        // by non-scope `display: block` DOM parents or bypassed `PseudoStackingContext` parents).
        let mut child_box = id_rect;
        let mut cur_scope = self.stacking.owner_scope_for_node(id);
        for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
            let Some(scope_idx) = cur_scope else {
                break;
            };
            let band = self.stacking.scope_band(scope_idx);
            if band.is_active() {
                let rel = ItemOutsetPads {
                    left: (child_box.x - eff_x0).max(0.0),
                    top: (child_box.y - eff_y0).max(0.0),
                    right: (eff_x1 - (child_box.x + child_box.width)).max(0.0),
                    bottom: (eff_y1 - (child_box.y + child_box.height)).max(0.0),
                };
                self.stacking.expand_scope_band_pad(scope_idx, rel);
            }
            let sc = self.stacking.scopes[scope_idx.index()];
            if sc.clips() && sc.all_descendants_clipped_by_self() {
                break;
            }
            let Some(r) =
                chunk_rect_raw(&self.node_to_chunk, &self.chunks, &self.props, sc.node_id)
            else {
                break;
            };
            child_box = r;
            cur_scope = sc.parent_scope.is_some().then_some(sc.parent_scope);
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_layout::{LaidOutScene, ScopeBand, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{
        BoxShadow, BoxShadows, Direction, Display, FlexDirection, Isolation, Layout, Position,
        Scroll, ScrollAxes, Visual,
    };

    use crate::{
        materialize_scene_display_list, CompositorScene, DisplayList, SceneSyncEnv,
        SyncCommitParams,
    };

    fn assert_banded_equals_unculled(comp: &CompositorScene, label: &str) {
        let mut banded = DisplayList::default();
        materialize_scene_display_list(comp, 1.0, &mut banded);

        let mut unculled_scene = comp.clone();
        unculled_scene.stacking.scope_bands.fill(ScopeBand::NONE);
        let mut unculled = DisplayList::default();
        materialize_scene_display_list(&unculled_scene, 1.0, &mut unculled);

        assert_eq!(
            banded.ops, unculled.ops,
            "{label}: banded DisplayList must match unculled DisplayList op-for-op"
        );
    }

    #[test]
    fn banded_replay_matches_unculled_op_for_op_vertical_rtl_and_shadows() {
        let vp = Viewport {
            width: 300.0,
            height: 240.0,
            scale_factor: 1.0,
        };
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (v_sc, rtl_sc) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(300.0))
                .height(Length::points(240.0))
                .flex_direction(FlexDirection::Column);

            let v_sc = tx.create();
            tx.edit::<Layout>(v_sc)
                .width(Length::points(300.0))
                .height(Length::points(120.0))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            tx.edit::<Scroll>(v_sc).axes(ScrollAxes::Vertical);
            tx.edit::<Visual>(v_sc).background(Rgba::rgb(10, 20, 30));
            let mut v_rows = Vec::with_capacity(120);
            for i in 0..120 {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .width(Length::points(280.0))
                    .height(Length::points(30.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(r).background(Rgba::rgb((i * 2) as u8, 80, 160));
                if i == 39 || i == 44 {
                    tx.set_resource(
                        r,
                        Visual::BOX_SHADOWS,
                        Some(&BoxShadows::new(vec![BoxShadow {
                            offset_x: 0.0,
                            offset_y: if i == 39 { 10.0 } else { -10.0 },
                            blur_radius: 8.0,
                            spread_radius: 3.0,
                            color: Rgba::new(0, 0, 0, 128),
                            inset: false,
                        }])),
                    );
                    tx.edit::<Visual>(r)
                        .outline_width(4.0)
                        .outline_offset(3.0)
                        .outline_color(Rgba::rgb(255, 200, 0));
                }
                v_rows.push(r);
            }
            tx.set_children(v_sc, &v_rows);

            let rtl_sc = tx.create();
            tx.edit::<Layout>(rtl_sc)
                .width(Length::points(300.0))
                .height(Length::points(120.0))
                .flex_direction(FlexDirection::Row)
                .direction(Direction::Rtl)
                .flex_shrink(0.0);
            tx.edit::<Scroll>(rtl_sc).axes(ScrollAxes::Horizontal);
            let mut cols = Vec::with_capacity(120);
            for i in 0..120 {
                let c = tx.create();
                tx.edit::<Layout>(c)
                    .width(Length::points(40.0))
                    .height(Length::points(100.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(c).background(Rgba::rgb(40, (i * 2) as u8, 220));
                cols.push(c);
            }
            tx.set_children(rtl_sc, &cols);

            tx.set_children(NodeId::ROOT, &[v_sc, rtl_sc]);
            tx.commit_into(&mut changes);
            (v_sc, rtl_sc)
        };

        let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
        layout_scene.set_viewport(vp);
        let out = layout_scene.commit_frame(&store, &changes);

        let mut comp = CompositorScene::new();
        let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: vp,
                viewport_dirty: true,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );

        let v_scope = comp.stacking.scope_for_node(v_sc).unwrap();
        let rtl_scope = comp.stacking.scope_for_node(rtl_sc).unwrap();
        assert!(comp.stacking.scope_band(v_scope).is_active());
        assert!(comp.stacking.scope_band(rtl_scope).is_active());

        for &(vy, rx) in &[(0.0, 0.0), (1200.0, -800.0), (2415.0, -2100.0), (3480.0, -4500.0)] {
            let (vx, vy_c, _) = layout_scene.set_scroll_offset_clamped(&store, v_sc, 0.0, vy);
            let (rx_c, ry, _) = layout_scene.set_scroll_offset_clamped(&store, rtl_sc, rx, 0.0);
            let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
            assert!(comp.update_scroll(&env, v_sc, vx, vy_c));
            assert!(comp.update_scroll(&env, rtl_sc, rx_c, ry));
            assert_banded_equals_unculled(&comp, &format!("vy={vy}, rx={rx}"));
        }
    }

    #[test]
    fn paint_only_shadow_on_block_child_and_hoisted_abs_matches_unculled() {
        let vp = Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        };
        // Case 1: non-atomic `display: block` child at bottom of tall block row (`2080..2100` inside `2000..2100`).
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (sc, inner_block) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .display(Display::Block)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(300.0))
                .height(Length::points(200.0));
            let sc = tx.create();
            tx.edit::<Layout>(sc)
                .display(Display::Block)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(300.0))
                .height(Length::points(200.0))
                .flex_shrink(0.0);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

            let mut rows = Vec::with_capacity(48);
            let mut inner_block = NodeId::NULL;
            for i in 0..48 {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .display(Display::Block)
                    .flex_direction(FlexDirection::Column)
                    .width(Length::points(300.0))
                    .height(Length::points(100.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(r).background(Rgba::rgb(20, 30, 40));
                if i == 20 {
                    tx.edit::<Layout>(r).padding_top(Length::points(80.0));
                    let c = tx.create();
                    tx.edit::<Layout>(c)
                        .display(Display::Block)
                        .width(Length::points(200.0))
                        .height(Length::points(20.0))
                        .flex_shrink(0.0);
                    tx.edit::<Visual>(c).background(Rgba::rgb(59, 130, 246));
                    tx.set_children(r, &[c]);
                    inner_block = c;
                }
                rows.push(r);
            }
            tx.set_children(sc, &rows);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            (sc, inner_block)
        };

        let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
        layout_scene.set_viewport(vp);
        let out = layout_scene.commit_frame(&store, &changes);
        let mut comp = CompositorScene::new();
        let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: vp,
                viewport_dirty: true,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        let sc_scope = comp.stacking.scope_for_node(sc).unwrap();
        assert!(comp.stacking.scope_band(sc_scope).is_active());
        assert_eq!(comp.stacking.owner_scope_for_node(inner_block), Some(sc_scope));

        let shadow = BoxShadows::new(vec![BoxShadow {
            offset_x: 0.0,
            offset_y: -25.0,
            blur_radius: 10.0,
            spread_radius: 2.0,
            color: Rgba::new(255, 0, 0, 200),
            inset: false,
        }]);
        {
            let mut tx = store.tx();
            tx.set_resource(inner_block, Visual::BOX_SHADOWS, Some(&shadow));
            tx.commit_into(&mut changes);
        }
        let out = layout_scene.commit_frame(&store, &changes);
        assert!(!out.layout_ran);
        let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: vp,
                viewport_dirty: false,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        let (vx, vy_c, _) = layout_scene.set_scroll_offset_clamped(&store, sc, 0.0, 1870.0);
        let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
        assert!(comp.update_scroll(&env, sc, vx, vy_c));
        assert_banded_equals_unculled(&comp, "non-atomic block child upward shadow at vy=1870");

        // Case 2: `position: absolute` descendant hoisted past a `PseudoStackingContext` flex row
        // directly into a `RealStackingContext` banded scroller (`4780..4800` right after row 47 `4700..4800`).
        let mut h_store = NodeStore::new();
        let mut h_changes = ChangeSet::default();
        let (h_sc, hoisted_abs) = {
            let mut tx = h_store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(300.0))
                .height(Length::points(200.0))
                .flex_direction(FlexDirection::Column);
            let sc = tx.create();
            tx.edit::<Layout>(sc)
                .position(Position::Relative)
                .width(Length::points(300.0))
                .height(Length::points(200.0))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            tx.edit::<Visual>(sc).isolation(Isolation::Isolate);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

            let mut rows = Vec::with_capacity(48);
            let mut hoisted_abs = NodeId::NULL;
            for i in 0..48 {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .width(Length::points(300.0))
                    .height(Length::points(100.0))
                    .flex_shrink(0.0);
                tx.edit::<Visual>(r).background(Rgba::rgb(20, 30, 40));
                if i == 47 {
                    let abs = tx.create();
                    tx.edit::<Layout>(abs)
                        .position(Position::Absolute)
                        .inset_left(Length::points(10.0))
                        .inset_top(Length::points(4780.0))
                        .width(Length::points(120.0))
                        .height(Length::points(20.0));
                    tx.edit::<Visual>(abs).background(Rgba::rgb(16, 185, 129));
                    tx.set_children(r, &[abs]);
                    hoisted_abs = abs;
                }
                rows.push(r);
            }
            tx.set_children(sc, &rows);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut h_changes);
            (sc, hoisted_abs)
        };
        let mut h_layout = LaidOutScene::new(TaffyStoreLayout::new());
        h_layout.set_viewport(vp);
        let out = h_layout.commit_frame(&h_store, &h_changes);
        let mut h_comp = CompositorScene::new();
        let env = SceneSyncEnv::minimal(&h_store, &h_layout, None);
        h_comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &h_changes,
                viewport: vp,
                viewport_dirty: true,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        let h_scope = h_comp.stacking.scope_for_node(h_sc).unwrap();
        assert!(h_comp.stacking.scope_band(h_scope).is_active());
        assert_eq!(h_comp.stacking.owner_scope_for_node(hoisted_abs), Some(h_scope));

        {
            let mut tx = h_store.tx();
            tx.set_resource(hoisted_abs, Visual::BOX_SHADOWS, Some(&shadow));
            tx.commit_into(&mut h_changes);
        }
        let out = h_layout.commit_frame(&h_store, &h_changes);
        assert!(!out.layout_ran);
        let env = SceneSyncEnv::minimal(&h_store, &h_layout, None);
        h_comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &h_changes,
                viewport: vp,
                viewport_dirty: false,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        // Viewport = 4570..4770: `hoisted_abs` (4780..4800) is below viewport, while its upward
        // shadow reaches 4737 (inside viewport, STILL inside row 47's 4700..4800 rect).
        let (vx, vy_c, _) = h_layout.set_scroll_offset_clamped(&h_store, h_sc, 0.0, 4570.0);
        let env = SceneSyncEnv::minimal(&h_store, &h_layout, None);
        assert!(h_comp.update_scroll(&env, h_sc, vx, vy_c));
        assert_banded_equals_unculled(&h_comp, "hoisted abs upward shadow at vy=4570");
    }
}
