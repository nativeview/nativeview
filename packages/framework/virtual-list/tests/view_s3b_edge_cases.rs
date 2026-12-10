//! Adversarial regression tests for Slice S3b (`VirtualGrid`, `VirtualMasonry`,
//! `VirtualGrid2D`, and `SliverScrollView`) over real `ReactiveSurface` + `HeadlessBackend`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, NodeId, ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Display, Interaction, Layout, PointerEvents, Scroll, ScrollAxes, Transform, Visual,
};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, InlineDirection, Grid2DControllerConfig, GridColumns, GridLayoutConfig,
    ItemKey, LifecycleMode, MasonryLayoutConfig, MasonryPlacement, NavDirection, OverscanConfig,
    Px16, RecyclePoolConfig, RecycledSlot, ScrollAlign, Sliver, SliverController,
    SliverControllerConfig, SliverScrollView, StickyMode, VirtualGrid, VirtualGrid2D,
    VirtualGrid2DController, VirtualGridController, VirtualListControllerConfig, VirtualMasonry,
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
        backend.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 1.0 });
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
        self.backend.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 1.0 });
    }

    fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface.commit_to(self.frame_id, &mut self.backend).expect("commit_to");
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
            if pushed == 0 { break; }
            let dirty = self.surface.dispatch_events(self.layout_buf.as_validated());
            if dirty || self.surface.has_dirty_work() { self.render(); } else { break; }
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
            content_width: 100_000.0,
            content_height: 100_000.0,
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn find(&self, tid: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(tid);
        assert!(found.is_some(), "missing '{tid}'");
        found.expect("verified Some")
    }
}

