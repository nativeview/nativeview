//! Deliverables 5 & 6 TDD tests: 3-column `NavigationSplitView` + trailing `.inspector`,
//! declarative `ScreenChrome` / `.searchable` / derived back-button title + back-history menu,
//! and perceived-speed `LinkActivation::{OnClick, OnPointerDown}` + `PrefetchStrategy::OnPress`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TableEventInput, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
    NV_TABLE_INTERACTION,
};
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_reactive::{FlatStr, Signal};
use nativeview_router::prelude::*;
use nativeview_tables::tables::{Accessibility, AriaRole, Direction, FlexDirection, Layout};
use nativeview_tables::TestIdExt;
use nativeview_view::{IntoAnyView, LazyChildren, Node, ReactiveSurface, Text, TraitScope};

const SID: SurfaceId = SurfaceId::new(83, 0);

fn push_press_with_flags(
    evs: &mut EventBatchBuf,
    node: nativeview_store::NodeId,
    timestamp: TimestampUs,
    flags: EventFlags,
) {
    evs.push_event(
        TableEventInput {
            table: NV_TABLE_INTERACTION,
            surface: SID,
            node,
            timestamp,
            flags,
            payload: [20f32.to_bits(), 20f32.to_bits(), 1, 0, 0, 0],
        },
        InteractionEvent::Press,
        &[],
    );
}

define_routes! {
    enum ChromeLinkRoute {
        #[route("/", title = "Inbox")]
        Inbox,
        #[route("/folder/:id", title = "Folder")]
        Folder { id: u64 },
        #[route("/item/:id", title = "Item")]
        Item { id: u64 },
    }
}

