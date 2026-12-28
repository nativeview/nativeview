//! Comprehensive tests for `nativeview-primitives::into_view`:
//! - `Nearest` / `Start` / `Center` / `End` alignment & `scroll_padding` + caller padding
//! - Real headless first-frame metric delivery (`commit_to` -> `drain_events` -> `dispatch_events`)
//! - Real `FrameJob` smooth scroll beneath `TraitProvider` (`HostToolkit::WebDom`): intermediate
//!   frames, delayed programmatic acks vs resize metrics vs tiny 1px user reversals, non-finite
//!   `duration_ms` clamp, dynamic `ReducedMotion`, and multi-controller disposal isolation
//! - Dynamic `ScrollAxes::None -> Vertical -> None` lifecycle & overflow-only axis preservation
//! - Composition with `RovingFocus` on a master–detail screen + zero-alloc steady reconciliation

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EdgeInsets, EventBatchBuf, FrameId, NodeId, ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{ContainerSize, HostToolkit, ReducedMotion, TraitStore};
use nativeview_primitives::{
    compute_scroll_into_view_plan, use_roving_scroll_into_view, use_scroll_into_view_controller,
    FocusableEntry, Orientation, RevealAlign, RovingFocus, ScrollAncestorMetric,
    ScrollIntoViewBehavior, ScrollIntoViewController, ScrollIntoViewOptions, ScrollIntoViewStep,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::RowPatch;
use nativeview_style::TypedStyle;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{ContainerType, DebugId, Overflow, Scroll, ScrollAxes};
use nativeview_test_support::measure_allocs;
use nativeview_view::{Node, ReactiveSurface, ScrollProps, Show, Text, TraitProvider, View, component};

nativeview_test_support::install_counting_allocator!();

fn find_by_test_id(surface: &ReactiveSurface, target: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|dbg| dbg.test_id() == target)
    })
}

#[test]
fn pure_plan_handles_alignments_scroll_padding_nested_ancestors_rtl_and_zero_alloc() {
    let inner = ScrollAncestorMetric {
        node: NodeId::from_raw(10).unwrap(),
        viewport: LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 100.0 },
        scroll_offset: (0.0, 0.0), max_offset: (400.0, 500.0), allow_axes: (false, true),
        scroll_padding: EdgeInsets { top: 12.0, right: 0.0, bottom: 16.0, left: 0.0 },
        is_rtl: false, virtual_top_spacer: 0.0,
    };
    let outer = ScrollAncestorMetric {
        node: NodeId::from_raw(2).unwrap(),
        viewport: LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 80.0 },
        scroll_offset: (0.0, 0.0), max_offset: (0.0, 400.0), allow_axes: (false, true),
        scroll_padding: EdgeInsets::all(0.0), is_rtl: false, virtual_top_spacer: 0.0,
    };
    let row = LayoutRect { x: 0.0, y: 200.0, width: 200.0, height: 40.0 };
    let mut out = [ScrollIntoViewStep::default(); 4];

    assert_eq!(compute_scroll_into_view_plan(row, &[inner], ScrollIntoViewOptions::nearest(), &mut out), 1);
    assert!((out[0].target_y - 156.0).abs() < 1e-3);
    assert_eq!(compute_scroll_into_view_plan(row, &[inner], ScrollIntoViewOptions::nearest().block(RevealAlign::Start), &mut out), 1);
    assert!((out[0].target_y - 188.0).abs() < 1e-3);
    assert_eq!(compute_scroll_into_view_plan(row, &[inner], ScrollIntoViewOptions::nearest().block(RevealAlign::Center), &mut out), 1);
    assert!((out[0].target_y - 172.0).abs() < 1e-3);
    assert_eq!(compute_scroll_into_view_plan(row, &[inner], ScrollIntoViewOptions::nearest().block(RevealAlign::End), &mut out), 1);
    assert!((out[0].target_y - 156.0).abs() < 1e-3);

    assert_eq!(compute_scroll_into_view_plan(row, &[inner, outer], ScrollIntoViewOptions::nearest().nested(true), &mut out), 2);
    assert!((out[0].target_y - 156.0).abs() < 1e-3);
    assert!((out[1].target_y - 4.0).abs() < 1e-3);

    let rtl_h = ScrollAncestorMetric {
        node: NodeId::from_raw(20).unwrap(),
        viewport: LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 60.0 },
        scroll_offset: (0.0, 0.0), max_offset: (400.0, 0.0), allow_axes: (true, false),
        scroll_padding: EdgeInsets { top: 0.0, right: 10.0, bottom: 0.0, left: 10.0 },
        is_rtl: true, virtual_top_spacer: 0.0,
    };
    let rtl_item = LayoutRect { x: -120.0, y: 0.0, width: 60.0, height: 60.0 };
    assert_eq!(compute_scroll_into_view_plan(rtl_item, &[rtl_h], ScrollIntoViewOptions::nearest(), &mut out), 1);
    assert!((out[0].target_x - (-130.0)).abs() < 1e-3);

    let (count, allocs) = measure_allocs(|| compute_scroll_into_view_plan(row, &[inner, outer], ScrollIntoViewOptions::nearest(), &mut out));
    assert_eq!(count, 2);
    assert_eq!(allocs.allocs, 0);
}

