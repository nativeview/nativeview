//! Tests for [`RoutePresentation::CardStack`] (peeking underlying card edge, preserved scroll
//! state, accessible peek tap-to-pop, LRU memory-pressure eviction) and leading-edge back-swipe
//! coordination ([`EdgeSwipeBlockers`]: nested horizontal scrollers, active text-selection handles,
//! non-modal bottom sheets, and topmost-stack-only popping).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput,
    MemoryPressureLevel, NV_POINTER_TYPE_TOUCH, PointerEventInput, ScrollEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::LocalSignal;
use nativeview_store::{Length, NodeId};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AriaRole, DebugId, Display, Layout, Overlay, OverlayFlags, OverlayLayer,
    ScrollAxes, TextHighlightSpan, TextHighlights, Visual,
};
use nativeview_view::{
    AnyView, MemoryPressurePolicy, Node, ReactiveSurface, RetainPolicy, ScrollProps, Text,
    table_fn,
};

use nativeview_router::{
    EdgeSwipeBack, EdgeSwipeBlockers, EdgeSwipeConfig, EdgeSwipeOutcome, InteractiveBackGesture,
    Navigator, QueryParams, RetentionPolicy, Routable, RoutePresentation, RouterProvider,
    use_router,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum CardRoute {
    Home,
    Card(u32),
}

impl Routable for CardRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        if path == "/" {
            return Some(Self::Home);
        }
        path.strip_prefix("/card/")
            .and_then(|s| s.parse::<u32>().ok())
            .map(Self::Card)
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".to_owned(),
            Self::Card(id) => format!("/card/{id}"),
        }
    }

    fn title(&self) -> Option<&'static str> {
        match self {
            Self::Home => Some("Home"),
            Self::Card(_) => Some("Card"),
        }
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Home => RoutePresentation::Push,
            Self::Card(_) => RoutePresentation::card_stack(10, 14),
        }
    }
}

fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

fn find_by_data_slot(surface: &ReactiveSurface, slot: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == slot)
    })
}

