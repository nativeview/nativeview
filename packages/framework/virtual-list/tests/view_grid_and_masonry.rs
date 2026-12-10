//! Headless integration tests for [`VirtualGrid`] and [`VirtualMasonry`] over real
//! `ReactiveSurface` + `HeadlessBackend` (`TaffyStoreLayout`).

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, ScrollEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_accessibility::SetSemantics;
use nativeview_backend_headless::{HeadlessBackend, HeadlessMutation};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole, Scroll};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{
    AriaConfig, GridColumns, GridLayoutConfig, ItemLoadState, LifecycleMode, MasonryLayoutConfig,
    MasonryPlacement, NavDirection, OverscanConfig, PrefetchConfig, Px16, RecyclePoolConfig,
    RecycledSlot, VirtualGrid, VirtualGridController, VirtualListControllerConfig, VirtualMasonry,
    VirtualMasonryController,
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

    fn set_viewport(&mut self, width: f32, height: f32) {
        self.backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width,
                height,
                scale_factor: 1.0,
            },
        );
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

    fn dispatch_scroll(&mut self, node: NodeId, x: f32, y: f32, dt_ms: u64) {
        self.ts_us += dt_ms.max(1) * 1_000;
        let mut buf = EventBatchBuf::new();
        buf.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            x,
            y,
            content_width: 800.0,
            content_height: 100_000.0,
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
fn virtual_grid_autofit_resize_preserves_anchor_and_recalculates_columns() {
    let ctrl_slot: Rc<Cell<Option<VirtualGridController>>> = Rc::new(Cell::new(None));
    let width_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let width_cap = Rc::clone(&width_slot);

    let mut h = Harness::new(400.0, 300.0, move || {
        let vp_w = LocalSignal::new(400.0f32);
        width_cap.set(Some(vp_w));

        let ctrl = VirtualGridController::for_grid(
            VirtualListControllerConfig {
                item_count: 100,
                fixed_item_size: Some(60.0),
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(60),
                    trailing_px16: Px16::from_px_u32(60),
                    max_leading_px16: Px16::from_px_u32(120),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            GridLayoutConfig {
                columns: GridColumns::AutoFit {
                    min_item_width_px: 180.0,
                    max_columns: Some(6),
                },
                main_gap_px16: Px16::from_px_u32(10),
                cross_gap_px16: Px16::from_px_u32(10),
                ..GridLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));

        Node::new()
            .style(move || {
                TypedStyle::new()
                    .width_px(vp_w.get())
                    .height_px(300.0)
                    .flex_col()
            })
            .child(
                VirtualGrid::builder()
                    .controller(ctrl)
                    .test_id("autofit-grid")
                    .aria(AriaConfig::grid("Catalog"))
                    .render_item(|idx| {
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                            .child(Text(format!("card-{idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(4);

    let ctrl = ctrl_slot.get().expect("ctrl");
    let vp_w = width_slot.get().expect("vp_w");

    // 400px with min 180 + gap 10 => (400 + 10) / 190 = 2 columns.
    let cols_400 = h
        .surface
        .in_root_scope(|| untrack(|| ctrl.active_columns().get()));
    assert_eq!(cols_400, 2, "400px should fit 2 columns");

    // Verify ARIA grid + gridcell + SetSemantics.
    let scroller = h.find("autofit-grid");
    let a11y = h
        .surface
        .store()
        .try_row::<Accessibility>(scroller)
        .expect("grid Accessibility");
    assert_eq!(a11y.role(), Some(AriaRole::Grid));
    let cell0 = h.find("autofit-grid-item-0");
    let cell0_a11y = h
        .surface
        .store()
        .try_row::<Accessibility>(cell0)
        .expect("cell Accessibility");
    assert_eq!(cell0_a11y.role(), Some(AriaRole::GridCell));
    let cell0_ss = h
        .surface
        .store()
        .try_row::<SetSemantics>(cell0)
        .expect("SetSemantics");
    assert_eq!(cell0_ss.pos_in_set(), 1);
    assert_eq!(cell0_ss.set_size(), 100);

    // Scroll down to row 10 (item 20 at top: 10 * (60 + 10) = 700px).
    h.surface.in_root_scope(|| ctrl.scroll_to_offset(700.0));
    h.render();
    let seq_before = h.surface.in_root_scope(|| ctrl.requested_scroll_seq());
    let scroll_before = h
        .surface
        .in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!((scroll_before - 700.0).abs() < 1.0);

    // Resize container to 800px => (800 + 10) / 190 = 4 columns!
    // Item 20 moves from row 10 (700px) to row 5 (5 * 70 = 350px).
    h.set_viewport(800.0, 300.0);
    h.surface.in_root_scope(|| vp_w.set(800.0));
    h.render();
    h.pump_layout(4);

    let (cols_800, scroll_after, seq_after) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.active_columns().get()),
            untrack(|| ctrl.scroll_offset().get()),
            ctrl.requested_scroll_seq(),
        )
    });
    assert_eq!(cols_800, 4, "800px should fit 4 columns");
    assert!(
        seq_after > seq_before,
        "cross-axis resize must emit scroll anchor adjustment"
    );
    assert!(
        (scroll_after - 350.0).abs() < 2.0,
        "item 20 should remain anchored at ~350px in 4-column layout, got {scroll_after}"
    );
}

#[test]
fn virtual_grid_col_span_auto_measured_row_heights_and_2d_keyboard_nav() {
    let ctrl_slot: Rc<Cell<Option<VirtualGridController>>> = Rc::new(Cell::new(None));
    let nav_log: Rc<RefCell<Vec<(usize, NavDirection)>>> = Rc::new(RefCell::new(Vec::new()));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let nav_cap = Rc::clone(&nav_log);

    let mut h = Harness::new(320.0, 300.0, move || {
        let ctrl = VirtualGridController::for_grid(
            VirtualListControllerConfig {
                item_count: 20,
                item_size_estimate: 50.0,
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(100),
                    trailing_px16: Px16::from_px_u32(100),
                    max_leading_px16: Px16::from_px_u32(100),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            GridLayoutConfig {
                columns: GridColumns::Fixed(3),
                main_gap_px16: Px16::from_px_u32(10),
                cross_gap_px16: Px16::from_px_u32(10),
                ..GridLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));

        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(320.0)
                    .height_px(300.0)
                    .flex_col(),
            )
            .child(
                VirtualGrid::builder()
                    .controller(ctrl)
                    .test_id("spanned-grid")
                    .selected_index(0usize)
                    // Item 0 is a full-width 3-column banner.
                    .get_col_span(|(idx, cols)| if idx == 0 { cols } else { 1 })
                    .on_navigate(move |ev| nav_cap.borrow_mut().push(ev))
                    .render_item(|idx| {
                        // Row 0: item 0 (span 3) = 80px.
                        // Row 1: items 1 (40px), 2 (110px), 3 (60px) -> row 1 height should become 110px!
                        let h_px = match idx {
                            0 => 80.0,
                            1 => 40.0,
                            2 => 110.0,
                            3 => 60.0,
                            _ => 50.0,
                        };
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(h_px))
                            .child(Text(format!("g-{idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(6);

    let ctrl = ctrl_slot.get().expect("ctrl");
    let (f0, f1, f2, f3, f4) = h.surface.in_root_scope(|| {
        (
            ctrl.item_frame(0).expect("f0"),
            ctrl.item_frame(1).expect("f1"),
            ctrl.item_frame(2).expect("f2"),
            ctrl.item_frame(3).expect("f3"),
            ctrl.item_frame(4).expect("f4"),
        )
    });

    // Item 0 spans all 3 columns: width = 320px, height = 80px.
    assert!((f0.cross_size_px16.to_f32() - 320.0).abs() < 1.5);
    assert!((f0.main_size_px16.to_f32() - 80.0).abs() < 1.0);
    // Row 1 starts at 80 + 10 = 90px, and its height is max(40, 110, 60) = 110px.
    assert!((f1.main_offset_px16.to_f32() - 90.0).abs() < 1.0);
    assert!((f2.main_offset_px16.to_f32() - 90.0).abs() < 1.0);
    assert!((f3.main_offset_px16.to_f32() - 90.0).abs() < 1.0);
    assert!((f1.main_size_px16.to_f32() - 110.0).abs() < 1.0);
    // Row 2 (item 4) starts at 90 + 110 + 10 = 210px!
    assert!(
        (f4.main_offset_px16.to_f32() - 210.0).abs() < 1.0,
        "row 2 offset expected 210px, got {}",
        f4.main_offset_px16.to_f32()
    );

    // 2D keyboard navigation: 0 (row 0, col 0) -> Down -> 1 (row 1, col 0) -> Right -> 2 -> Down -> 5.
    let scroller = h.find("spanned-grid");
    h.dispatch_key(scroller, "ArrowDown");
    h.dispatch_key(scroller, "ArrowRight");
    h.dispatch_key(scroller, "ArrowDown");
    assert_eq!(
        *nav_log.borrow(),
        vec![
            (1, NavDirection::Down),
            (2, NavDirection::Right),
            (5, NavDirection::Down),
        ]
    );
}

#[test]
fn virtual_grid_recycled_and_lazy_placeholder_modes() {
    let prefetch_ranges: Rc<RefCell<Vec<Range<usize>>>> = Rc::new(RefCell::new(Vec::new()));
    let prefetch_cap = Rc::clone(&prefetch_ranges);
    let ctrl_slot: Rc<Cell<Option<VirtualGridController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(400.0, 240.0, move || {
        let ctrl = VirtualGridController::for_grid(
            VirtualListControllerConfig {
                item_count: 400,
                fixed_item_size: Some(60.0),
                lifecycle: LifecycleMode::Recycled(RecyclePoolConfig::default()),
                prefetch: PrefetchConfig {
                    base_items: 4,
                    max_leading_items: 12,
                    ..PrefetchConfig::default()
                },
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(60),
                    trailing_px16: Px16::from_px_u32(60),
                    max_leading_px16: Px16::from_px_u32(120),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            GridLayoutConfig {
                columns: GridColumns::Fixed(2),
                ..GridLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));

        VirtualGrid::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .viewport_cross_override(400.0)
            .test_id("recycled-grid")
            .get_load_state(|idx| {
                if idx >= 20 {
                    ItemLoadState::Loading
                } else {
                    ItemLoadState::Ready
                }
            })
            .on_range_needed(move |r| prefetch_cap.borrow_mut().push(r))
            .render_placeholder(|idx| Text(format!("skeleton-{idx}")).into_any_view())
            .render_recycled_item(|slot: RecycledSlot| {
                Node::new()
                    .child(Text(move || format!("slot-{}", slot.index.get())))
                    .into_any_view()
            })
            .build()
    });

    let scroller = h.find("recycled-grid");
    let sr = h
        .surface
        .store()
        .try_row::<Scroll>(scroller)
        .expect("Scroll row");
    assert_eq!(sr.virtual_total_height(), Some(200.0 * 60.0));

    // Scroll across idx=20 boundary to verify lazy-loading placeholders activate + prefetch fires,
    // then scroll further in steady state (all Loading) and verify ZERO node creation/destruction!
    h.dispatch_scroll(scroller, 0.0, 300.0, 16);
    h.dispatch_scroll(scroller, 0.0, 900.0, 16);
    h.dispatch_scroll(scroller, 0.0, 1200.0, 16);
    let muts = h.backend.last_mutations();
    let created = muts
        .iter()
        .filter(|m| matches!(m, HeadlessMutation::Create(..)))
        .count();
    let destroyed = muts
        .iter()
        .filter(|m| matches!(m, HeadlessMutation::Remove(..)))
        .count();
    assert_eq!(
        created, 0,
        "recycled grid steady-state scroll must create 0 NodeStore nodes"
    );
    assert_eq!(
        destroyed, 0,
        "recycled grid steady-state scroll must destroy 0 NodeStore nodes"
    );
    assert!(
        !prefetch_ranges.borrow().is_empty(),
        "on_range_needed must fire while scrolling recycled grid"
    );
}

#[test]
fn virtual_masonry_shortest_column_banner_span_zero_overlap_and_10k_o_viewport() {
    let ctrl_slot: Rc<Cell<Option<VirtualMasonryController>>> = Rc::new(Cell::new(None));
    let nav_log: Rc<RefCell<Vec<(usize, NavDirection)>>> = Rc::new(RefCell::new(Vec::new()));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let nav_cap = Rc::clone(&nav_log);

    let mut h = Harness::new(320.0, 400.0, move || {
        let ctrl = VirtualMasonryController::for_masonry(
            VirtualListControllerConfig {
                item_count: 10_000,
                item_size_estimate: 100.0,
                recompute_chunk_size: 2048,
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(100),
                    trailing_px16: Px16::from_px_u32(100),
                    max_leading_px16: Px16::from_px_u32(100),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            MasonryLayoutConfig {
                columns: GridColumns::Fixed(3),
                placement: MasonryPlacement::ShortestColumn,
                main_gap_px16: Px16::from_px_u32(10),
                cross_gap_px16: Px16::from_px_u32(10),
                ..MasonryLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));

        Node::new()
            .style(
                TypedStyle::new()
                    .width_px(320.0)
                    .height_px(400.0)
                    .flex_col(),
            )
            .child(
                VirtualMasonry::builder()
                    .controller(ctrl)
                    .test_id("waterfall")
                    .selected_index(0usize)
                    // Item 4 is a full-width 3-column banner!
                    .get_col_span(|(idx, cols)| if idx == 4 { cols } else { 1 })
                    .on_navigate(move |ev| nav_cap.borrow_mut().push(ev))
                    .render_item(|idx| {
                        let card_h = match idx {
                            0 => 180.0, // col 0: 0..180
                            1 => 80.0,  // col 1: 0..80 (shortest!)
                            2 => 120.0, // col 2: 0..120
                            3 => 60.0,  // goes into col 1 (shortest!): 90..150
                            4 => 50.0, // 3-col banner: starts below max(180, 150, 120) + 10 = 190..240
                            _ => 70.0 + ((idx % 4) as f32) * 25.0,
                        };
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(card_h))
                            .child(Text(format!("pin-{idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(6);

    let ctrl = ctrl_slot.get().expect("ctrl");

    // 1. O(viewport) node count invariant even at 10,000 items!
    let live_nodes = h.surface.store().stats().live_nodes;
    assert!(
        live_nodes < 120,
        "10k VirtualMasonry must mount only O(viewport) nodes, got {live_nodes}"
    );

    // 2. Verify shortest-column placement & full-width banner span!
    let (f0, f1, f2, f3, f4, visible) = h.surface.in_root_scope(|| {
        (
            ctrl.item_frame(0).expect("f0"),
            ctrl.item_frame(1).expect("f1"),
            ctrl.item_frame(2).expect("f2"),
            ctrl.item_frame(3).expect("f3"),
            ctrl.item_frame(4).expect("f4"),
            ctrl.visible_items(),
        )
    });

    // Item 3 must land in column 1 (same cross_offset as item 1), starting at 80 + 10 = 90px.
    assert_eq!(
        f3.cross_offset_px16, f1.cross_offset_px16,
        "item 3 must be placed in shortest column (col 1)"
    );
    assert!((f3.main_offset_px16.to_f32() - 90.0).abs() < 1.0);
    // Item 4 is a 3-column banner starting below col 0 (180 + 10 = 190px) and spanning full width.
    assert!((f4.cross_size_px16.to_f32() - 320.0).abs() < 1.5);
    assert!(
        (f4.main_offset_px16.to_f32() - 190.0).abs() < 1.0,
        "banner expected at y=190px, got {}",
        f4.main_offset_px16.to_f32()
    );
    assert!((f0.main_size_px16.to_f32() - 180.0).abs() < 1.0);
    assert!((f2.main_size_px16.to_f32() - 120.0).abs() < 1.0);

    // 3. Zero overlapping rects across all placed visible cards!
    assert!(visible.len() >= 5);
    for i in 0..visible.len() {
        for j in (i + 1)..visible.len() {
            let a = visible[i];
            let b = visible[j];
            let a_y0 = a.main_offset_px16.raw();
            let a_y1 = a.main_end_px16().raw();
            let b_y0 = b.main_offset_px16.raw();
            let b_y1 = b.main_end_px16().raw();
            let a_x0 = u64::from(a.cross_offset_px16.raw());
            let a_x1 = a_x0 + u64::from(a.cross_size_px16.raw());
            let b_x0 = u64::from(b.cross_offset_px16.raw());
            let b_x1 = b_x0 + u64::from(b.cross_size_px16.raw());
            let overlap_y = a_y0 < b_y1 && b_y0 < a_y1;
            let overlap_x = a_x0 < b_x1 && b_x0 < a_x1;
            assert!(
                !(overlap_x && overlap_y),
                "masonry cards {} and {} overlap: a={a:?} b={b:?}",
                a.index,
                b.index
            );
        }
    }

    // 4. 2D spatial keyboard nav: 0 (col 0) -> Right -> col 1 (1 or 3) -> Down -> 4 (banner).
    let scroller = h.find("waterfall");
    h.dispatch_key(scroller, "ArrowRight");
    h.dispatch_key(scroller, "ArrowDown");
    let navs = nav_log.borrow();
    assert_eq!(navs.len(), 2);
    assert_eq!(navs[0].1, NavDirection::Right);
    assert!(navs[0].0 == 1 || navs[0].0 == 3);
    assert_eq!(navs[1].1, NavDirection::Down);
}

#[test]
fn virtual_masonry_coalesces_sixteen_item_resizes_into_single_chunk_recompute() {
    use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
    use nativeview_virtual_list::{GridColumns, VirtualListController};

    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut h = Harness::new(320.0, 640.0, move || {
        let ctrl = VirtualListController::for_masonry(
            VirtualListControllerConfig { item_count: 32, item_size_estimate: 60.0, recompute_chunk_size: 4, ..Default::default() },
            MasonryLayoutConfig { columns: GridColumns::Fixed(2), main_gap_px16: Px16::from_px_u32(8), cross_gap_px16: Px16::from_px_u32(8), ..Default::default() },
        );
        ctrl_cap.set(Some(ctrl));
        VirtualMasonry::builder()
            .controller(ctrl)
            .viewport_override(640.0)
            .viewport_cross_override(320.0)
            .test_id("mas-coal")
            .render_item(|idx| Node::new().style(TypedStyle::new().width_pct(100.0).height_px(60.0)).child(Text(format!("m-{idx}"))).into_any_view())
            .build()
    });
    let ctrl = ctrl_slot.get().expect("ctrl");
    let nodes: Vec<NodeId> = (0..16).map(|i| h.find(&format!("mas-coal-item-{i}"))).collect();
    let rec_before = h.surface.in_root_scope(|| ctrl.reconcile_count());
    let mut batch = EventBatchBuf::with_capacity(16, 0);
    for (i, &nid) in nodes.iter().enumerate() {
        batch.push_resize(SurfaceId::ROOT, nid, TimestampUs(16_000), 156.0, 80.0 + (i as f32) * 4.0);
    }
    h.surface.dispatch_events(batch.as_validated());
    let (rec_after, still_dirty) = h.surface.in_root_scope(|| (ctrl.reconcile_count(), ctrl.is_layout_dirty()));
    assert_eq!(rec_after - rec_before, 1, "16 masonry resizes must coalesce into 1 reconcile");
    assert!(still_dirty, "16-item batch with chunk_size=4 must run 1 chunk (4/32 items), leaving layout dirty");
    h.surface.in_root_scope(|| ctrl.flush_layout());
    assert!(!h.surface.in_root_scope(|| ctrl.is_layout_dirty()));
}