#[test]
fn roving_focus_master_detail_real_headless_drain_and_zero_alloc_reconcile() {
    let roving_slot: Rc<Cell<Option<LocalSignal<RovingFocus>>>> = Rc::new(Cell::new(None));
    let axes_slot: Rc<Cell<Option<LocalSignal<ScrollAxes>>>> = Rc::new(Cell::new(None));
    let (slot_cb, axes_cb) = (Rc::clone(&roving_slot), Rc::clone(&axes_slot));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let entries: Vec<FocusableEntry> = (0..12).map(|i| FocusableEntry::new(format!("row-{i}"))).collect();
        let mut init = RovingFocus::with_items(Orientation::Vertical, entries);
        init.set_active_index(8);
        let roving = LocalSignal::new(init);
        let toggle_axes = LocalSignal::new(ScrollAxes::None);
        slot_cb.set(Some(roving));
        axes_cb.set(Some(toggle_axes));

        let ctl = use_roving_scroll_into_view(
            roving,
            ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Instant).padding(4.0),
        );

        let mut list = Node::new()
            .test_id("master-list")
            .style(TypedStyle::col().width_px(240.0).height_px(160.0))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical).scroll_padding_top(8.0).scroll_padding_bottom(8.0))
            .with(ctl.container());
        for i in 0..12 {
            list = list.child(
                Node::new()
                    .test_id(format!("row-{i}"))
                    .style(TypedStyle::row().width_px(240.0).height_px(40.0).flex_shrink(0.0))
                    .with(ctl.item(format!("row-{i}")))
                    .child(Text(format!("Row {i}"))),
            );
        }

        let detail = Node::new()
            .test_id("detail-pane")
            .style(TypedStyle::col().width_px(400.0).height_px(160.0))
            .with(ScrollProps::new().axes(move || toggle_axes.get()))
            .with(ctl.container())
            .child(Node::new().style(TypedStyle::row().height_px(400.0)).child(Text("Detail body")));

        let horiz_strip = Node::new()
            .test_id("horiz-strip")
            .style(TypedStyle::row().width_px(200.0).height_px(40.0).overflow_x(Overflow::Auto).overflow_y(Overflow::Hidden))
            .with(ctl.container())
            .child(Text("Wide"));

        Node::new()
            .style(TypedStyle::row().direction(LayoutDirection::Ltr).width_px(900.0).height_px(200.0))
            .child(list)
            .child(detail)
            .child(horiz_strip)
    });

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 900.0, height: 200.0, scale_factor: 1.0 });
    surface.commit_to(FrameId(1), &mut backend).expect("mount");

    let master = find_by_test_id(&surface, "master-list").expect("master");
    let detail = find_by_test_id(&surface, "detail-pane").expect("detail");
    let horiz = find_by_test_id(&surface, "horiz-strip").expect("horiz");
    assert_eq!(surface.store().row::<Scroll>(horiz).axes(), ScrollAxes::Horizontal);

    let mut batch = EventBatchBuf::with_capacity(32, 0);
    backend.drain_events(&mut batch);
    let _ = surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("pending reveal fires");

    let req_y = surface.store().row::<Scroll>(master).requested_scroll_y().expect("requested y");
    assert!((req_y - 212.0).abs() < 1.0, "expected ~212.0, got {req_y}");
    assert_eq!(surface.store().row::<Scroll>(detail).requested_scroll_seq(), 0);

    // Toggle detail axes None -> Vertical -> None cleanly without breaking subscriptions.
    { let _enter = surface.runtime().enter(); axes_slot.get().unwrap().set(ScrollAxes::Vertical); }
    surface.commit_to(FrameId(3), &mut backend).expect("enable detail axes");
    assert_eq!(surface.store().row::<Scroll>(detail).axes(), ScrollAxes::Vertical);
    { let _enter = surface.runtime().enter(); axes_slot.get().unwrap().set(ScrollAxes::None); }
    surface.commit_to(FrameId(4), &mut backend).expect("disable detail axes");
    assert_eq!(surface.store().row::<Scroll>(detail).axes(), ScrollAxes::None);

    // Warm one roving step + reconcile, then assert 0-alloc steady-state step + reconcile.
    { let _enter = surface.runtime().enter(); roving_slot.get().unwrap().with_mut(|r| { assert_eq!(r.set_active_index(9), Some(9)); }); }
    let _ = surface.reconcile(FrameId(5));

    let (_, allocs) = measure_allocs(|| {
        { let _enter = surface.runtime().enter(); roving_slot.get().unwrap().with_mut(|r| { assert_eq!(r.set_active_index(10), Some(10)); }); }
        let _ = surface.reconcile(FrameId(6));
    });
    assert_eq!(allocs.allocs, 0, "warmed roving step + reconciliation must be 0-alloc, got {}", allocs.allocs);
    assert!((surface.store().row::<Scroll>(master).requested_scroll_y().expect("y10") - 292.0).abs() < 1.0);
}