#[test]
fn three_column_navigation_split_view_geometry_resize_collapse_overlay_and_inspector() {
    let widths = SplitColumnWidths::default();
    let bp = SplitBreakpoints::default();

    // 1. Desktop Expanded (1440dp): 3 columns + docked trailing inspector.
    let g_all = compute_split_geometry(
        1440.0, true, true, SplitColumnVisibility::All, SplitLayoutStyle::Balanced,
        widths, bp, 260.0, 320.0, true, 280.0, false, SplitColumn::Detail, false,
    );
    assert_eq!(g_all.size_class, SplitSizeClass::Expanded);
    assert_eq!(g_all.sidebar_width, 260.0);
    assert_eq!(g_all.content_width, 320.0);
    assert_eq!(g_all.inspector_width, 280.0);
    assert!(!g_all.inspector_is_overlay);
    assert_eq!(g_all.detail_width, 1440.0 - 260.0 - 320.0 - 280.0);

    // ProminentDetail gives detail more room than Balanced.
    let g_prom = compute_split_geometry(
        1440.0, true, false, SplitColumnVisibility::All, SplitLayoutStyle::ProminentDetail,
        widths, bp, 260.0, 320.0, false, 280.0, false, SplitColumn::Detail, false,
    );
    let g_bal = compute_split_geometry(
        1440.0, true, false, SplitColumnVisibility::All, SplitLayoutStyle::Balanced,
        widths, bp, 260.0, 320.0, false, 280.0, false, SplitColumn::Detail, false,
    );
    assert!(g_prom.detail_width > g_bal.detail_width);

    // DoubleColumn hides sidebar; DetailOnly hides both sidebar & content.
    let g_double = compute_split_geometry(
        1440.0, true, false, SplitColumnVisibility::DoubleColumn, SplitLayoutStyle::Balanced,
        widths, bp, 260.0, 320.0, false, 280.0, false, SplitColumn::Detail, false,
    );
    assert_eq!(g_double.sidebar_width, 0.0);
    assert_eq!(g_double.content_width, 320.0);
    let g_detail = compute_split_geometry(
        1440.0, true, false, SplitColumnVisibility::DetailOnly, SplitLayoutStyle::Balanced,
        widths, bp, 260.0, 320.0, false, 280.0, false, SplitColumn::Detail, false,
    );
    assert_eq!(g_detail.sidebar_width, 0.0);
    assert_eq!(g_detail.content_width, 0.0);
    assert_eq!(g_detail.detail_width, 1440.0);

    // 2. Tablet Regular (840dp): content + detail side-by-side, sidebar & inspector slide-over.
    let g_tab = compute_split_geometry(
        840.0, true, true, SplitColumnVisibility::All, SplitLayoutStyle::Balanced,
        widths, bp, 260.0, 320.0, true, 280.0, true, SplitColumn::Detail, true,
    );
    assert_eq!(g_tab.size_class, SplitSizeClass::Regular);
    assert_eq!(g_tab.sidebar_width, 0.0);
    assert!(g_tab.sidebar_is_overlay);
    assert_eq!(g_tab.content_width, 320.0);
    assert_eq!(g_tab.detail_width, 520.0);
    assert!(g_tab.inspector_is_overlay);
    assert!(g_tab.rtl);

    // 3. Phone Compact (390dp): single-column stack collapse + modal inspector overlay.
    let g_phone = compute_split_geometry(
        390.0, true, true, SplitColumnVisibility::All, SplitLayoutStyle::Balanced,
        widths, bp, 260.0, 320.0, true, 280.0, false, SplitColumn::Content, false,
    );
    assert_eq!(g_phone.size_class, SplitSizeClass::Compact);
    assert_eq!(g_phone.sidebar_width, 0.0);
    assert_eq!(g_phone.content_width, 390.0);
    assert_eq!(g_phone.detail_width, 0.0);
    assert!(g_phone.inspector_is_overlay);

    // 4. Mounted NavigationSplitView: interactive divider resize, ARIA landmarks, and Back bubbling.
    let ctrl_slot = Rc::new(Cell::new(None));
    let bubble_slot: Rc<RefCell<Option<BubbleNavigator>>> = Rc::new(RefCell::new(None));
    let cc = Rc::clone(&ctrl_slot);
    let bc = Rc::clone(&bubble_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let cc = Rc::clone(&cc);
        let bc = Rc::clone(&bc);
        NavigationSplitView::three_column(
            Text("Sidebar"),
            Text("Content"),
            LazyChildren::new(move || {
                cc.set(Some(use_split_view()));
                *bc.borrow_mut() = Some(use_navigation_bubbling());
                Text("Detail")
            }),
        )
        .inspector(Text("Inspector"))
        .inspector_open(true)
        .test_id("split-root")
    });
    surface.reconcile(FrameId(1));

    // The order of the columns comes from the direction of the language.
    let columns = |language: &'static str| {
        let mut s = ReactiveSurface::new(SID, move || {
            let columns = NavigationSplitView::three_column(Text("Sidebar"), Text("Content"), LazyChildren::new(|| Text("Detail")));
            let traits = TraitOverrides::new().with::<Locale>(Locale::new(language));
            TraitScope::new(traits, columns.test_id("columns").into_any_view())
        });
        s.reconcile(FrameId(1));
        let node = s.store().find_by_test_id("columns").unwrap();
        let row = s.store().row::<Layout>(node);
        (row.direction(), row.flex_direction())
    };
    assert_eq!(columns("en"), (Direction::Ltr, FlexDirection::Row));
    assert_eq!(columns("ar"), (Direction::Rtl, FlexDirection::Row));

    let ctrl = ctrl_slot.get().unwrap();
    let bubble = bubble_slot.borrow().clone().unwrap();

    // ARIA landmarks verified.
    let sb = surface.store().find_by_test_id("nv-split-sidebar").unwrap();
    let det = surface.store().find_by_test_id("nv-split-detail").unwrap();
    let ins = surface.store().find_by_test_id("nv-split-inspector").unwrap();
    assert_eq!(surface.store().try_row::<Accessibility>(sb).unwrap().role(), Some(AriaRole::Navigation));
    assert_eq!(surface.store().try_row::<Accessibility>(det).unwrap().role(), Some(AriaRole::Main));
    assert_eq!(surface.store().try_row::<Accessibility>(ins).unwrap().role(), Some(AriaRole::Complementary));

    // Interactive sidebar divider drag clamps within [sidebar_min=200, sidebar_max=360].
    let handle = surface.store().find_by_test_id("nv-split-sidebar-handle").unwrap();
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, handle, TimestampUs(10), InteractionEvent::PointerDown, 260.0, 100.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, handle, TimestampUs(20), InteractionEvent::PointerMove, 900.0, 100.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, handle, TimestampUs(30), InteractionEvent::PointerUp, 900.0, 100.0)
    });
    surface.dispatch_events(drag.as_validated());
    assert_eq!(surface.run_in_runtime(|| ctrl.sidebar_width()), 360.0);

    // Compact mode Back bubbling: closes inspector -> pops Detail -> Content -> Sidebar -> Unhandled.
    surface.run_in_runtime(|| {
        ctrl.set_viewport_width(390.0);
        ctrl.select_compact_column(SplitColumn::Detail);
    });
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Handled);
    assert!(!surface.run_in_runtime(|| ctrl.inspector_open()));
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Handled);
    assert_eq!(surface.run_in_runtime(|| ctrl.active_compact_column()), SplitColumn::Content);
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Handled);
    assert_eq!(surface.run_in_runtime(|| ctrl.active_compact_column()), SplitColumn::Sidebar);
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Unhandled);
}

