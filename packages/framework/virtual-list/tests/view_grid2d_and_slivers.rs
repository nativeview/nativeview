//! Headless integration tests for [`VirtualGrid2D`] and [`SliverScrollView`] over real
//! `ReactiveSurface` + `HeadlessBackend` (`TaffyStoreLayout`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, ScrollEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Scroll, ScrollAxes, Transform};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{
    AriaConfig, CellCoord, CellPin, Grid2DControllerConfig, GridColumns, ItemKey, NavDirection,
    ScrollAlign, Sliver, SliverController, SliverControllerConfig, SliverScrollView, StickyMode,
    VirtualGrid2D, VirtualGrid2DController,
};

struct Harness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame_id: FrameId,
    ts_us: u64,
    layout_buf: EventBatchBuf,
}

impl Harness {
    fn new<V: View + 'static>(width: f32, height: f32, root: impl FnOnce() -> V + 'static) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width,
                height,
                scale_factor: 1.0,
            },
        );
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, root),
            backend,
            frame_id: FrameId::ZERO,
            ts_us: 16_000,
            layout_buf: EventBatchBuf::new(),
        };
        h.render();
        h
    }

    fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface
            .commit_to(self.frame_id, &mut self.backend)
            .expect("commit_to succeeded");
    }

    fn pump_layout(&mut self, max_passes: usize) {
        for _ in 0..max_passes {
            self.ts_us += 16_000;
            self.layout_buf.clear();
            let pushed = self.backend.scene_mut().push_changed_layout_events(
                self.surface.store(),
                self.surface.last_changes(),
                SurfaceId::ROOT,
                TimestampUs(self.ts_us),
                &mut self.layout_buf,
            );
            if pushed == 0 {
                break;
            }
            let events = self.layout_buf.as_validated();
            let dirty = self.surface.dispatch_events(events);
            if dirty || self.surface.has_dirty_work() {
                self.render();
            } else {
                break;
            }
        }
    }

    fn dispatch_scroll(&mut self, node: NodeId, x: f32, y: f32) {
        self.ts_us += 16_000;
        let mut buf = EventBatchBuf::new();
        buf.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            x,
            y,
            content_width: 120_000.0,
            content_height: 400_000.0,
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn dispatch_key(&mut self, node: NodeId, key: &str) {
        self.ts_us += 16_000;
        let mut buf = EventBatchBuf::new();
        buf.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            key_code: 0,
            key,
            code: key,
            flags: EventFlags::default(),
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn find(&self, tid: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(tid);
        assert!(found.is_some(), "missing test_id '{tid}'");
        found.expect("test_id verified present")
    }
}

#[test]
fn virtual_grid2d_10k_by_1k_o_viewport_frozen_headers_and_scroll_to_cell() {
    let ctrl_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let nav_log: Rc<RefCell<Vec<(CellCoord, NavDirection)>>> = Rc::new(RefCell::new(Vec::new()));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let nav_cap = Rc::clone(&nav_log);

    let mut h = Harness::new(500.0, 300.0, move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 10_000,
            col_count: 1_000,
            default_row_height: 30.0,
            default_col_width: 100.0,
            frozen_rows: 2,
            frozen_cols: 1,
            overscan_rows: 1,
            overscan_cols: 1,
            ..Grid2DControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        Node::new()
            .style(TypedStyle::new().width_px(500.0).height_px(300.0))
            .child(
                VirtualGrid2D::builder()
                    .controller(ctrl)
                    .test_id("sheet")
                    .aria(AriaConfig::grid("Ledger"))
                    .selected_cell(CellCoord::new(2, 1))
                    .on_navigate_cell(move |ev| nav_cap.borrow_mut().push(ev))
                    .render_cell(|(coord, pin): (CellCoord, CellPin)| {
                        let tag = match pin {
                            CellPin::FrozenCorner => "C",
                            CellPin::FrozenRow => "R",
                            CellPin::FrozenCol => "K",
                            CellPin::Scrollable => "B",
                        };
                        Text(format!("{tag}:{}:{}", coord.row, coord.col)).into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(4);

    let ctrl = ctrl_slot.get().expect("ctrl");

    // 1. 10,000 × 1,000 = 10M logical cells, yet NodeStore mounts only O(viewport_r × viewport_c)!
    let live_nodes = h.surface.store().stats().live_nodes;
    assert!(
        live_nodes < 300,
        "10k × 1k VirtualGrid2D must mount O(viewport) nodes, got {live_nodes}"
    );

    // 2. Verify ScrollAxes::Both and exact virtual total extents.
    let scroller = h.find("sheet");
    let sr = h
        .surface
        .store()
        .try_row::<Scroll>(scroller)
        .expect("Scroll row");
    assert_eq!(sr.axes(), ScrollAxes::Both);
    assert_eq!(sr.virtual_total_width(), Some(100_000.0));
    assert_eq!(sr.virtual_total_height(), Some(300_000.0));

    // 3. Scroll deep in BOTH X and Y (x = 5000, y = 12000).
    h.dispatch_scroll(scroller, 5000.0, 12_000.0);

    let (vis_rows, vis_cols, frozen_cells) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.visible_rows().get()),
            untrack(|| ctrl.visible_cols().get()),
            ctrl.visible_frozen_cells(),
        )
    });
    assert!(vis_rows.start >= 390, "scrolled deep in Y: {vis_rows:?}");
    assert!(vis_cols.start >= 48, "scrolled deep in X: {vis_cols:?}");

    // Frozen corner (0,0) and (1,0), frozen header rows (0..2, visible cols), and frozen col (visible rows, 0) stay mounted!
    assert!(
        frozen_cells
            .iter()
            .any(|c| c.coord == CellCoord::new(0, 0) && c.pin == CellPin::FrozenCorner)
    );
    assert!(
        frozen_cells
            .iter()
            .any(|c| c.coord == CellCoord::new(1, 0) && c.pin == CellPin::FrozenCorner)
    );
    assert!(
        frozen_cells
            .iter()
            .any(|c| c.pin == CellPin::FrozenRow && c.coord.col >= 50)
    );
    assert!(
        frozen_cells
            .iter()
            .any(|c| c.pin == CellPin::FrozenCol && c.coord.row >= 400)
    );
    let _corner_node = h.find("sheet-cell-0-0");

    // 4. Test scroll_to_cell clears frozen headers (frozen_rows_extent = 60px, frozen_cols_extent = 100px).
    // Row 500 natural Y = 15,000px; to sit clear of 60px frozen header, scroll_y = 15,000 - 60 = 14,940px!
    // Col 200 natural X = 20,000px; to sit clear of 100px frozen col, scroll_x = 20,000 - 100 = 19,900px!
    h.surface.in_root_scope(|| {
        ctrl.scroll_to_cell(500, 200, ScrollAlign::Start, ScrollAlign::Start);
    });
    h.render();
    let (sx, sy) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_x().get()),
            untrack(|| ctrl.scroll_y().get()),
        )
    });
    assert!(
        (sx - 19_900.0).abs() < 1.0,
        "scroll_to_cell X must clear frozen col (expected 19900, got {sx})"
    );
    assert!(
        (sy - 14_940.0).abs() < 1.0,
        "scroll_to_cell Y must clear frozen rows (expected 14940, got {sy})"
    );

    // 5. Variable row height & col width resizing updates total extents immediately.
    h.surface.in_root_scope(|| {
        ctrl.set_row_height(500, 90.0); // +60px
        ctrl.set_col_width(200, 250.0); // +150px
    });
    h.render();
    let (tw, th) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.total_width().get()),
            untrack(|| ctrl.total_height().get()),
        )
    });
    assert!((tw - 100_150.0).abs() < 1.0);
    assert!((th - 300_060.0).abs() < 1.0);

    // 6. 2D keyboard nav from (2,1) -> Right -> (2,2) -> Down -> (3,2).
    h.dispatch_key(scroller, "ArrowRight");
    h.dispatch_key(scroller, "ArrowDown");
    assert_eq!(
        *nav_log.borrow(),
        vec![
            (CellCoord::new(2, 2), NavDirection::Right),
            (CellCoord::new(3, 2), NavDirection::Down),
        ]
    );
}