#[test]
fn card_stack_keeps_underlay_mounted_peeking_and_pops_on_peek_press_with_lru_eviction() {
    let nav_slot: Rc<Cell<Option<Navigator<CardRoute>>>> = Rc::new(Cell::new(None));
    let nav_capture = Rc::clone(&nav_slot);
    let home_mounts = Rc::new(Cell::new(0u32));
    let home_mounts_cb = Rc::clone(&home_mounts);
    let card1_mounts = Rc::new(Cell::new(0u32));
    let card1_mounts_cb = Rc::clone(&card1_mounts);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nav_capture = Rc::clone(&nav_capture);
        let home_mounts_cb = Rc::clone(&home_mounts_cb);
        let card1_mounts_cb = Rc::clone(&card1_mounts_cb);
        RouterProvider::new(CardRoute::Home, move |route| {
            nav_capture.set(Some(use_router::<CardRoute>()));
            match route {
                CardRoute::Home => {
                    home_mounts_cb.set(home_mounts_cb.get() + 1);
                    AnyView::new(Node::new().test_id("page-home").child(Text("Home")))
                }
                CardRoute::Card(id) => {
                    if *id == 1 {
                        card1_mounts_cb.set(card1_mounts_cb.get() + 1);
                    }
                    AnyView::new(
                        Node::new()
                            .test_id(format!("page-card-{id}"))
                            .child(Text(format!("Card {id}"))),
                    )
                }
            }
        })
        .retention(RetentionPolicy::KeepAlive(
            RetainPolicy::new(4).memory_pressure(MemoryPressurePolicy::EvictAllOnAny),
        ))
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    assert_eq!(home_mounts.get(), 1);
    assert!(find_by_test_id(&surface, "page-home").is_some());

    // Push Card(1): Home stays mounted as CardUnderlay with peek strip; Card(1) is CardActive inset 10px.
    surface.in_root_scope(|| {
        nav_slot.get().unwrap().push(CardRoute::Card(1)).unwrap();
    });
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(home_mounts.get(), 1, "Home must stay mounted without remounting");
    assert_eq!(card1_mounts.get(), 1);
    assert!(find_by_test_id(&surface, "page-home").is_some());
    assert!(find_by_test_id(&surface, "page-card-1").is_some());

    // Active card wrapper is inset from the top by peek_px = 10 dp.
    let card1_node = find_by_test_id(&surface, "page-card-1").expect("card 1");
    let mut cur = surface.store().parent(card1_node);
    let mut found_inset = false;
    while let Some(anc) = cur {
        if surface
            .store()
            .try_row::<Layout>(anc)
            .is_some_and(|l| l.inset_top() == Length::points(10.0))
        {
            found_inset = true;
            break;
        }
        cur = surface.store().parent(anc);
    }
    assert!(found_inset, "active CardStack slot must be inset from the top by peek_px = 10 dp");

    // Underlying Home card exposes an accessible clickable peek button labeled "Back to Home".
    let peek = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "card-stack-peek")
                && surface
                    .store()
                    .try_row::<Layout>(id)
                    .is_some_and(|l| l.display() != Display::None)
        })
        .expect("visible peek strip");
    let a11y = surface.store().try_row::<Accessibility>(peek).expect("peek a11y");
    assert_eq!(a11y.role(), Some(AriaRole::Button));
    assert_eq!(a11y.label(), "Back to Home");

    // Push Card(2) and Card(3): Home and Card(1) move into hidden RetainSet, Card(2) peeks under Card(3).
    surface.in_root_scope(|| {
        let nav = nav_slot.get().unwrap();
        nav.push(CardRoute::Card(2)).unwrap();
        nav.push(CardRoute::Card(3)).unwrap();
    });
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert!(find_by_test_id(&surface, "page-card-2").is_some());
    assert!(find_by_test_id(&surface, "page-card-3").is_some());

    // Under Critical memory pressure, deeper hidden cards (Home, Card(1)) are evicted LRU,
    // while active Card(3) and its peeking underlay Card(2) stay mounted.
    surface.notify_memory_pressure(MemoryPressureLevel::Critical);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert!(find_by_test_id(&surface, "page-home").is_none(), "deep hidden Home evicted under critical pressure");
    assert!(find_by_test_id(&surface, "page-card-1").is_none(), "deep hidden Card 1 evicted under critical pressure");
    assert!(find_by_test_id(&surface, "page-card-2").is_some(), "peeking underlay Card 2 stays mounted");
    assert!(find_by_test_id(&surface, "page-card-3").is_some(), "active Card 3 stays mounted");

    // Pressing the visible peek strip pops Card(3) back to Card(2).
    let visible_peek = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "card-stack-peek")
                && surface
                    .store()
                    .try_row::<Layout>(id)
                    .is_some_and(|l| l.display() != Display::None)
        })
        .expect("Card 2 peek strip");
    let mut ev = EventBatchBuf::new();
    ev.push_press(SurfaceId::ROOT, visible_peek, TimestampUs(100), 0.0, 0.0);
    surface.dispatch_events(ev.as_validated());
    surface.commit_to(FrameId(5), &mut backend).expect("frame 5");
    let current = surface.in_root_scope(|| nav_slot.get().unwrap().current_route());
    assert_eq!(current, CardRoute::Card(2));
}