#[component]
fn SmoothTwoControllerHost(
    show_a: LocalSignal<bool>,
    axes_b: LocalSignal<ScrollAxes>,
    ctl_a_slot: Rc<Cell<Option<ScrollIntoViewController>>>,
    ctl_b_slot: Rc<Cell<Option<ScrollIntoViewController>>>,
) -> impl View {
    let ctl_b = use_scroll_into_view_controller(
        ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Auto).duration_ms(160.0),
    );
    ctl_b.scroll_to_id("b-8");
    ctl_b_slot.set(Some(ctl_b));

    let mut list_b = Node::new()
        .test_id("list-b")
        .style(TypedStyle::col().width_px(200.0).height_px(100.0))
        .with(ScrollProps::new().axes(move || axes_b.get()))
        .with(ctl_b.container());
    for i in 0..12 {
        list_b = list_b.child(
            Node::new()
                .test_id(format!("b-{i}"))
                .style(TypedStyle::row().width_px(200.0).height_px(40.0).flex_shrink(0.0))
                .with(ctl_b.item(format!("b-{i}")))
                .child(Text(format!("B {i}"))),
        );
    }

    let slot_a = Rc::clone(&ctl_a_slot);
    Node::new()
        .style(TypedStyle::row().width_px(420.0).height_px(120.0))
        .child(Show::new(move || show_a.get(), move || {
            let ctl_a = use_scroll_into_view_controller(
                ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Auto).duration_ms(160.0),
            );
            ctl_a.scroll_to_id("a-6");
            slot_a.set(Some(ctl_a));
            let mut list_a = Node::new()
                .test_id("list-a")
                .style(TypedStyle::col().width_px(200.0).height_px(100.0))
                .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                .with(ctl_a.container());
            for i in 0..10 {
                list_a = list_a.child(
                    Node::new()
                        .style(TypedStyle::row().width_px(200.0).height_px(40.0).flex_shrink(0.0))
                        .with(ctl_a.item(format!("a-{i}")))
                        .child(Text(format!("A {i}"))),
                );
            }
            list_a
        }))
        .child(list_b)
}

