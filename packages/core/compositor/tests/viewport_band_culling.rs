//! Integration tests for `CompositorScene` viewport-banded culling (RN #59246),
//! `has_clipping_descendant` fast skip (RN #60522), shadow/outline outset preservation,
//! RTL horizontal scrollers, non-monotonic fallback, bit-exact `DisplayList` parity,
//! and `CountingAlloc == 0` steady-state 2,500-row scroll replay.

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    materialize_scene_display_list, replay_scene_into, CompositorScene, DisplayList, LocalPaintOp,
    PaintOp, ReplaySink, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    BoxShadow, BoxShadows, Direction, Display, FlexDirection, Isolation, Layout, Overflow, Position,
    Scroll, ScrollAxes, Visual,
};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[derive(Default)]
struct OpCounterSink {
    fill_ops: usize,
    shadow_ops: usize,
    stroke_ops: usize,
    clip_depth: i32,
}

impl ReplaySink for OpCounterSink {
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn push_transform(&mut self, _: [f32; 6]) {}
    fn pop_transform(&mut self) {}
    fn push_clip(&mut self, _: LayoutRect, _: f32) {
        self.clip_depth += 1;
    }
    fn pop_clip(&mut self) {
        self.clip_depth -= 1;
    }
    fn paint_local_op(
        &mut self,
        _: &CompositorScene,
        op: LocalPaintOp,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
    ) {
        match op {
            LocalPaintOp::FillRoundedRect { .. } => self.fill_ops += 1,
            LocalPaintOp::DrawShadow { .. } => self.shadow_ops += 1,
            LocalPaintOp::StrokeRoundedRect { .. } => self.stroke_ops += 1,
            _ => {}
        }
    }
    fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
    fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
}