#[test]
fn declarative_screen_chrome_derived_back_history_searchable_and_no_leak_on_blur_unmount() {
    let nav_slot = Rc::new(Cell::new(None));
    let chrome_slot = Rc::new(Cell::new(None));
    let folder_title_sig = Rc::new(Cell::new(None));
    let toolbar_clicks = Rc::new(Cell::new(0u32));
    let search_submits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    let nc = Rc::clone(&nav_slot);
    let cc = Rc::clone(&chrome_slot);
    let ftc = Rc::clone(&folder_title_sig);
    let tbc = Rc::clone(&toolbar_clicks);
    let ssc = Rc::clone(&search_submits);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let cc = Rc::clone(&cc);
        let ftc = Rc::clone(&ftc);
        let tbc = Rc::clone(&tbc);
        let ssc = Rc::clone(&ssc);

        RouterProvider::new(ChromeLinkRoute::Inbox, move |route| match route {
            ChromeLinkRoute::Inbox => {
                use_screen_chrome_static(
                    ScreenChrome::new()
                        .title("All Mail")
                        .large_title(LargeTitleMode::Large)
                        .vibrancy(true),
                );
                Text("Inbox")
            }
            ChromeLinkRoute::Folder { id } => {
                let dyn_title: Signal<FlatStr> = Signal::new(format!("Folder #{id}"));
                ftc.set(Some(dyn_title));
                let query: Signal<FlatStr> = Signal::new(String::new());
                let scope_sig = Signal::new(0u32);
                let tb = Rc::clone(&tbc);
                let ss = Rc::clone(&ssc);
                use_screen_chrome(move || {
                    let tb2 = Rc::clone(&tb);
                    let ss2 = Rc::clone(&ss);
                    ScreenChrome::new()
                        .title(dyn_title.get())
                        .large_title(LargeTitleMode::Inline)
                        .transparent(true)
                        .leading_item(ToolbarItem::new("filter", "Filter"))
                        .trailing_item(
                            ToolbarItem::new("compose", "Compose")
                                .icon("square.and.pencil")
                                .on_press(move || tb2.set(tb2.get() + 1)),
                        )
                        .searchable(
                            SearchableConfig::new(query)
                                .placeholder("Search messages")
                                .scopes(
                                    vec![SearchScope::new("all", "All"), SearchScope::new("unread", "Unread")],
                                    Some(scope_sig),
                                )
                                .suggestions(vec![SearchSuggestion::new("s1", "Urgent", "is:urgent")])
                                .on_submit(move |q| ss2.borrow_mut().push(q.to_owned())),
                        )
                });
                Text(format!("Folder {id}"))
            }
            ChromeLinkRoute::Item { id } => {
                use_screen_chrome_static(ScreenChrome::new().title(format!("Message {id}")));
                Text(format!("Item {id}"))
            }
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
        .child(LazyChildren::new(move || {
            nc.set(Some(use_router::<ChromeLinkRoute>()));
            cc.set(Some(use_active_screen_chrome::<ChromeLinkRoute>()));
            Outlet::new()
        }))
    });
    surface.reconcile(FrameId(1));

    let nav = nav_slot.get().unwrap();
    let chrome = chrome_slot.get().unwrap();

    // At root Inbox: Large title, vibrancy, no back button.
    let c0 = surface.run_in_runtime(|| chrome.get());
    assert_eq!(c0.title, "All Mail");
    assert_eq!(c0.large_title, LargeTitleMode::Large);
    assert!(c0.vibrancy);
    assert_eq!(c0.back_button_title, None);
    assert!(c0.back_history.is_empty());

    // Push Folder(7): derived back title is "All Mail", toolbar & searchable active!
    surface.run_in_runtime(|| nav.push(ChromeLinkRoute::Folder { id: 7 }).unwrap());
    surface.reconcile(FrameId(2));
    let c1 = surface.run_in_runtime(|| chrome.get());
    assert_eq!(c1.title, "Folder #7");
    assert_eq!(c1.back_button_title.as_deref(), Some("All Mail"));
    assert_eq!(c1.leading_items.len(), 1);
    assert_eq!(c1.trailing_items.len(), 1);
    assert!(c1.transparent);
    c1.trailing_items[0].trigger();
    assert_eq!(toolbar_clicks.get(), 1);

    let search = c1.searchable.expect("Folder searchable");
    surface.run_in_runtime(|| {
        search.apply_suggestion(&search.suggestions[0]);
        search.submit();
    });
    assert_eq!(search_submits.borrow().as_slice(), &["is:urgent"]);

    // Dynamically rename Folder(7) -> "VIP Inbox", then push Item(42).
    surface.run_in_runtime(|| {
        folder_title_sig.get().unwrap().set_str("VIP Inbox");
    });
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| nav.push(ChromeLinkRoute::Item { id: 42 }).unwrap());
    surface.reconcile(FrameId(4));

    // Item(42) derives back_button_title="VIP Inbox" and back_history=[VIP Inbox, All Mail],
    // and MUST NOT inherit Folder(7)'s toolbar items or searchable bar!
    let c2 = surface.run_in_runtime(|| chrome.get());
    assert_eq!(c2.title, "Message 42");
    assert_eq!(c2.back_button_title.as_deref(), Some("VIP Inbox"));
    assert_eq!(c2.back_history.len(), 2);
    assert_eq!(c2.back_history[0].title, "VIP Inbox");
    assert_eq!(c2.back_history[0].steps_back, 1);
    assert_eq!(c2.back_history[1].title, "All Mail");
    assert_eq!(c2.back_history[1].steps_back, 2);
    assert!(c2.leading_items.is_empty(), "blurred Folder toolbar must not leak into Item");
    assert!(c2.trailing_items.is_empty());
    assert!(c2.searchable.is_none(), "blurred Folder searchable must not leak into Item");

    // Pop back to Folder -> Folder chrome restores cleanly.
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(5));
    let c3 = surface.run_in_runtime(|| chrome.get());
    assert_eq!(c3.title, "VIP Inbox");
    assert!(c3.searchable.is_some());
}