#[test]
fn edge_swipe_blockers_coordinate_pure_state_machine() {
    let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::default());
    assert_eq!(
        g.pointer_down_coordinated(
            1, 8.0, 120.0, 390.0, 1_000, true, 0.0,
            EdgeSwipeBlockers { nested_horizontal_scroll_can_consume: true, ..EdgeSwipeBlockers::NONE },
        ),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(
        g.pointer_down_coordinated(
            1, 8.0, 120.0, 390.0, 2_000, true, 0.0,
            EdgeSwipeBlockers { active_text_selection_handle: true, ..EdgeSwipeBlockers::NONE },
        ),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(
        g.pointer_down_coordinated(
            1, 8.0, 120.0, 390.0, 3_000, true, 0.0,
            EdgeSwipeBlockers { pointer_in_non_modal_overlay: true, ..EdgeSwipeBlockers::NONE },
        ),
        EdgeSwipeOutcome::Ignored
    );
    assert_eq!(
        g.pointer_down_coordinated(1, 8.0, 120.0, 390.0, 4_000, true, 0.0, EdgeSwipeBlockers::NONE),
        EdgeSwipeOutcome::Pending
    );
}

fn dispatch_leading_swipe(surface: &mut ReactiveSurface, target: NodeId, base_ts: u64) {
    let mut ev = EventBatchBuf::new();
    ev.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(base_ts),
        event: InteractionEvent::PointerDown,
        x: 8.0,
        y: 120.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(ev.as_validated());
    let mut mv = EventBatchBuf::new();
    mv.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(base_ts + 16_000),
        event: InteractionEvent::PointerMove,
        x: 200.0,
        y: 120.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(mv.as_validated());
    let mut up = EventBatchBuf::new();
    up.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(base_ts + 32_000),
        event: InteractionEvent::PointerUp,
        x: 260.0,
        y: 120.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(up.as_validated());
}

#[test]
fn leading_edge_swipe_yields_to_horizontal_scroller_selection_handles_and_non_modal_sheet_but_pops_above_sheet() {
    let outer_pops = Rc::new(Cell::new(0u32));
    let inner_pops = Rc::new(Cell::new(0u32));
    let scroller_x_cell: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let outer_cb = Rc::clone(&outer_pops);
    let inner_cb = Rc::clone(&inner_pops);
    let scroller_cap = Rc::clone(&scroller_x_cell);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let scroller_x = LocalSignal::new(120.0f32);
        scroller_cap.set(Some(scroller_x));
        let outer_cb = Rc::clone(&outer_cb);
        let inner_cb = Rc::clone(&inner_cb);
        EdgeSwipeBack::new(true, move |()| outer_cb.set(outer_cb.get() + 1))
            .presentation(RoutePresentation::card_stack(10, 14))
            .previous(Node::new().test_id("outer-prev").child(Text("Outer Prev")))
            .child(
                EdgeSwipeBack::new(true, move |()| inner_cb.set(inner_cb.get() + 1))
                    .config(EdgeSwipeConfig::default().reduced_motion(true))
                    .previous(Node::new().test_id("inner-prev").child(Text("Inner Prev")))
                    .child(
                        Node::new()
                            .test_id("page-body")
                            .style(TypedStyle::col().width_pct(100.0).height_pct(100.0))
                            // 1. Nested horizontal scroller (`scroll_x > 0` blocks; `0` allows)
                            .child(
                                Node::new()
                                    .test_id("h-scroller")
                                    .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                                    .with(nativeview_view::table_effect(
                                        move || scroller_x.get(),
                                        |tx, node, &x| {
                                            nativeview_view::scroll_to(tx, node, Some(x), None);
                                        },
                                    ))
                                    .child(Node::new().test_id("h-scroller-child").child(Text("Wide"))),
                            )
                            // 2. Text block with active selection start handle
                            .child(
                                Node::new()
                                    .test_id("selected-text")
                                    .with(table_fn(|tx, node| {
                                        let hl = TextHighlights::new(vec![
                                            TextHighlightSpan::selection(0, 5, true, false, false),
                                        ]);
                                        tx.edit::<Visual>(node).text_highlights(Some(&hl));
                                    }))
                                    .child(Text("Hello world")),
                            )
                            // 3. Open non-modal bottom sheet (`OverlayLayer::Hint`)
                            .child(
                                Node::new()
                                    .test_id("non-modal-sheet")
                                    .with(table_fn(|tx, node| {
                                        tx.edit::<Overlay>(node)
                                            .layer(OverlayLayer::Hint)
                                            .options(OverlayFlags::OPEN);
                                    }))
                                    .child(Node::new().test_id("sheet-inner").child(Text("Margin"))),
                            ),
                    ),
            )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // Seed viewport layout rects on every live node so both outer and inner EdgeSwipeBack containers
    // know their 390×844 viewport dimensions.
    let all_nodes: Vec<NodeId> = surface.store().live_nodes().collect();
    let mut layout_ev = EventBatchBuf::new();
    for &nid in &all_nodes {
        layout_ev.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT,
            node: nid,
            timestamp: TimestampUs(1),
            x: 0.0,
            y: 0.0,
            width: 390.0,
            height: 844.0,
        });
    }
    surface.dispatch_events(layout_ev.as_validated());

    // 1. Nested horizontal scroller with scroll_x = 120 must win (0 pops).
    let scroller_child = find_by_test_id(&surface, "h-scroller-child").expect("scroller child");
    dispatch_leading_swipe(&mut surface, scroller_child, 10_000);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert_eq!(inner_pops.get(), 0);
    assert_eq!(outer_pops.get(), 0);

    // 2. Active text-selection handle must win (0 pops).
    let selected = find_by_test_id(&surface, "selected-text").expect("selected text");
    dispatch_leading_swipe(&mut surface, selected, 100_000);
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert_eq!(inner_pops.get(), 0);
    assert_eq!(outer_pops.get(), 0);

    // 3. Pointer inside open non-modal bottom sheet must win (0 pops).
    let sheet_inner = find_by_test_id(&surface, "sheet-inner").expect("sheet inner");
    dispatch_leading_swipe(&mut surface, sheet_inner, 200_000);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert_eq!(inner_pops.get(), 0);
    assert_eq!(outer_pops.get(), 0);

    // 4. Pointer on the page ABOVE the non-modal sheet pops ONLY the top (inner) stack layer!
    let page_body = find_by_test_id(&surface, "page-body").expect("page body");
    dispatch_leading_swipe(&mut surface, page_body, 300_000);
    surface.commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert_eq!(inner_pops.get(), 1, "top stack layer pops above non-modal sheet");
    assert_eq!(outer_pops.get(), 0, "outer stack layer must NOT pop");

    // 5. Once horizontal scroller is back at scroll_x = 0, leading-edge swipe pops cleanly.
    surface.in_root_scope(|| {
        scroller_x_cell.get().expect("scroller signal").set(0.0);
    });
    surface.commit_to(FrameId(6), &mut backend).expect("frame 6");
    dispatch_leading_swipe(&mut surface, scroller_child, 400_000);
    surface.commit_to(FrameId(7), &mut backend).expect("frame 7");
    assert_eq!(inner_pops.get(), 2, "scroll_x == 0 yields back to edge-swipe");
    assert_eq!(outer_pops.get(), 0);

    // Also verify standalone EdgeSwipeBack CardStack peek strip mounted at rest.
    assert!(find_by_data_slot(&surface, "card-stack-peek").is_some());
}