#[test]
fn viewport_banded_replay_2500_rows_shadow_outline_rtl_and_zero_alloc() {
    let viewport = Viewport {
        width: 320.0,
        height: 400.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, rows) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(viewport.width))
            .height(Length::points(viewport.height))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(viewport.width))
            .height(Length::points(viewport.height))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(sc).background(Rgba::rgb(15, 23, 42));

        let mut rows = Vec::with_capacity(2_500);
        for i in 0..2_500 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(r).background(Rgba::rgb(
                (i % 200) as u8,
                100,
                200,
            ));
            rows.push(r);
        }
        // Give row 1249 (just above scroll y = 50,000!) a 20px blurred outer drop shadow + 8px
        // outline so its shadow/outline bleeds into the viewport at scroll y = 50,000.
        let shadow = BoxShadow {
            offset_x: 0.0,
            offset_y: 12.0,
            blur_radius: 10.0,
            spread_radius: 4.0,
            color: Rgba::new(0, 0, 0, 128),
            inset: false,
        };
        tx.set_resource(
            rows[1249],
            Visual::BOX_SHADOWS,
            Some(&BoxShadows::new(vec![shadow])),
        );
        tx.edit::<Visual>(rows[1249])
            .outline_width(6.0)
            .outline_offset(4.0)
            .outline_color(Rgba::rgb(250, 204, 21));

        tx.set_children(sc, &rows);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, rows)
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let out = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    assert!(comp.has_clipping_descendant(NodeId::ROOT));
    assert!(!comp.has_clipping_descendant(scroller));
    let sc_scope = comp.stacking_plan().scope_for_node(scroller).unwrap();
    let band = comp.stacking_plan().scope_band(sc_scope);
    assert!(band.is_active(), "2,500-row vertical scroller must activate ScopeBand");
    assert!(
        band.pad_after >= 30.0,
        "band pad_after must cover row 1249's offset_y + spread + 1.5*blur shadow, got {}",
        band.pad_after
    );

    // Scroll to y = 50,000 (rows 1250..1260 are inside viewport; row 1249 ends at y=50,000, so its
    // 10px outline & 32px shadow bleed into the viewport and MUST still be painted!).
    let (sx, sy, _) = layout_scene.set_scroll_offset_clamped(&store, scroller, 0.0, 50_000.0);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    assert!(comp.update_scroll(&env, scroller, sx, sy));

    let mut sink = OpCounterSink::default();
    replay_scene_into(&comp, &mut sink);
    assert_eq!(sink.clip_depth, 0);
    assert_eq!(
        sink.shadow_ops, 1,
        "row 1249's drop shadow bleeding into y=50,000 viewport must be painted"
    );
    assert_eq!(
        sink.stroke_ops, 1,
        "row 1249's 10px outline bleeding into y=50,000 viewport must be painted"
    );
    // 1 scroller background + 10 visible rows (+ row 1249's outline-expanded rect) <= 13 fills!
    assert!(
        sink.fill_ops <= 14,
        "viewport-banded replay must paint only visible rows, painted {} fills",
        sink.fill_ops
    );

    // Paint-only edit adds a shadow on row 1260 (just below y=50,400): `expand_enclosing_bands_for_paint`
    // must widen the band pad in O(depth) so row 1260's upward shadow is painted without rebuilding!
    {
        let mut tx = store.tx();
        let up_shadow = BoxShadow {
            offset_x: 0.0,
            offset_y: -14.0,
            blur_radius: 10.0,
            spread_radius: 2.0,
            color: Rgba::new(255, 0, 0, 200),
            inset: false,
        };
        tx.set_resource(
            rows[1260],
            Visual::BOX_SHADOWS,
            Some(&BoxShadows::new(vec![up_shadow])),
        );
        tx.commit_into(&mut changes);
    }
    let out = layout_scene.commit_frame(&store, &changes);
    assert!(!out.layout_ran);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: false,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    let mut sink2 = OpCounterSink::default();
    replay_scene_into(&comp, &mut sink2);
    assert_eq!(
        sink2.shadow_ops, 2,
        "paint-only upward shadow on row 1260 must widen band pad and paint"
    );

    // Positive control: verify CountingAlloc is active in this test binary.
    assert!(
        measure_allocs(|| std::hint::black_box(vec![1u8; 64])).1.allocs > 0,
        "CountingAlloc positive control must observe heap allocation"
    );

    // Steady-state scroll + replay on 2,500 rows must allocate 0 bytes!
    let (_, stats) = measure_allocs(|| {
        for step in 0..32u32 {
            let y = 20_000.0 + (step as f32) * 40.0;
            let (cx, cy, _) = layout_scene.set_scroll_offset_clamped(&store, scroller, 0.0, y);
            let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
            assert!(comp.update_scroll(&env, scroller, cx, cy));
            let mut s = OpCounterSink::default();
            replay_scene_into(&comp, &mut s);
            assert_eq!(s.clip_depth, 0);
            assert!(s.fill_ops <= 14);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state 2,500-row scroll + banded replay must allocate 0 bytes, got {stats:?}"
    );
}

#[test]
fn rtl_horizontal_2000_columns_and_offscreen_clip_subtree_skip() {
    let viewport = Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (rtl_sc, offscreen_panel) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);

        let rtl_sc = tx.create();
        tx.edit::<Layout>(rtl_sc)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(rtl_sc).axes(ScrollAxes::Horizontal);
        let mut cols = Vec::with_capacity(2_000);
        for _ in 0..2_000 {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(50.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c).background(Rgba::rgb(59, 130, 246));
            cols.push(c);
        }
        tx.set_children(rtl_sc, &cols);

        // Second clipping container placed completely below the 200px viewport with 500 children
        // to exercise the O(1) self-clipped offscreen subtree skip.
        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(300.0))
            .height(Length::points(500.0))
            .flex_shrink(0.0);
        let offscreen_panel = tx.create();
        tx.edit::<Layout>(offscreen_panel)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(offscreen_panel)
            .overflow_y(Overflow::Hidden)
            .background(Rgba::rgb(100, 116, 139));
        let mut off_kids = Vec::with_capacity(500);
        for _ in 0..500 {
            let k = tx.create();
            tx.edit::<Layout>(k)
                .width(Length::points(300.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(k).background(Rgba::rgb(239, 68, 68));
            off_kids.push(k);
        }
        tx.set_children(offscreen_panel, &off_kids);

        tx.set_children(NodeId::ROOT, &[rtl_sc, spacer, offscreen_panel]);
        tx.commit_into(&mut changes);
        (rtl_sc, offscreen_panel)
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let out = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let (sx, sy, _) = layout_scene.set_scroll_offset_clamped(&store, rtl_sc, -10_000.0, 0.0);
    assert_eq!(sx, -10_000.0);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    assert!(comp.update_scroll(&env, rtl_sc, sx, sy));

    let mut dl = DisplayList::default();
    materialize_scene_display_list(&comp, 1.0, &mut dl);
    let fill_count = dl
        .ops
        .iter()
        .filter(|op| matches!(op, PaintOp::FillRoundedRect { .. }))
        .count();
    // 6 visible RTL columns (+ up to 1 boundary col due to 1px pad + 1 scrollbar thumb) = <= 9 fills,
    // and ZERO fills from the 500-child offscreen panel!
    assert!(
        fill_count <= 10,
        "expected <= 10 fills (6 RTL cols + scrollbar), got {fill_count}"
    );
    let _ = offscreen_panel;
}

#[test]
fn fixed_descendant_in_child_stacking_context_disables_scope_band_and_paints() {
    let viewport = Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, fixed_badge) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);

        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(sc).isolation(Isolation::Isolate);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let mut rows = Vec::with_capacity(48);
        let mut fixed_badge = NodeId::NULL;
        for i in 0..48 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(r).background(Rgba::rgb(30, 41, 59));
            if i == 2 {
                // Real child stacking context (no transform) holding a `position: fixed` badge
                // that escapes `sc`'s clip and scroll shift.
                tx.edit::<Visual>(r).isolation(Isolation::Isolate);
                let badge = tx.create();
                tx.edit::<Layout>(badge)
                    .position(Position::Fixed)
                    .inset_left(Length::points(20.0))
                    .inset_top(Length::points(20.0))
                    .width(Length::points(60.0))
                    .height(Length::points(30.0));
                tx.edit::<Visual>(badge).background(Rgba::rgb(239, 68, 68));
                tx.set_children(r, &[badge]);
                fixed_badge = badge;
            }
            rows.push(r);
        }
        tx.set_children(sc, &rows);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, fixed_badge)
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let out = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let sc_scope = comp.stacking_plan().scope_for_node(scroller).unwrap();
    assert!(
        !comp.stacking_plan().scope_band(sc_scope).is_active(),
        "clipping scroller with escaping position:fixed descendant must not activate ScopeBand"
    );

    // Scroll far past row 2 (y = 1200) so row 2 itself is far offscreen, while `fixed_badge` stays
    // pinned at viewport (20, 20, 60, 30) and must still paint.
    let (sx, sy, _) = layout_scene.set_scroll_offset_clamped(&store, scroller, 0.0, 1200.0);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    assert!(comp.update_scroll(&env, scroller, sx, sy));

    let mut dl = DisplayList::default();
    materialize_scene_display_list(&comp, 1.0, &mut dl);
    let has_badge = dl.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::FillRoundedRect { rect, color, .. }
                if (rect.x - 20.0).abs() < 0.5
                    && (rect.y - 20.0).abs() < 0.5
                    && *color == ColorRgba::from(Rgba::rgb(239, 68, 68))
        )
    });
    assert!(
        has_badge,
        "position:fixed badge inside scrolled-off child stacking context must still paint ({fixed_badge:?})"
    );
}