#[test]
fn sliver_scroll_view_heterogeneous_timeline_sticky_push_auto_measure_and_scroll_to_item() {
    let ctrl_slot: Rc<Cell<Option<SliverController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(360.0, 300.0, move || {
        let ctrl = SliverController::new(SliverControllerConfig {
            overscan_px: 80.0,
            sticky_mode: StickyMode::Push,
            ..SliverControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        Node::new()
            .style(TypedStyle::new().width_px(360.0).height_px(300.0))
            .child(
                SliverScrollView::builder()
                    .controller(ctrl)
                    .test_id("timeline")
                    .slivers(vec![
                        // 0: Dynamic SliverBox hero (estimated 100, actually measures 160px!)
                        Sliver::box_view("hero", 100.0, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(160.0))
                                .child(Text("Hero Banner"))
                                .into_any_view()
                        }),
                        // 1: StickyHeader (Push) for List section (fixed 40px)
                        Sliver::sticky_header("hdr-list", 40.0, StickyMode::Push, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(40.0))
                                .child(Text("Section: List"))
                                .into_any_view()
                        })
                        .fixed_extent(true),
                        // 2: SliverList (10 items, est 40px, item 0 auto-measures 80px!)
                        Sliver::list("list", 10)
                            .item_size_estimate(40.0)
                            .render_item(|idx| {
                                let h_px = if idx == 0 { 80.0 } else { 40.0 };
                                Node::new()
                                    .style(TypedStyle::new().width_pct(100.0).height_px(h_px))
                                    .child(Text(format!("list-row-{idx}")))
                                    .into_any_view()
                            }),
                        // 3: StickyHeader (Push) for Grid section (fixed 40px)
                        Sliver::sticky_header("hdr-grid", 40.0, StickyMode::Push, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(40.0))
                                .child(Text("Section: Grid"))
                                .into_any_view()
                        })
                        .fixed_extent(true),
                        // 4: SliverGrid (18 items, 3 cols => 6 rows × 80px = 480px)
                        Sliver::grid("grid", 18, GridColumns::Fixed(3))
                            .fixed_item_size(80.0)
                            .render_item(|idx| {
                                Node::new()
                                    .style(TypedStyle::new().width_pct(100.0).height_px(80.0))
                                    .child(Text(format!("tile-{idx}")))
                                    .into_any_view()
                            }),
                        // 5: SliverMasonry (12 items, 2 cols, 60px fixed)
                        Sliver::masonry("masonry", 12, GridColumns::Fixed(2))
                            .fixed_item_size(60.0)
                            .render_item(|idx| {
                                Node::new()
                                    .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                                    .child(Text(format!("pin-{idx}")))
                                    .into_any_view()
                            }),
                        // 6: Footer SliverBox (60px)
                        Sliver::box_view("footer", 60.0, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                                .child(Text("Footer"))
                                .into_any_view()
                        })
                        .fixed_extent(true),
                    ])
                    .build(),
            )
    });

    h.pump_layout(6);

    let ctrl = ctrl_slot.get().expect("ctrl");

    // 1. Verify dynamic auto-measurement of SliverBox hero (100 -> 160px) and SliverList item 0 (40 -> 80px)!
    // Note: SizeModel also updates its running average for unmeasured items (80 + 4*40 = 240 -> avg 48 -> 480px total).
    let (hero_ext, hdr1_off, list_ext, hdr2_off) = h.surface.in_root_scope(|| {
        (
            ctrl.sliver_extent(0),
            ctrl.sliver_offset(1),
            ctrl.sliver_extent(2),
            ctrl.sliver_offset(3),
        )
    });
    assert!(
        (hero_ext - 160.0).abs() < 1.0,
        "hero SliverBox must auto-measure to 160px, got {hero_ext}"
    );
    assert!((hdr1_off - 160.0).abs() < 1.0, "hdr1 offset={hdr1_off}");
    assert!(
        list_ext >= 440.0,
        "list sliver extent must grow >= 440px after item 0 measured 80px, got {list_ext}"
    );
    assert!(
        (hdr2_off - (160.0 + 40.0 + list_ext)).abs() < 1.0,
        "hdr2 offset expected {}, got {hdr2_off}",
        160.0 + 40.0 + list_ext
    );

    // 2. Smooth sticky Push collision:
    // Scrolling to y = hdr2_off - 20px puts hdr2 only 20px below viewport top, pushing hdr1 up by 20px!
    let scroller = h.find("timeline");
    h.dispatch_scroll(scroller, 0.0, (hdr2_off - 20.0) as f32);

    let sticky_during_push = h
        .surface
        .in_root_scope(|| untrack(|| ctrl.sticky_headers().get()));
    assert_eq!(sticky_during_push.len(), 1);
    assert_eq!(sticky_during_push[0].sliver_index, 1);
    assert!(
        (sticky_during_push[0].pushed_by_px16.to_f32() - 20.0).abs() < 1.0,
        "hdr1 should be pushed up by 20px, got {:?}",
        sticky_during_push[0]
    );
    let hdr1_key = ItemKey::from_str_hash("hdr-list");
    let sticky_node = h.find(&format!("timeline-sticky-{}", hdr1_key.raw()));
    let tf = h
        .surface
        .store()
        .try_row::<Transform>(sticky_node)
        .expect("Transform on sticky overlay node");
    assert!(
        (tf.translate_y() + 20.0).abs() < 1.0,
        "sticky overlay Transform translate_y expected -20.0, got {}",
        tf.translate_y()
    );

    // Scroll past hdr2: hdr2 becomes the active pinned sticky header at translate_y = 0!
    let past_hdr2 = hdr2_off + 60.0;
    h.dispatch_scroll(scroller, 0.0, past_hdr2 as f32);
    let sticky_after = h
        .surface
        .in_root_scope(|| untrack(|| ctrl.sticky_headers().get()));
    assert_eq!(sticky_after.len(), 1);
    assert_eq!(sticky_after[0].sliver_index, 3);
    assert_eq!(sticky_after[0].translate_offset_px16, 0);

    // 3. MVCP anchor preservation: growing hero box above scrolled viewport (+50px) shifts scroll by +50px!
    h.surface.in_root_scope(|| {
        assert!(ctrl.set_box_extent(0, 210.0));
    });
    h.render();
    let scroll_after_mvcp = h
        .surface
        .in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        (scroll_after_mvcp - (past_hdr2 + 50.0)).abs() < 1.5,
        "MVCP must shift scroll from {past_hdr2} to {} when hero grows +50px, got {scroll_after_mvcp}",
        past_hdr2 + 50.0
    );

    // 4. scroll_to_sliver_item into SliverGrid (sliver 4, item 9 = row 3 -> 3 * 80 = 240px local).
    let expected_grid_item_9 = h.surface.in_root_scope(|| ctrl.sliver_offset(4)) + 240.0;
    h.surface.in_root_scope(|| {
        ctrl.scroll_to_sliver_item(4, 9, ScrollAlign::Start);
    });
    h.render();
    let (scroll_at_grid_item, active_slivers) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            ctrl.visible_slivers(),
        )
    });
    assert!(
        (scroll_at_grid_item - expected_grid_item_9).abs() < 1.5,
        "scroll_to_sliver_item(4, 9) expected {expected_grid_item_9}px, got {scroll_at_grid_item}"
    );
    assert!(
        active_slivers.iter().any(|s| s.sliver_index == 4),
        "SliverGrid (4) must be active after scroll_to_sliver_item"
    );
}