#[test]
fn link_perceived_speed_on_pointer_down_prefetch_on_press_drag_cancel_and_modifiers() {
    let nav_slot = Rc::new(Cell::new(None));
    let prefetched: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let nc = Rc::clone(&nav_slot);
    let pc = Rc::clone(&prefetched);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let pc = Rc::clone(&pc);
        RouterProvider::new(ChromeLinkRoute::Inbox, move |route| {
            nc.set(Some(use_router::<ChromeLinkRoute>()));
            Node::new()
                .child(Text(route.to_path()))
                .child(
                    Link::new(ChromeLinkRoute::Folder { id: 1 }, Text("Instant Link"))
                        .activation(LinkActivation::OnPointerDown)
                        .prefetch_strategy(PrefetchStrategy::OnPress)
                        .test_id("fast-link"),
                )
                .child(
                    Link::new(ChromeLinkRoute::Folder { id: 2 }, Text("Click Link"))
                        .activation(LinkActivation::OnClick)
                        .prefetch_strategy(PrefetchStrategy::OnPress)
                        .test_id("click-link"),
                )
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
        .on_prefetch(move |r| pc.borrow_mut().push(r.to_path()))
    });
    surface.reconcile(FrameId(1));

    let nav = nav_slot.get().unwrap();
    let fast_node = surface.store().find_by_test_id("fast-link").unwrap();
    let click_node = surface.store().find_by_test_id("click-link").unwrap();

    let mut layout = EventBatchBuf::new();
    for (n, y) in [(fast_node, 0.0), (click_node, 50.0)] {
        layout.push_layout(LayoutEventInput {
            surface: SID,
            node: n,
            timestamp: TimestampUs(1),
            x: 0.0,
            y,
            width: 120.0,
            height: 40.0,
        });
    }
    surface.dispatch_events(layout.as_validated());

    // 1. Secondary button & modifier clicks (Cmd/Ctrl/Shift/Alt) MUST NOT prefetch or navigate!
    for flags in [
        EventFlags::MOD_META,
        EventFlags::MOD_CTRL,
        EventFlags::MOD_SHIFT,
        EventFlags::MOD_ALT,
        EventFlags::EMPTY.with_pointer_button(1),
        EventFlags::EMPTY.with_pointer_button(2),
    ] {
        let mut evs = EventBatchBuf::new();
        evs.push_pointer(PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags,
            ..PointerEventInput::at(SID, fast_node, TimestampUs(10), InteractionEvent::PointerDown, 20.0, 20.0)
        });
        push_press_with_flags(&mut evs, fast_node, TimestampUs(11), flags);
        surface.dispatch_events(evs.as_validated());
    }
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), ChromeLinkRoute::Inbox);
    assert!(prefetched.borrow().is_empty(), "modified/secondary clicks must not prefetch");

    // 2. Touch OnPointerDown: starts prefetch + offscreen preload immediately, cancels cleanly on
    //    drag-off (> 10dp / outside bounds) and PointerCancel!
    let mut drag_off = EventBatchBuf::new();
    drag_off.push_pointer(PointerEventInput {
        pointer_id: 2,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(20), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    drag_off.push_pointer(PointerEventInput {
        pointer_id: 2,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(25), InteractionEvent::PointerMove, 20.0, 60.0)
    });
    drag_off.push_pointer(PointerEventInput {
        pointer_id: 2,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(30), InteractionEvent::PointerUp, 20.0, 60.0)
    });
    surface.dispatch_events(drag_off.as_validated());
    assert_eq!(prefetched.borrow().as_slice(), &["/folder/1"]);
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        ChromeLinkRoute::Inbox,
        "drag-off must cancel navigation cleanly"
    );

    let mut cancelled = EventBatchBuf::new();
    cancelled.push_pointer(PointerEventInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(40), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    cancelled.push_pointer(PointerEventInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(45), InteractionEvent::PointerCancel, 20.0, 20.0)
    });
    push_press_with_flags(&mut cancelled, fast_node, TimestampUs(46), EventFlags::EMPTY);
    surface.dispatch_events(cancelled.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        ChromeLinkRoute::Inbox,
        "PointerCancel must cancel navigation cleanly"
    );

    // 3. Mouse primary unmodified OnPointerDown navigates immediately on PointerDown and
    //    suppresses trailing Press (no double push)!
    let mut mouse_down = EventBatchBuf::new();
    mouse_down.push_pointer(PointerEventInput {
        pointer_id: 4,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(50), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    surface.dispatch_events(mouse_down.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), ChromeLinkRoute::Folder { id: 1 });
    assert_eq!(surface.run_in_runtime(|| nav.depth()), 2);

    // Trailing Press on same node is suppressed (no duplicate navigation).
    let mut trailing_press = EventBatchBuf::new();
    push_press_with_flags(&mut trailing_press, fast_node, TimestampUs(55), EventFlags::EMPTY);
    surface.dispatch_events(trailing_press.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.depth()), 2);

    // Mouse OnPointerDown followed by PointerLeave clears suppress_next_press so a subsequent
    // keyboard/synthetic Press still activates the link!
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(2));
    let mut down_leave = EventBatchBuf::new();
    down_leave.push_pointer(PointerEventInput {
        pointer_id: 9,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(56), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    down_leave.push_pointer(PointerEventInput {
        pointer_id: 9,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, fast_node, TimestampUs(57), InteractionEvent::PointerLeave, 200.0, 200.0)
    });
    surface.dispatch_events(down_leave.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), ChromeLinkRoute::Folder { id: 1 });
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(3));
    let mut next_press = EventBatchBuf::new();
    next_press.push_press(SID, fast_node, TimestampUs(58), 20.0, 20.0);
    surface.dispatch_events(next_press.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        ChromeLinkRoute::Folder { id: 1 },
        "PointerLeave after mouse PointerDown must not leave suppress_next_press stuck"
    );

    // 4. PrefetchStrategy::OnPress + LinkActivation::OnClick: PointerEnter does NOT prefetch,
    //    PointerDown prefetches, Press navigates!
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(4));
    prefetched.borrow_mut().clear();

    let mut hover = EventBatchBuf::new();
    hover.push_pointer(PointerEventInput {
        pointer_id: 5,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, click_node, TimestampUs(60), InteractionEvent::PointerEnter, 20.0, 70.0)
    });
    surface.dispatch_events(hover.as_validated());
    assert!(prefetched.borrow().is_empty(), "PrefetchStrategy::OnPress must not prefetch on hover");

    let mut press = EventBatchBuf::new();
    press.push_pointer(PointerEventInput {
        pointer_id: 5,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, click_node, TimestampUs(70), InteractionEvent::PointerDown, 20.0, 70.0)
    });
    surface.dispatch_events(press.as_validated());
    assert_eq!(prefetched.borrow().as_slice(), &["/folder/2"]);
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), ChromeLinkRoute::Inbox);

    let mut click = EventBatchBuf::new();
    click.push_press(SID, click_node, TimestampUs(75), 20.0, 70.0);
    surface.dispatch_events(click.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), ChromeLinkRoute::Folder { id: 2 });
}