#[test]
fn paint_only_shadow_on_non_atomic_block_child_and_hoisted_abs_widens_band() {
    let viewport = Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, inner_child) = {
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

        // 48 non-atomic `display: block` rows (height 100px each). Row 20 (y = 2000..2100) holds a
        // compact 20px `display: block` child at its bottom (y = 2080..2100), so `inner_child` is
        // monotonic right after row 20 (`2000<=2080`, `2100<=2100`) and is its own direct
        // `StackingItem` in `sc`'s span (row 20 owns NO StackingScope).
        let mut rows = Vec::with_capacity(48);
        let mut inner_child = NodeId::NULL;
        for i in 0..48 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .display(Display::Block)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(300.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(r).background(Rgba::rgb(30, 41, 59));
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
                inner_child = c;
            }
            rows.push(r);
        }
        tx.set_children(sc, &rows);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, inner_child)
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let out = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let sc_scope = comp.stacking_plan().scope_for_node(scroller).unwrap();
    assert!(
        comp.stacking_plan().scope_band(sc_scope).is_active(),
        "48-row block scroller must activate ScopeBand"
    );

    // Scroll to y = 1870 (viewport = 1870..2070): `inner_child` starts at y = 2080 (below
    // viewport), while row 20 starts at y = 2000 (inside viewport). Adding a 43px upward shadow on
    // `inner_child` bleeds up to y = 2037 (inside viewport, STILL inside row 20's box). Walking
    // DOM parents and overwriting `child_box` with row 20 would compute `rel.top == 0` and cull!
    let (sx, sy, _) = layout_scene.set_scroll_offset_clamped(&store, scroller, 0.0, 1870.0);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    assert!(comp.update_scroll(&env, scroller, sx, sy));

    {
        let mut tx = store.tx();
        tx.set_resource(
            inner_child,
            Visual::BOX_SHADOWS,
            Some(&BoxShadows::new(vec![BoxShadow {
                offset_x: 0.0,
                offset_y: -25.0,
                blur_radius: 10.0,
                spread_radius: 2.0,
                color: Rgba::new(255, 0, 0, 200),
                inset: false,
            }])),
        );
        tx.commit_into(&mut changes);
    }
    let out = layout_scene.commit_frame(&store, &changes);
    assert!(!out.layout_ran, "box-shadow edit must stay paint-only");
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: false,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let mut sink = OpCounterSink::default();
    replay_scene_into(&comp, &mut sink);
    assert_eq!(
        sink.shadow_ops, 1,
        "paint-only shadow on non-atomic block child must widen scroller band relative to child item rect"
    );

    // Bit-exact DisplayList parity vs a fresh full-rebuild scene.
    let mut banded = DisplayList::default();
    materialize_scene_display_list(&comp, 1.0, &mut banded);
    let mut fresh = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    fresh.sync_commit(
        &env,
        SyncCommitParams {
            changes: &ChangeSet::default(),
            viewport,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    let mut expected = DisplayList::default();
    materialize_scene_display_list(&fresh, 1.0, &mut expected);
    assert_eq!(banded.ops, expected.ops);
}