#[test]
fn smooth_scroll_root_scheduler_survives_sibling_disposal_and_handles_acks_vs_tiny_reversals() {
    let mut base_traits = TraitStore::new();
    let _ = base_traits.set::<HostToolkit>(HostToolkit::WebDom);
    let _ = base_traits.set::<ReducedMotion>(false);
    let traits = ReactiveTraitStore::new_root(base_traits);
    let traits_for_root = traits.clone();

    let show_a_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let show_a_cb = Rc::clone(&show_a_slot);
    let axes_b_slot: Rc<Cell<Option<LocalSignal<ScrollAxes>>>> = Rc::new(Cell::new(None));
    let axes_b_cb = Rc::clone(&axes_b_slot);
    let ctl_a_slot: Rc<Cell<Option<ScrollIntoViewController>>> = Rc::new(Cell::new(None));
    let ctl_b_slot: Rc<Cell<Option<ScrollIntoViewController>>> = Rc::new(Cell::new(None));
    let (a_cb, b_cb) = (Rc::clone(&ctl_a_slot), Rc::clone(&ctl_b_slot));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show_a = LocalSignal::new(true);
        let axes_b = LocalSignal::new(ScrollAxes::Vertical);
        show_a_cb.set(Some(show_a));
        axes_b_cb.set(Some(axes_b));
        TraitProvider::new(
            traits_for_root,
            SmoothTwoControllerHost::builder()
                .show_a(show_a).axes_b(axes_b).ctl_a_slot(a_cb).ctl_b_slot(b_cb).build(),
        )
    });

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 420.0, height: 120.0, scale_factor: 1.0 });
    surface.commit_to(FrameId(1), &mut backend).expect("mount");

    let list_b = find_by_test_id(&surface, "list-b").expect("list-b");
    // Step 1 and step 2 using a deterministic work clock (exact 16ms frames -> exact y1, y2, y3).
    thread_local! { static MOCK_US: Cell<u64> = const { Cell::new(0) }; }
    struct ClockReset;
    impl Drop for ClockReset { fn drop(&mut self) { nativeview_engine::ext::frame::set_work_clock(None); } }
    let _clock_guard = ClockReset;
    MOCK_US.with(|c| c.set(1_000_000));
    nativeview_engine::ext::frame::set_work_clock(Some(|| MOCK_US.with(Cell::get)));

    let mut batch = EventBatchBuf::with_capacity(64, 0);
    backend.drain_events(&mut batch);
    let _ = surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("enqueue both");

    // Step 1 (+16ms) and step 2 (+32ms): two outstanding programmatic writes (y1, y2).
    MOCK_US.with(|c| c.set(1_016_000));
    let _ = surface.tick(16);
    let _ = surface.reconcile(FrameId(3));
    let y1 = surface.store().row::<Scroll>(list_b).requested_scroll_y().expect("step 1");
    assert!(y1 > 0.0 && y1 < 259.0, "expected intermediate y1, got {y1}");

    // Unmount controller A while controller B is mid-flight -> root-owned scheduler keeps B alive!
    { let _enter = surface.runtime().enter(); show_a_slot.get().unwrap().set(false); }
    let _ = surface.reconcile(FrameId(4));

    MOCK_US.with(|c| c.set(1_032_000));
    let _ = surface.tick(32);
    let _ = surface.reconcile(FrameId(5));
    let y2 = surface.store().row::<Scroll>(list_b).requested_scroll_y().expect("step 2");
    assert!(y2 > y1 + 1.0, "B must continue after A disposes: y1={y1}, y2={y2}");

    // Delayed ack for y1 while y2 is outstanding must NOT cancel B; step 3 (+48ms) advances to y3.
    let mut old_ack = EventBatchBuf::with_capacity(2, 0);
    old_ack.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: list_b, timestamp: TimestampUs(40),
        x: 0.0, y: y1, content_width: 200.0, content_height: 480.0,
    });
    let _ = surface.dispatch_events(old_ack.as_validated());
    MOCK_US.with(|c| c.set(1_048_000));
    let _ = surface.tick(48);
    let _ = surface.reconcile(FrameId(6));
    let y3 = surface.store().row::<Scroll>(list_b).requested_scroll_y().expect("step 3");
    assert!(y3 > y2 + 1.0, "delayed ack for y1 must not cancel or rewind: y2={y2}, y3={y3}");
    // Deterministically verify row `b-6` (y=[240..280]) is INVISIBLE at y2 (bottom 280 > y2+100)
    // and COMPLETELY VISIBLE at y3? Find the exact row k whose span is INVISIBLE at y2 AND
    // VISIBLE at y3 (so rewinding cache to y2 would scroll, while preserving y3 does NOT!).
    let target_k = (0usize..12)
        .find(|&k| {
            let (top, bot) = (k as f32 * 40.0, (k + 1) as f32 * 40.0);
            let vis_at_y2 = top >= y2 && bot <= y2 + 100.0;
            let vis_at_y3 = top >= y3 && bot <= y3 + 100.0;
            !vis_at_y2 && vis_at_y3
        })
        .expect("deterministic 16ms/32ms/48ms steps yield a row invisible at y2 and visible at y3");
    let mut old_ack2 = EventBatchBuf::with_capacity(2, 0);
    old_ack2.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: list_b, timestamp: TimestampUs(49),
        x: 0.0, y: y2, content_width: 200.0, content_height: 480.0,
    });
    let _ = surface.dispatch_events(old_ack2.as_validated());
    let ctl_b = ctl_b_slot.get().expect("ctl_b");
    let seq_before_instant = surface.store().row::<Scroll>(list_b).requested_scroll_seq();
    {
        let _enter = surface.runtime().enter();
        ctl_b.set_options(ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Instant));
        ctl_b.scroll_to_id(&format!("b-{target_k}"));
    }
    let _ = surface.reconcile(FrameId(7));
    assert_eq!(
        surface.store().row::<Scroll>(list_b).requested_scroll_seq(),
        seq_before_instant,
        "row b-{target_k} is invisible at y2={y2} but visible at y3={y3}; delayed ack y2 must not rewind cache"
    );
    {
        let _enter = surface.runtime().enter();
        ctl_b.set_options(ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Auto).duration_ms(160.0));
    }

    // First-frame-style return to 0 without any intervening ack (after fresh headless drain):
    // must NOT be misclassified as a resize metric; cancels smooth scroll immediately!
    let mut reset_zero = EventBatchBuf::with_capacity(2, 0);
    reset_zero.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: list_b, timestamp: TimestampUs(55),
        x: 0.0, y: 0.0, content_width: 200.0, content_height: 480.0,
    });
    let _ = surface.dispatch_events(reset_zero.as_validated());
    { let _enter = surface.runtime().enter(); ctl_b.scroll_to_id("b-9"); }
    let _ = surface.reconcile(FrameId(8));
    MOCK_US.with(|c| c.set(1_064_000));
    let _ = surface.tick(64);
    let _ = surface.reconcile(FrameId(9));
    let mid_y = surface.store().row::<Scroll>(list_b).requested_scroll_y().expect("mid");
    assert!(mid_y > 1.0);
    let mut back_to_zero = EventBatchBuf::with_capacity(2, 0);
    back_to_zero.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: list_b, timestamp: TimestampUs(70),
        x: 0.0, y: 0.0, content_width: 200.0, content_height: 480.0,
    });
    let _ = surface.dispatch_events(back_to_zero.as_validated());
    let seq_after_zero = surface.store().row::<Scroll>(list_b).requested_scroll_seq();
    MOCK_US.with(|c| c.set(1_080_000));
    let _ = surface.tick(80);
    let _ = surface.reconcile(FrameId(10));
    assert_eq!(surface.store().row::<Scroll>(list_b).requested_scroll_seq(), seq_after_zero, "user scroll back to 0 without intervening ack must cancel smooth scroll");

    // Disabling scroll axes mid-animation must cancel immediately with zero further writes.
    { let _enter = surface.runtime().enter(); ctl_b.scroll_to_id("b-10"); }
    let _ = surface.reconcile(FrameId(11));
    MOCK_US.with(|c| c.set(1_096_000));
    let _ = surface.tick(96);
    let _ = surface.reconcile(FrameId(12));
    { let _enter = surface.runtime().enter(); axes_b_slot.get().unwrap().set(ScrollAxes::None); }
    let _ = surface.reconcile(FrameId(13));
    let seq_disabled = surface.store().row::<Scroll>(list_b).requested_scroll_seq();
    MOCK_US.with(|c| c.set(1_112_000));
    let _ = surface.tick(112);
    let _ = surface.reconcile(FrameId(14));
    assert_eq!(surface.store().row::<Scroll>(list_b).requested_scroll_seq(), seq_disabled, "disabling axes mid-animation must stop further scroll writes");
    { let _enter = surface.runtime().enter(); axes_b_slot.get().unwrap().set(ScrollAxes::Vertical); }
    let _ = surface.reconcile(FrameId(15));

    // Dynamic ReducedMotion mid-flight completes immediately; f32::INFINITY clamps to instant.
    { let _enter = surface.runtime().enter(); ctl_b.scroll_to_id("b-10"); }
    let _ = surface.reconcile(FrameId(16));
    MOCK_US.with(|c| c.set(1_128_000));
    let _ = surface.tick(128);
    let _ = surface.reconcile(FrameId(17));
    let t_rm = traits.clone();
    surface.in_root_scope(|| t_rm.set::<ReducedMotion>(true));
    MOCK_US.with(|c| c.set(1_144_000));
    let _ = surface.tick(144);
    let _ = surface.reconcile(FrameId(18));
    assert!((surface.store().row::<Scroll>(list_b).requested_scroll_y().expect("done") - 340.0).abs() < 1.0);

    let t_rm2 = traits.clone();
    surface.in_root_scope(|| t_rm2.set::<ReducedMotion>(false));
    {
        let _enter = surface.runtime().enter();
        ctl_b.set_options(ScrollIntoViewOptions::nearest().duration_ms(f32::INFINITY));
        ctl_b.scroll_to_id("b-0");
    }
    let _ = surface.reconcile(FrameId(19));
    assert!((surface.store().row::<Scroll>(list_b).requested_scroll_y().expect("inf") - 0.0).abs() < 1.0);
}