#[test]
fn sliver_coalesced_box_plus_viewport_preserves_mvcp_and_masonry_coalesces_once() {
    use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};

    let ctrl_slot: Rc<Cell<Option<SliverController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut h = Harness::new(320.0, 240.0, move || {
        let ctrl = SliverController::new(SliverControllerConfig {
            overscan_px: 400.0,
            mvcp_enabled: true,
            ..SliverControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        let slivers = vec![
            Sliver::box_view("hero", 100.0, || {
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_px(100.0))
                    .child(Text("Hero"))
                    .into_any_view()
            }),
            Sliver::masonry("mas", 16, GridColumns::Fixed(2))
                .item_size_estimate(60.0)
                .render_item(|idx| {
                    Node::new()
                        .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                        .child(Text(format!("m-{idx}")))
                        .into_any_view()
                }),
        ];
        SliverScrollView::builder()
            .controller(ctrl)
            .slivers(slivers)
            .test_id("slv-coal")
            .build()
    });
    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller = h.find("slv-coal");
    h.dispatch_scroll(scroller, 0.0, 220.0);
    h.render();

    let hero_key = ItemKey::from_str_hash("hero");
    let hero_node = h.find(&format!("slv-coal-sliver-box-{}", hero_key.raw()));

    // 1. Hero box above scrolled viewport grows 100 -> 160 (+60px) AND main-axis viewport resizes
    //    240 -> 260 in the SAME batch: pending MVCP anchor MUST be restored (+60px scroll shift)!
    let mut batch = EventBatchBuf::new();
    batch.push_resize(SurfaceId::ROOT, hero_node, TimestampUs(16_000), 320.0, 160.0);
    batch.push_resize(SurfaceId::ROOT, scroller, TimestampUs(16_000), 320.0, 260.0);
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    let scroll_after = h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        (scroll_after - 280.0).abs() < 1.5,
        "Sliver MVCP must survive same-batch viewport resize (220 + 60 = 280), got {scroll_after}"
    );

    // 2. 12 simultaneous masonry sliver item Resize events coalesce into 1 sync and update extent.
    let mas_key = ItemKey::from_str_hash("mas");
    let item_nodes: Vec<NodeId> = (0..12)
        .filter_map(|i| {
            h.surface
                .store()
                .find_by_test_id(&format!("slv-coal-sliver-{}-item-{i}", mas_key.raw()))
        })
        .collect();
    assert!(item_nodes.len() >= 8, "expected mounted masonry sliver items");
    let syncs_before = h.surface.in_root_scope(|| ctrl.sync_count());
    let mut mbatch = EventBatchBuf::with_capacity(item_nodes.len(), 0);
    for (i, &nid) in item_nodes.iter().enumerate() {
        mbatch.push_resize(SurfaceId::ROOT, nid, TimestampUs(32_000), 160.0, 90.0 + (i as f32) * 2.0);
    }
    h.surface.dispatch_events(mbatch.as_validated());
    let (syncs_after, extent_after) = h
        .surface
        .in_root_scope(|| (ctrl.sync_count(), ctrl.sliver_extent(1)));
    assert_eq!(syncs_after - syncs_before, 1, "masonry sliver batch must coalesce to 1 sync");
    assert!(extent_after > 480.0, "masonry sliver extent must reflect coalesced measurements: {extent_after}");
}