fn dispatch_edge_swipe(
    surface: &mut ReactiveSurface,
    target: NodeId,
    base_ts: u64,
    start_x: f32,
    mid_x: f32,
    end_x: f32,
) {
    let mut ev = EventBatchBuf::new();
    ev.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(base_ts),
        event: InteractionEvent::PointerDown,
        x: start_x,
        y: 120.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(ev.as_validated());
    let mut mv = EventBatchBuf::new();
    mv.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(base_ts + 16_000),
        event: InteractionEvent::PointerMove,
        x: mid_x,
        y: 120.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(mv.as_validated());
    let mut up = EventBatchBuf::new();
    up.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: target,
        timestamp: TimestampUs(base_ts + 32_000),
        event: InteractionEvent::PointerUp,
        x: end_x,
        y: 120.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(up.as_validated());
}

#[test]
fn live_scroll_events_block_leading_edge_swipe_until_returned_to_edge_in_ltr_and_rtl() {
    for (rtl, scrolled_x, start_x, mid_x, end_x) in [
        (false, 96.0f32, 8.0f32, 200.0f32, 260.0f32),
        (true, -96.0f32, 382.0f32, 190.0f32, 130.0f32),
    ] {
        let pops = Rc::new(Cell::new(0u32));
        let pops_cb = Rc::clone(&pops);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let pops_cb = Rc::clone(&pops_cb);
            EdgeSwipeBack::new(true, move |()| pops_cb.set(pops_cb.get() + 1))
                .config(EdgeSwipeConfig::default().rtl(rtl).reduced_motion(true))
                .previous(Node::new().child(Text("Prev")))
                .child(
                    Node::new()
                        .test_id("live-h-scroller")
                        .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                        .child(Node::new().test_id("live-h-child").child(Text("Wide"))),
                )
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

        let mut layout_ev = EventBatchBuf::new();
        for nid in surface.store().live_nodes().collect::<Vec<_>>() {
            layout_ev.push_layout(LayoutEventInput {
                surface: SurfaceId::ROOT,
                node: nid,
                timestamp: TimestampUs(1),
                x: 0.0,
                y: 0.0,
                width: 390.0,
                height: 844.0,
            });
        }
        surface.dispatch_events(layout_ev.as_validated());

        let scroller = find_by_test_id(&surface, "live-h-scroller").expect("scroller");
        let child = find_by_test_id(&surface, "live-h-child").expect("child");

        // Host reports live horizontal scroll away from leading edge: back-swipe yields.
        let mut scroll_ev = EventBatchBuf::new();
        scroll_ev.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: scroller,
            timestamp: TimestampUs(5_000),
            x: scrolled_x,
            y: 0.0,
            content_width: 1200.0,
            content_height: 844.0,
        });
        surface.dispatch_events(scroll_ev.as_validated());

        dispatch_edge_swipe(&mut surface, child, 20_000, start_x, mid_x, end_x);
        surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
        assert_eq!(pops.get(), 0, "rtl={rtl}: live scrolled offset {scrolled_x} must block edge swipe");

        // Host reports scroll back at leading edge (0.0): back-swipe pops.
        let mut reset_ev = EventBatchBuf::new();
        reset_ev.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: scroller,
            timestamp: TimestampUs(80_000),
            x: 0.0,
            y: 0.0,
            content_width: 1200.0,
            content_height: 844.0,
        });
        surface.dispatch_events(reset_ev.as_validated());

        dispatch_edge_swipe(&mut surface, child, 100_000, start_x, mid_x, end_x);
        surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
        assert_eq!(pops.get(), 1, "rtl={rtl}: offset 0.0 must allow leading-edge back swipe");
    }
}