#[cfg(feature = "overlays")]
#[component]
fn ResponsiveRevealHost(ctl_slot: Rc<Cell<Option<ScrollIntoViewController>>>) -> impl View {
    let ctl = use_scroll_into_view_controller(
        ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Instant),
    );
    ctl_slot.set(Some(ctl));

    // `@media (min-width: 700px)` sets `scroll_padding_bottom = 24px` (plus 18 dummy media rules
    // to exercise warmed zero-alloc overflow > 16 matching rules!).
    let mut media_style = TypedStyle::col().width_px(200.0).height_px(100.0);
    for px in 1u16..=18 {
        let mut p = RowPatch::new();
        p.set(Scroll::SCROLL_PADDING_TOP, px % 2);
        media_style = media_style.at(MediaQuery::min_width(100), p);
    }
    let mut pad_patch = RowPatch::new();
    pad_patch.set(Scroll::SCROLL_PADDING_BOTTOM, 24u16);
    media_style = media_style.at(MediaQuery::min_width(700), pad_patch);

    let mut list = Node::new().test_id("resp-list").style(media_style)
        .with(ScrollProps::new().axes(ScrollAxes::Vertical)).with(ctl.container());
    for i in 0..8 {
        list = list.child(Node::new().test_id(format!("r-{i}")).style(TypedStyle::row().width_px(200.0).height_px(40.0).flex_shrink(0.0)).with(ctl.item(format!("r-{i}"))).child(Text(format!("R {i}"))));
    }
    let mut pad_cq = RowPatch::new();
    pad_cq.set(Scroll::SCROLL_PADDING_BOTTOM, 30u16);
    let mut padded_list = Node::new().test_id("padded-list")
        .style(TypedStyle::col().width_px(200.0).height_px(100.0).at_container(ContainerQuery::min_width(300), pad_cq))
        .with(ScrollProps::new().axes(ScrollAxes::Vertical)).with(ctl.container());
    for i in 0..8 {
        padded_list = padded_list.child(Node::new().style(TypedStyle::row().width_px(200.0).height_px(40.0).flex_shrink(0.0)).with(ctl.item(format!("p-{i}"))).child(Text(format!("P {i}"))));
    }
    let padded_box = Node::new().test_id("padded-cq-box")
        .style(TypedStyle::col().width_px(320.0).height_px(120.0).padding_x(16.0).container_type(ContainerType::InlineSize))
        .child(padded_list);
    let mut named_cq = RowPatch::new();
    named_cq.set(Scroll::SCROLL_PADDING_BOTTOM, 20u16);
    let mut named_list = Node::new().test_id("named-list")
        .style(TypedStyle::col().width_px(200.0).height_px(100.0).at_named_container("panel", ContainerQuery::min_width(300), named_cq))
        .with(ScrollProps::new().axes(ScrollAxes::Vertical)).with(ctl.container());
    for i in 0..8 {
        named_list = named_list.child(Node::new().style(TypedStyle::row().width_px(200.0).height_px(40.0).flex_shrink(0.0)).with(ctl.item(format!("n-{i}"))).child(Text(format!("N {i}"))));
    }
    let named_box = Node::new().test_id("named-cq-box")
        .style(TypedStyle::col().width_px(360.0).height_px(120.0).padding_x(10.0).container_type(ContainerType::InlineSize).container_name("panel"))
        .child(named_list);
    Node::new().style(TypedStyle::row().width_px(900.0).height_px(200.0)).child(list).child(padded_box).child(named_box)
}