#[test]
fn virtual_grid2d_composition_hooks_keyboard_opt_out_auto_measure_from_row_and_callbacks() {
    let ctrl_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let nav_log: Rc<RefCell<Vec<(CellCoord, NavDirection)>>> = Rc::new(RefCell::new(Vec::new()));
    let scroll_log: Rc<RefCell<Vec<(f64, f64)>>> = Rc::new(RefCell::new(Vec::new()));
    let vp_log: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let measured_log: Rc<RefCell<Vec<(usize, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let (ctrl_cap, nav_cap, scroll_cap, vp_cap, measured_cap) = (
        Rc::clone(&ctrl_slot), Rc::clone(&nav_log), Rc::clone(&scroll_log),
        Rc::clone(&vp_log), Rc::clone(&measured_log),
    );

    let mut h = Harness::new(400.0, 260.0, move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 200, col_count: 20, default_row_height: 32.0, default_col_width: 100.0,
            frozen_rows: 1, frozen_cols: 1, overscan_rows: 1, overscan_cols: 1,
            ..Grid2DControllerConfig::default()
        });
        ctrl.set_row_height(0, 40.0);
        ctrl_cap.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(260.0))
            .child(
                VirtualGrid2D::builder()
                    .controller(ctrl)
                    .test_id("comp-grid")
                    .keyboard_navigation(false)
                    .auto_measure_rows(true)
                    .auto_measure_from_row(1)
                    .on_navigate_cell(move |ev| nav_cap.borrow_mut().push(ev))
                    .on_scroll(move |off| scroll_cap.borrow_mut().push(off))
                    .on_viewport_change(move |dim| vp_cap.borrow_mut().push(dim))
                    .on_row_measured(move |m| measured_cap.borrow_mut().push(m))
                    .render_cell(|(coord, _): (CellCoord, CellPin)| {
                        let inner_h = if coord.row == 0 { 90.0 } else if coord.row == 2 && coord.col == 1 { 68.0 } else { 28.0 };
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(inner_h))
                            .child(Text(format!("r{}c{}", coord.row, coord.col)))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(6);
    let ctrl = ctrl_slot.get().expect("ctrl");

    // 1. on_viewport_change fired with (400, 260).
    assert!(vp_log.borrow().iter().any(|&(w, ht)| (w - 400.0).abs() < 1.0 && (ht - 260.0).abs() < 1.0));

    // 2. auto_measure_from_row = Some(1): row 0 stays fixed at 40px, row 2 auto-measures to 68px.
    let (h0, h1, h2, off3) = h.surface.in_root_scope(|| {
        (ctrl.row_height(0), ctrl.row_height(1), ctrl.row_height(2), ctrl.row_offset(3))
    });
    assert!((h0 - 40.0).abs() < 0.5, "header row 0 must stay fixed at 40px, got {h0}");
    assert!((h1 - 32.0).abs() < 0.5, "row 1 default 32px, got {h1}");
    assert!((h2 - 68.0).abs() < 0.5, "row 2 auto-measured 68px, got {h2}");
    assert!((off3 - 140.0).abs() < 0.5, "row 3 offset expected 140, got {off3}");
    assert!(measured_log.borrow().iter().any(|&(r, ht)| r == 2 && (ht - 68.0).abs() < 0.5));
    assert!(measured_log.borrow().iter().all(|&(r, _)| r >= 1));

    // 3. keyboard_navigation: false suppresses built-in ArrowRight/ArrowDown handling.
    let scroller = h.find("comp-grid");
    h.dispatch_key(scroller, "ArrowRight");
    h.dispatch_key(scroller, "ArrowDown");
    assert!(nav_log.borrow().is_empty());

    // 4. on_scroll fires on host scroll and does not echo back on programmatic set_scroll.
    h.dispatch_scroll(scroller, 250.0, 480.0);
    assert_eq!(*scroll_log.borrow(), vec![(250.0, 480.0)]);
    scroll_log.borrow_mut().clear();
    h.surface.in_root_scope(|| ctrl.set_scroll(120.0, 320.0));
    h.render();
    assert!(scroll_log.borrow().is_empty());

    // 5. Controller composition helpers.
    h.surface.in_root_scope(|| {
        ctrl.set_frozen(2, 2);
        assert_eq!((ctrl.frozen_rows(), ctrl.frozen_cols()), (2, 2));
        ctrl.set_overscan(3, 2);
        ctrl.set_row_count(250);
        ctrl.set_col_count(30);
        assert_eq!((untrack(|| ctrl.row_count().get()), untrack(|| ctrl.col_count().get())), (250, 30));
        ctrl.update_layout(|l| { let _ = l.set_col_width(0, nativeview_virtual_list::Px16::from_px_u32(150)); true });
        assert!((ctrl.col_offset(1) - 150.0).abs() < 0.5);
        ctrl.set_viewport(500.0, 320.0);
        assert!((untrack(|| ctrl.viewport_width().get()) - 500.0).abs() < 0.5);
    });
}