#[test]
fn virtual_grid_positioned_canvas_clears_virtual_top_spacer_and_mirrors_rtl_columns() {
    let ctrl_slot: Rc<Cell<Option<VirtualGridController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(320.0, 200.0, move || {
        let ctrl = VirtualGridController::for_grid(
            VirtualListControllerConfig {
                item_count: 60,
                fixed_item_size: Some(50.0),
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(50),
                    trailing_px16: Px16::from_px_u32(50),
                    max_leading_px16: Px16::from_px_u32(50),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            GridLayoutConfig {
                columns: GridColumns::Fixed(3),
                direction: InlineDirection::Rtl,
                cross_gap_px16: Px16::from_px_u32(10),
                ..GridLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));
        VirtualGrid::builder()
            .controller(ctrl)
            .viewport_override(200.0)
            .viewport_cross_override(320.0)
            .test_id("rtl-grid")
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller = h.find("rtl-grid");
    h.surface.in_root_scope(|| ctrl.scroll_to_offset(400.0));
    h.render();

    // PositionedCanvas must NEVER set virtual_top_spacer (items already sit at full absolute Y).
    let sr = h.surface.store().try_row::<Scroll>(scroller).expect("Scroll");
    assert_eq!(sr.virtual_top_spacer(), None);
    assert_eq!(sr.virtual_total_height(), Some(20.0 * 50.0));

    // RTL vertical 3-column grid (320px, gap 10px => col width 100px):
    // col 0 sits on the right (x=220), col 1 in middle (x=110), col 2 on the left (x=0).
    let (f0, f1, f2) = h.surface.in_root_scope(|| {
        (
            ctrl.item_frame(0).expect("f0"),
            ctrl.item_frame(1).expect("f1"),
            ctrl.item_frame(2).expect("f2"),
        )
    });
    assert!((f0.cross_offset_px16.to_f32() - 220.0).abs() < 1.5);
    assert!((f1.cross_offset_px16.to_f32() - 110.0).abs() < 1.5);
    assert!((f2.cross_offset_px16.to_f32() - 0.0).abs() < 1.5);
}

#[test]
fn virtual_grid_and_masonry_recycled_retire_never_writes_zero_and_updates_cross_size() {
    let ctrl_slot: Rc<Cell<Option<VirtualMasonryController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(310.0, 200.0, move || {
        let ctrl = VirtualMasonryController::for_masonry(
            VirtualListControllerConfig {
                item_count: 80,
                item_size_estimate: 60.0,
                lifecycle: LifecycleMode::Recycled(RecyclePoolConfig::default()),
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(40),
                    trailing_px16: Px16::from_px_u32(40),
                    max_leading_px16: Px16::from_px_u32(40),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            MasonryLayoutConfig {
                columns: GridColumns::Fixed(2),
                placement: MasonryPlacement::ShortestColumn,
                cross_gap_px16: Px16::from_px_u32(10),
                ..MasonryLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(310.0).height_px(200.0).flex_col())
            .child(
                VirtualMasonry::builder()
                    .controller(ctrl)
                    .test_id("recycled-mas")
                    // Item 20 spans 2 columns (full 310px width), others span 1 column (150px).
                    .get_col_span(|(idx, cols)| if idx == 20 { cols } else { 1 })
                    .render_recycled_item(|slot: RecycledSlot| {
                        Node::new()
                            .style(move || {
                                let idx = slot.index.get();
                                let ht = if idx.is_multiple_of(2) { 90.0 } else { 55.0 };
                                TypedStyle::new().width_pct(100.0).height_px(ht)
                            })
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(6);
    let ctrl = ctrl_slot.get().expect("ctrl");

    // Initial items measured accurately (90px and 55px).
    let (s0, s1) = h.surface.in_root_scope(|| (ctrl.item_size(0), ctrl.item_size(1)));
    assert!((s0 - 90.0).abs() < 1.0, "s0={s0}");
    assert!((s1 - 55.0).abs() < 1.0, "s1={s1}");

    // Scroll deep so initial slots retire/recycle across single-col and 2-col spanned item 20!
    h.surface
        .in_root_scope(|| ctrl.scroll_to_index(20, ScrollAlign::Start));
    h.render();
    h.pump_layout(6);

    // Retired items must NOT have been overwritten with 0x0!
    let (s0_after, s1_after, f20) = h.surface.in_root_scope(|| {
        (
            ctrl.item_size(0),
            ctrl.item_size(1),
            ctrl.item_frame(20).expect("f20"),
        )
    });
    assert!((s0_after - 90.0).abs() < 1.0, "retired slot corrupted item 0: {s0_after}");
    assert!((s1_after - 55.0).abs() < 1.0, "retired slot corrupted item 1: {s1_after}");
    assert!(
        (f20.cross_size_px16.to_f32() - 310.0).abs() < 1.5,
        "recycled slot must update cross_size to full 310px for spanned item 20, got {}",
        f20.cross_size_px16.to_f32()
    );

    // Verify the recycled slot hosting item 20 actually has width=310px in Taffy layout!
    let active_slots = h.surface.in_root_scope(|| ctrl.active_slots());
    let slot20 = active_slots.iter().find(|s| s.index == 20).expect("slot bound to item 20");
    let slot_node = h.find(&format!("recycled-mas-slot-{}", slot20.slot_id.raw()));
    let slot_rect = h.backend.scene().layout_of(slot_node).expect("slot20 layout");
    assert!((slot_rect.width - 310.0).abs() < 1.5, "slot width expected 310, got {}", slot_rect.width);
}

#[test]
fn virtual_masonry_chunked_recompute_prevents_stale_tail_overlap_and_navigate_flushes_dirty() {
    let ctrl_slot: Rc<Cell<Option<VirtualMasonryController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(300.0, 200.0, move || {
        let ctrl = VirtualMasonryController::for_masonry(
            VirtualListControllerConfig {
                item_count: 300,
                item_size_estimate: 40.0,
                recompute_chunk_size: 40,
                overscan: OverscanConfig {
                    base_px16: Px16::from_px_u32(40),
                    trailing_px16: Px16::from_px_u32(40),
                    max_leading_px16: Px16::from_px_u32(40),
                    lookahead_secs: 0.0,
                },
                ..VirtualListControllerConfig::default()
            },
            MasonryLayoutConfig {
                columns: GridColumns::Fixed(2),
                ..MasonryLayoutConfig::default()
            },
        );
        ctrl_cap.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(300.0).height_px(200.0).flex_col())
            .child(
                VirtualMasonry::builder()
                    .controller(ctrl)
                    .test_id("chunked-mas")
                    .render_item(|idx| {
                        // Tall measured items push frontier (0..40) far past stale placements[40..].
                        let ht = if idx < 10 { 160.0 } else { 80.0 };
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(ht))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(4);
    let ctrl = ctrl_slot.get().expect("ctrl");
    assert!(
        h.surface.in_root_scope(|| ctrl.is_layout_dirty()),
        "300 items with chunk 40 must remain dirty right after initial measurements"
    );

    // Scroll to y=900 (inside the freshly extended frontier, overlapping old stale tail Y range).
    let scroller = h.find("chunked-mas");
    h.dispatch_scroll(scroller, 0.0, 900.0);

    let visible = h.surface.in_root_scope(|| ctrl.visible_items());
    assert!(!visible.is_empty());
    for i in 0..visible.len() {
        for j in (i + 1)..visible.len() {
            let a = visible[i];
            let b = visible[j];
            let overlap_y =
                a.main_offset_px16.raw() < b.main_end_px16().raw() && b.main_offset_px16.raw() < a.main_end_px16().raw();
            let ax0 = u64::from(a.cross_offset_px16.raw());
            let ax1 = ax0 + u64::from(a.cross_size_px16.raw());
            let bx0 = u64::from(b.cross_offset_px16.raw());
            let bx1 = bx0 + u64::from(b.cross_size_px16.raw());
            assert!(
                !(overlap_y && ax0 < bx1 && bx0 < ax1),
                "mid-chunked recompute emitted overlapping rects: a={a:?} b={b:?}"
            );
        }
    }

    // Navigating down from item 39 while dirty must flush dirty chunks and advance past 39!
    let next = h.surface.in_root_scope(|| ctrl.navigate(39, NavDirection::Down));
    assert!(
        next.is_some_and(|n| n > 39),
        "navigate must flush dirty masonry and advance past frontier, got {next:?}"
    );
    assert!(!h.surface.in_root_scope(|| ctrl.is_layout_dirty()));
}

#[test]
fn virtual_grid2d_frozen_padding_clip_pointer_events_small_counts_and_migration() {
    let ctrl_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(400.0, 240.0, move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 50,
            col_count: 20,
            default_row_height: 30.0,
            default_col_width: 100.0,
            padding_top: 20.0,
            padding_left: 16.0,
            frozen_rows: 1,
            frozen_cols: 1,
            overscan_rows: 1,
            overscan_cols: 1,
            ..Grid2DControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(240.0))
            .child(
                VirtualGrid2D::builder()
                    .controller(ctrl)
                    .test_id("pad-sheet")
                    .render_cell(|(c, _): (CellCoord, CellPin)| {
                        Text(format!("{}:{}", c.row, c.col)).into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(4);
    let ctrl = ctrl_slot.get().expect("ctrl");

    // 1. At scroll=(0,0) with padding=(16,20):
    //    - corner sits at (16, 20) with size (100, 30), z=3, PointerEvents::None.
    //    - frozen-rows sits at top=20, left=116 (clipped right of corner!), height=30, z=2.
    //    - frozen-cols sits at top=50 (clipped below corner!), left=16, width=100, z=2.
    let fr_band = h.find("pad-sheet-frozen-rows");
    let fc_band = h.find("pad-sheet-frozen-cols");
    let corner_band = h.find("pad-sheet-frozen-corner");
    let corner_cell = h.find("pad-sheet-cell-0-0");

    let fr_rect = h.backend.scene().layout_of(fr_band).expect("fr_band layout");
    let fc_rect = h.backend.scene().layout_of(fc_band).expect("fc_band layout");
    let cn_rect = h.backend.scene().layout_of(corner_band).expect("corner layout");
    assert!((cn_rect.x - 16.0).abs() < 0.5 && (cn_rect.y - 20.0).abs() < 0.5);
    assert!((fr_rect.x - 116.0).abs() < 0.5 && (fr_rect.y - 20.0).abs() < 0.5);
    assert!((fc_rect.x - 16.0).abs() < 0.5 && (fc_rect.y - 50.0).abs() < 0.5);

    // Overlay bands pass pointer events through; actual cells accept pointer events.
    assert_eq!(
        h.surface.store().try_row::<Interaction>(fr_band).and_then(|r| r.pointer_events()),
        Some(PointerEvents::None)
    );
    assert_eq!(
        h.surface.store().try_row::<Interaction>(corner_cell).and_then(|r| r.pointer_events()),
        Some(PointerEvents::Auto)
    );

    // 2. Scroll to (50, 100) (> padding): corner pins to (0, 0), fr_band pins to (100, 0), fc_band pins to (0, 30)!
    let scroller = h.find("pad-sheet");
    h.dispatch_scroll(scroller, 50.0, 100.0);
    let fr_rect2 = h.backend.scene().layout_of(fr_band).expect("fr_band scrolled");
    let fc_rect2 = h.backend.scene().layout_of(fc_band).expect("fc_band scrolled");
    let cn_rect2 = h.backend.scene().layout_of(corner_band).expect("corner scrolled");
    assert!(cn_rect2.x.abs() < 0.5 && cn_rect2.y.abs() < 0.5);
    assert!((fr_rect2.x - 100.0).abs() < 0.5 && fr_rect2.y.abs() < 0.5);
    assert!(fc_rect2.x.abs() < 0.5 && (fc_rect2.y - 30.0).abs() < 0.5);

    // 3. scroll_to_cell echo suppression: echoing back emitted (x, y) must NOT bump requested_scroll_seq.
    h.surface.in_root_scope(|| {
        ctrl.scroll_to_cell(10, 5, ScrollAlign::Start, ScrollAlign::Start);
    });
    h.render();
    let (seq1, sx1, sy1) = h.surface.in_root_scope(|| {
        (ctrl.requested_scroll_seq(), untrack(|| ctrl.scroll_x().get()), untrack(|| ctrl.scroll_y().get()))
    });
    h.dispatch_scroll(scroller, sx1 as f32, sy1 as f32);
    assert_eq!(h.surface.in_root_scope(|| ctrl.requested_scroll_seq()), seq1);

    // 4. set_dimensions preserves existing custom sizes AND emits scroll clamp command when shrinking!
    h.surface.in_root_scope(|| {
        ctrl.set_row_height(0, 48.0);
        ctrl.set_dimensions(60, 25);
    });
    assert!((h.surface.in_root_scope(|| ctrl.row_height(0)) - 48.0).abs() < 0.5);

    // Shrink below frozen_rows / frozen_cols (row_count=1 <= frozen_rows=1, col_count=1 <= frozen_cols=1).
    let seq_before_shrink = h.surface.in_root_scope(|| ctrl.requested_scroll_seq());
    h.surface.in_root_scope(|| ctrl.set_dimensions(1, 1));
    h.render();
    assert!(h.surface.in_root_scope(|| ctrl.requested_scroll_seq()) > seq_before_shrink);
    assert_eq!(h.surface.store().try_row::<Layout>(fr_band).map(|l| l.display()), Some(Display::None));
    assert_eq!(h.surface.store().try_row::<Layout>(fc_band).map(|l| l.display()), Some(Display::None));

    // 5. Restore dimensions and verify set_frozen band migration keeps cell (0, 1) live & responsive!
    h.surface.in_root_scope(|| {
        ctrl.set_dimensions(20, 10);
        ctrl.set_frozen(0, 0);
    });
    h.render();
    h.surface.in_root_scope(|| ctrl.set_col_width(1, 180.0));
    h.render();
    let migrated_cell = h.find("pad-sheet-cell-0-1");
    let m_rect = h.backend.scene().layout_of(migrated_cell).expect("migrated cell layout");
    assert!((m_rect.width - 180.0).abs() < 1.0, "migrated cell width expected 180, got {}", m_rect.width);
}

#[test]
fn sliver_scroll_view_sticky_pointer_passthrough_z_order_fixed_resize_horizontal_and_autofit() {
    // Part A: Vertical SliverScrollView with StickyMode::Stack, fixed box resize, AutoFit grid,
    // and MVCP anchoring on a visible leading Box sliver.
    let ctrl_slot: Rc<Cell<Option<SliverController>>> = Rc::new(Cell::new(None));
    let vp_w_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let vp_w_cap = Rc::clone(&vp_w_slot);

    let mut h = Harness::new(400.0, 300.0, move || {
        let vp_w = LocalSignal::new(400.0f32);
        vp_w_cap.set(Some(vp_w));
        let ctrl = SliverController::new(SliverControllerConfig {
            overscan_px: 80.0,
            sticky_mode: StickyMode::Stack { max_depth: 2 },
            ..SliverControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        Node::new()
            .style(move || TypedStyle::new().width_px(vp_w.get()).height_px(300.0))
            .child(
                SliverScrollView::builder()
                    .controller(ctrl)
                    .test_id("adv-sliver")
                    .slivers(vec![
                        Sliver::box_view("top-box", 120.0, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                                .into_any_view()
                        })
                        .fixed_extent(true),
                        Sliver::sticky_header("s-outer", 40.0, StickyMode::Stack { max_depth: 2 }, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                                .into_any_view()
                        })
                        .level(0)
                        .fixed_extent(true),
                        Sliver::sticky_header("s-inner", 32.0, StickyMode::Stack { max_depth: 2 }, || {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                                .into_any_view()
                        })
                        .level(1)
                        .fixed_extent(true),
                        Sliver::grid(
                            "af-grid",
                            24,
                            GridColumns::AutoFit {
                                min_item_width_px: 180.0,
                                max_columns: Some(4),
                            },
                        )
                        .item_size_estimate(50.0)
                        .render_item(|_| {
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                                .into_any_view()
                        }),
                    ])
                    .build(),
            )
    });

    h.pump_layout(5);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let vp_w = vp_w_slot.get().expect("vp_w");
    let scroller = h.find("adv-sliver");

    // 1. Growing a fixed_extent(true) SliverBox via set_box_extent resizes its Taffy node immediately!
    let top_box_key = ItemKey::from_str_hash("top-box");
    let top_box_node = h.find(&format!("adv-sliver-sliver-box-{}", top_box_key.raw()));
    assert!((h.backend.scene().layout_of(top_box_node).expect("box").height - 120.0).abs() < 1.0);
    h.surface.in_root_scope(|| assert!(ctrl.set_box_extent(0, 180.0)));
    h.render();
    assert!(
        (h.backend.scene().layout_of(top_box_node).expect("box resized").height - 180.0).abs() < 1.0,
        "fixed_extent(true) box node must update height after set_box_extent"
    );

    // 2. While scrolled partially into top-box (y=60 < 180), growing top-box anchors on top-box itself
    //    (scroll must stay at 60 instead of jumping down to follow the later grid sliver!).
    h.dispatch_scroll(scroller, 0.0, 60.0);
    h.surface.in_root_scope(|| assert!(ctrl.set_box_extent(0, 220.0)));
    h.render();
    assert!(
        (h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 60.0).abs() < 1.0,
        "growing visible leading box sliver must not yank scroll away from it"
    );

    // 3. Scroll past both nested sticky headers: verify overlay has PointerEvents::None,
    //    headers have PointerEvents::Auto + fixed heights + z_index(outer) > z_index(inner)!
    h.dispatch_scroll(scroller, 0.0, 320.0);
    let overlay = h.find("adv-sliver-sticky-overlay");
    assert_eq!(
        h.surface.store().try_row::<Interaction>(overlay).and_then(|r| r.pointer_events()),
        Some(PointerEvents::None)
    );
    let outer_key = ItemKey::from_str_hash("s-outer");
    let inner_key = ItemKey::from_str_hash("s-inner");
    let outer_node = h.find(&format!("adv-sliver-sticky-{}", outer_key.raw()));
    let inner_node = h.find(&format!("adv-sliver-sticky-{}", inner_key.raw()));
    assert_eq!(
        h.surface.store().try_row::<Interaction>(outer_node).and_then(|r| r.pointer_events()),
        Some(PointerEvents::Auto)
    );
    let outer_z = h
        .surface
        .store()
        .try_row::<Visual>(outer_node)
        .and_then(|v| v.z_index())
        .expect("outer z_index");
    let inner_z = h
        .surface
        .store()
        .try_row::<Visual>(inner_node)
        .and_then(|v| v.z_index())
        .expect("inner z_index");
    assert!(outer_z > inner_z, "outer sticky header z_index ({outer_z}) must exceed nested ({inner_z})");
    assert!((h.backend.scene().layout_of(outer_node).expect("outer rect").height - 40.0).abs() < 1.0);
    assert!((h.backend.scene().layout_of(inner_node).expect("inner rect").height - 32.0).abs() < 1.0);
    let inner_tf = h.surface.store().try_row::<Transform>(inner_node).expect("inner tf");
    assert!((inner_tf.translate_y() - 40.0).abs() < 1.0);

    // 4. Scrolling back above first sticky header hides overlay cleanly (`Display::None`).
    h.dispatch_scroll(scroller, 0.0, 0.0);
    assert!(h.surface.in_root_scope(|| untrack(|| ctrl.sticky_headers().get())).is_empty());
    assert_eq!(
        h.surface.store().try_row::<Layout>(overlay).map(|l| l.display()),
        Some(Display::None)
    );

    // 5. AutoFit cross-axis resize (400px -> 800px: 2 cols -> 4 cols) halves grid sliver extent!
    let grid_ext_before = h.surface.in_root_scope(|| ctrl.sliver_extent(3));
    h.set_viewport(800.0, 300.0);
    h.surface.in_root_scope(|| vp_w.set(800.0));
    h.render();
    h.pump_layout(5);
    let grid_ext_after = h.surface.in_root_scope(|| ctrl.sliver_extent(3));
    assert!(
        grid_ext_after < grid_ext_before * 0.6,
        "AutoFit 2->4 cols must halve grid sliver extent: before={grid_ext_before}, after={grid_ext_after}"
    );

    // Part B: Horizontal SliverScrollView auto-measurement + scroll_to_sliver_item + ScrollAxes::Horizontal.
    let hctrl_slot: Rc<Cell<Option<SliverController>>> = Rc::new(Cell::new(None));
    let hctrl_cap = Rc::clone(&hctrl_slot);
    let mut hh = Harness::new(300.0, 160.0, move || {
        let ctrl = SliverController::with_axis(Axis::Horizontal);
        hctrl_cap.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(300.0).height_px(160.0))
            .child(
                SliverScrollView::builder()
                    .controller(ctrl)
                    .test_id("h-sliver")
                    .slivers(vec![
                        Sliver::box_view("h-lead", 80.0, || {
                            Node::new()
                                .style(TypedStyle::new().width_px(120.0).height_pct(100.0))
                                .into_any_view()
                        }),
                        Sliver::list("h-cards", 20)
                            .fixed_item_size(90.0)
                            .render_item(|idx| {
                                Node::new()
                                    .style(TypedStyle::new().width_px(90.0).height_pct(100.0))
                                    .child(Text(format!("c-{idx}")))
                                    .into_any_view()
                            }),
                    ])
                    .build(),
            )
    });
    hh.pump_layout(5);
    let hctrl = hctrl_slot.get().expect("hctrl");
    let h_scroller = hh.find("h-sliver");
    let h_sr = hh.surface.store().try_row::<Scroll>(h_scroller).expect("h Scroll");
    assert_eq!(h_sr.axes(), ScrollAxes::Horizontal);
    assert!((hh.surface.in_root_scope(|| hctrl.sliver_extent(0)) - 120.0).abs() < 1.0);
    assert_eq!(h_sr.virtual_total_width(), Some(120.0 + 20.0 * 90.0));
    assert_eq!(h_sr.virtual_total_height(), None);

    // scroll_to_sliver_item(1, 5, Start) => 120 + 5 * 90 = 570px along X!
    hh.surface.in_root_scope(|| {
        hctrl.scroll_to_sliver_item(1, 5, ScrollAlign::Start);
    });
    hh.render();
    let h_sr2 = hh.surface.store().try_row::<Scroll>(h_scroller).expect("h Scroll 2");
    assert_eq!(h_sr2.requested_scroll_x(), Some(570.0));
    assert_eq!(h_sr2.requested_scroll_y(), None);
}