#[cfg(feature = "overlays")]
#[test]
fn responsive_media_padded_and_named_containers_and_over_16_rules_zero_alloc() {
    let mut base_traits = TraitStore::new();
    let _ = base_traits.set::<ContainerSize>(ContainerSize::new(900.0, 200.0));
    let traits = ReactiveTraitStore::new_root(base_traits);
    let traits_for_root = traits.clone();
    let ctl_slot: Rc<Cell<Option<ScrollIntoViewController>>> = Rc::new(Cell::new(None));
    let ctl_cb = Rc::clone(&ctl_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(traits_for_root, ResponsiveRevealHost::builder().ctl_slot(ctl_cb).build())
    });

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 900.0, height: 200.0, scale_factor: 1.0 });
    let frame = Cell::new(1u64);
    let pump = |surf: &mut ReactiveSurface, bk: &mut HeadlessBackend| {
        for _ in 0..3 {
            let next = frame.get() + 1;
            frame.set(next);
            surf.commit_to(FrameId(next), bk).expect("commit");
            let mut b = EventBatchBuf::with_capacity(64, 0);
            bk.drain_events(&mut b);
            if b.is_empty() { break; }
            let _ = surf.dispatch_events(b.as_validated());
        }
    };
    pump(&mut surface, &mut backend);

    let ctl = ctl_slot.get().expect("ctl mounted inside TraitProvider");
    let list = find_by_test_id(&surface, "resp-list").expect("resp-list");
    let padded_list = find_by_test_id(&surface, "padded-list").expect("padded-list");
    let named_list = find_by_test_id(&surface, "named-list").expect("named-list");

    // 1) `@media (min-width: 700)` applies bottom padding 24px -> row 5 [200..240] reveals to 164px.
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("r-5"); }
    pump(&mut surface, &mut backend);
    let y_wide = surface.store().row::<Scroll>(list).requested_scroll_y().expect("wide y");
    assert!((y_wide - 164.0).abs() < 1.5, "expected @media scroll_padding_bottom=24 -> ~164, got {y_wide}");

    // 2) Warmed >16 matching rules (19 matching rules on `resp-list`) allocate 0 heap memory!
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("r-6"); }
    let f1 = frame.get() + 1;
    frame.set(f1);
    let _ = surface.reconcile(FrameId(f1));
    let f2 = frame.get() + 1;
    frame.set(f2);
    let (_, allocs) = measure_allocs(|| {
        { let _enter = surface.runtime().enter(); ctl.scroll_to_id("r-7"); }
        let _ = surface.reconcile(FrameId(f2));
    });
    assert_eq!(allocs.allocs, 0, "warmed >16 matching rules must allocate 0, got {}", allocs.allocs);

    // 3) Padded 320px container (-32px padding = 288px < 300px): rule does NOT match -> ~140px!
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("p-5"); }
    pump(&mut surface, &mut backend);
    let y_padded = surface.store().row::<Scroll>(padded_list).requested_scroll_y().expect("padded y");
    assert!((y_padded - 140.0).abs() < 1.5, "padded 288px content-box must NOT match min-width:300 (~140), got {y_padded}");

    // 4) Named "panel" 360px container (-20px padding = 340px >= 300px): matches -> ~160px!
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("n-5"); }
    pump(&mut surface, &mut backend);
    let y_named = surface.store().row::<Scroll>(named_list).requested_scroll_y().expect("named y");
    assert!((y_named - 160.0).abs() < 1.5, "named panel 340px content-box must match min-width:300 (~160), got {y_named}");

    // 5) Resize viewport to 500px (< 700px): `@media` stops matching -> bottom padding 0 -> ~140px!
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 500.0, height: 200.0, scale_factor: 1.0 });
    let t_narrow = traits.clone();
    surface.in_root_scope(|| t_narrow.set::<ContainerSize>(ContainerSize::new(500.0, 200.0)));
    pump(&mut surface, &mut backend);
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("r-0"); }
    pump(&mut surface, &mut backend);
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("r-5"); }
    pump(&mut surface, &mut backend);
    let y_narrow = surface.store().row::<Scroll>(list).requested_scroll_y().expect("narrow y");
    assert!((y_narrow - 140.0).abs() < 1.5, "narrow viewport (<700px) must drop @media padding (~140), got {y_narrow}");
}

#[cfg(feature = "overlays")]
#[test]
fn live_interaction_observer_preserves_ancestor_active_on_child_leave_and_clears_on_surface_exit() {
    use nativeview_abi::{EventFlags, InteractionEvent, PointerEventInput, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::RulePredicate;
    let ctl_slot: Rc<Cell<Option<ScrollIntoViewController>>> = Rc::new(Cell::new(None));
    let ctl_cb = Rc::clone(&ctl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctl = use_scroll_into_view_controller(ScrollIntoViewOptions::nearest().behavior(ScrollIntoViewBehavior::Instant));
        ctl_cb.set(Some(ctl));
        let mut active_patch = RowPatch::new();
        active_patch.set(Scroll::SCROLL_PADDING_BOTTOM, 24u16);
        let mut list = Node::new().test_id("active-list")
            .style(TypedStyle::col().width_px(200.0).height_px(100.0).when(RulePredicate::state(InteractionState::ACTIVE), active_patch))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical)).with(ctl.container());
        for i in 0..8 {
            list = list.child(Node::new().test_id(format!("a-{i}")).style(TypedStyle::row().width_px(200.0).height_px(40.0).flex_shrink(0.0)).with(ctl.item(format!("a-{i}"))).child(Text(format!("A {i}"))));
        }
        list
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 });
    let frame = Cell::new(0u64);
    let pump = |surf: &mut ReactiveSurface, bk: &mut HeadlessBackend| {
        for _ in 0..3 {
            let f = frame.get() + 1; frame.set(f);
            surf.commit_to(FrameId(f), bk).expect("commit");
            let mut b = EventBatchBuf::with_capacity(32, 0);
            bk.drain_events(&mut b);
            if b.is_empty() { break; }
            let _ = surf.dispatch_events(b.as_validated());
        }
    };
    pump(&mut surface, &mut backend);
    let (list, child0, ctl) = (find_by_test_id(&surface, "active-list").expect("active-list"), find_by_test_id(&surface, "a-0").expect("a-0"), ctl_slot.get().expect("ctl"));

    // 0) Secondary mouse button (right-click, button=2) must NOT trigger `:active` padding!
    let mut rdown = EventBatchBuf::with_capacity(2, 0);
    let mut rpd = PointerEventInput::at(SurfaceId::ROOT, child0, TimestampUs(5), InteractionEvent::PointerDown, 20.0, 20.0);
    rpd.pointer_id = 1; rpd.buttons = 2; rpd.pointer_type = NV_POINTER_TYPE_MOUSE; rpd.flags = EventFlags::EMPTY.with_pointer_button(2);
    rdown.push_pointer(rpd);
    let _ = surface.dispatch_events(rdown.as_validated());
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("a-5"); }
    pump(&mut surface, &mut backend);
    let y_secondary = surface.store().row::<Scroll>(list).requested_scroll_y().expect("secondary y");
    assert!((y_secondary - 140.0).abs() < 1.5, "secondary button must NOT set :active padding (~140), got {y_secondary}");
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("a-0"); }
    pump(&mut surface, &mut backend);

    // 1) Primary press on descendant `a-0` -> move to ancestor `active-list` keeps `:active` padding=24.
    let mut down = EventBatchBuf::with_capacity(4, 0);
    let mut pd = PointerEventInput::at(SurfaceId::ROOT, child0, TimestampUs(10), InteractionEvent::PointerDown, 20.0, 20.0);
    pd.pointer_id = 1; pd.buttons = 1; pd.pointer_type = NV_POINTER_TYPE_MOUSE;
    let mut pl = PointerEventInput::at(SurfaceId::ROOT, child0, TimestampUs(20), InteractionEvent::PointerLeave, 20.0, 20.0);
    pl.pointer_id = 1; pl.buttons = 1; pl.pointer_type = NV_POINTER_TYPE_MOUSE;
    let mut pm = PointerEventInput::at(SurfaceId::ROOT, list, TimestampUs(21), InteractionEvent::PointerMove, 20.0, 90.0);
    pm.pointer_id = 1; pm.buttons = 1; pm.pointer_type = NV_POINTER_TYPE_MOUSE;
    down.push_pointer(pd); down.push_pointer(pl); down.push_pointer(pm);
    let _ = surface.dispatch_events(down.as_validated());

    // 2) Simultaneous touch tap + release emitting `PointerLeave(ROOT)` must NOT wipe mouse hover or `:active`!
    let mut touch = EventBatchBuf::with_capacity(4, 0);
    let mut td = PointerEventInput::at(SurfaceId::ROOT, child0, TimestampUs(24), InteractionEvent::PointerDown, 10.0, 10.0);
    td.pointer_id = 7; td.buttons = 1; td.pointer_type = NV_POINTER_TYPE_TOUCH;
    let mut tu = PointerEventInput::at(SurfaceId::ROOT, child0, TimestampUs(25), InteractionEvent::PointerUp, 10.0, 10.0);
    tu.pointer_id = 7; tu.pointer_type = NV_POINTER_TYPE_TOUCH;
    let mut tl = PointerEventInput::at(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(26), InteractionEvent::PointerLeave, 10.0, 10.0);
    tl.pointer_id = 7; tl.pointer_type = NV_POINTER_TYPE_TOUCH;
    touch.push_pointer(td); touch.push_pointer(tu); touch.push_pointer(tl);
    let _ = surface.dispatch_events(touch.as_validated());

    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("a-5"); }
    pump(&mut surface, &mut backend);
    let y_active = surface.store().row::<Scroll>(list).requested_scroll_y().expect("active y");
    assert!((y_active - 164.0).abs() < 1.5, "child leave + simultaneous touch PointerLeave(ROOT) must keep mouse :active (~164), got {y_active}");

    // 3) Genuine mouse surface exit (`PointerLeave` on `NodeId::ROOT`) clears hover & uncaptured active!
    let mut exit = EventBatchBuf::with_capacity(2, 0);
    let mut root_leave = PointerEventInput::at(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(30), InteractionEvent::PointerLeave, -10.0, -10.0);
    root_leave.pointer_id = 1; root_leave.pointer_type = NV_POINTER_TYPE_MOUSE;
    exit.push_pointer(root_leave);
    let _ = surface.dispatch_events(exit.as_validated());
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("a-0"); }
    pump(&mut surface, &mut backend);
    { let _enter = surface.runtime().enter(); ctl.scroll_to_id("a-5"); }
    pump(&mut surface, &mut backend);
    let y_exited = surface.store().row::<Scroll>(list).requested_scroll_y().expect("exited y");
    assert!((y_exited - 140.0).abs() < 1.5, "mouse surface exit must clear :active padding (~140), got {y_exited}");
}
