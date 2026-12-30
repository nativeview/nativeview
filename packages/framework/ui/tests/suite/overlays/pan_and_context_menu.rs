//! End-to-end coverage for zero-cost `PanNodeExt::on_pan` (OS event-clock velocity,
//! pointer-id isolation, capture-loss cancel, norm forwarding) and unified `ContextMenu`
//! (native `nv.context_menu` table + `ContextMenuSpec` + `ContextMenuEvent` delivery via
//! `PresentationPolicy` AND anchored top-layer `OverlayLayer::Menu` custom fallback with roving
//! focus, selection, and Escape / close-request dismissal).

use crate::common;

use std::cell::RefCell;
use std::rc::Rc;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    read_context_menu_spec, ContextMenu as ContextMenuTable, ContextMenuElementRef,
    ContextMenuEventBufExt,
};
use nativeview_primitives::{PresentationPolicy, PresentationPolicyProvider};
use nativeview_reactive::LocalSignal;
use nativeview_ui::{
    ContextMenu, MenuItem, PanEvent, PanNodeExt, PanPhase, Theme, ThemeProvider, Viewport,
};
use nativeview_interop::traits::{RealizedTables, TraitOverrides};
use nativeview_store::NvTable;
use nativeview_view::{AnyView, Node, Text, TraitScope};

#[test]
fn on_pan_tracks_deltas_excursion_event_clock_velocity_and_pointer_isolation() {
    let log: Rc<RefCell<Vec<PanEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let log_cb = Rc::clone(&log);

    let mut h = UiHarness::new(move || {
        let log_cb = Rc::clone(&log_cb);
        Node::new()
            .test_id("pad")
            .on_pan(move |ev| log_cb.borrow_mut().push(ev))
    });
    let pad = h.find("pad");

    let mut batch = EventBatchBuf::with_capacity(8, 0);
    // Secondary button (button 2) must be ignored.
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(10_000), event: InteractionEvent::PointerDown, x: 10.0, y: 20.0, pointer_id: 1, buttons: 4, pointer_type: 0, primary: true, flags: EventFlags::EMPTY.with_pointer_button(2), norm: None });
    // Primary button down (pointer 1) at t = 100ms, (10, 20), norm (0.1, 0.2).
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(100_000), event: InteractionEvent::PointerDown, x: 10.0, y: 20.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::CAPTURE, norm: Some((0.1, 0.2)) });
    // Secondary pointer (id 2) primary PointerDown AND Move must be ignored while pointer 1 owns the pan.
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(103_000), event: InteractionEvent::PointerDown, x: 777.0, y: 777.0, pointer_id: 2, buttons: 1, pointer_type: 0, primary: false, flags: EventFlags::CAPTURE, norm: None });
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(105_000), event: InteractionEvent::PointerMove, x: 999.0, y: 999.0, pointer_id: 2, buttons: 1, pointer_type: 0, primary: false, flags: EventFlags::CAPTURE, norm: None });
    // Pointer 1 moves +40px X, +80px Y over 40ms -> ~1000 px/s X, ~2000 px/s Y.
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(120_000), event: InteractionEvent::PointerMove, x: 30.0, y: 60.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::CAPTURE, norm: Some((0.3, 0.6)) });
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(140_000), event: InteractionEvent::PointerMove, x: 50.0, y: 100.0, pointer_id: 1, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::CAPTURE, norm: Some((0.5, 1.0)) });
    // Pointer 1 up at t = 140ms.
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(140_000), event: InteractionEvent::PointerUp, x: 50.0, y: 100.0, pointer_id: 1, buttons: 0, pointer_type: 0, primary: true, flags: EventFlags::CAPTURE, norm: Some((0.5, 1.0)) });
    h.dispatch(&batch);

    let events = log.borrow();
    assert_eq!(events.len(), 4, "expected Start + 2 Moves + End: {events:?}");
    assert_eq!(events[0].phase, PanPhase::Start);
    assert_eq!((events[0].norm_x, events[0].norm_y), (Some(0.1), Some(0.2)));
    assert_eq!(events[1].phase, PanPhase::Move);
    assert_eq!((events[1].dx, events[1].dy), (20.0, 40.0));
    assert_eq!(events[2].phase, PanPhase::Move);
    assert_eq!((events[2].total_dx, events[2].total_dy), (40.0, 80.0));
    assert_eq!(events[3].phase, PanPhase::End);
    assert_eq!((events[3].max_abs_dx, events[3].max_abs_dy), (40.0, 80.0));
    assert!(events[3].vx > 500.0, "expected positive horizontal velocity, got {}", events[3].vx);
    assert!(events[3].vy > 1000.0, "expected positive vertical velocity, got {}", events[3].vy);
    drop(events);

    // LostPointerCapture cancels an active pan cleanly with zero velocity.
    log.borrow_mut().clear();
    batch.clear();
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(200_000), event: InteractionEvent::PointerDown, x: 10.0, y: 10.0, pointer_id: 3, buttons: 1, pointer_type: 0, primary: true, flags: EventFlags::CAPTURE, norm: None });
    batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: pad, timestamp: TimestampUs(210_000), event: InteractionEvent::LostPointerCapture, x: 10.0, y: 10.0, pointer_id: 3, buttons: 0, pointer_type: 0, primary: true, flags: EventFlags::EMPTY, norm: None });
    h.dispatch(&batch);
    let events = log.borrow();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].phase, PanPhase::Cancel);
    assert_eq!((events[1].vx, events[1].vy), (0.0, 0.0));
}

/// Content that people click and scroll: a pan begins once the pointer moved, and only where it may.
#[test]
fn on_pan_in_scroller_leaves_clicks_and_scrolling_alone() {
    let log: Rc<RefCell<Vec<PanEvent>>> = Rc::default();
    let asked: Rc<RefCell<Vec<bool>>> = Rc::default();
    let (panned, starts) = (Rc::clone(&log), Rc::clone(&asked));
    let losses = Rc::new(std::cell::Cell::new(0));
    let lost = Rc::clone(&losses);
    let mut h = UiHarness::new(move || {
        let (panned, starts) = (Rc::clone(&panned), Rc::clone(&starts));
        let may_start = move |is_finger: bool| {
            starts.borrow_mut().push(is_finger);
            !is_finger
        };
        let lost = Rc::clone(&lost);
        let pad = Node::new()
            .test_id("pad")
            .on_pan_in_scroller(may_start, move |pan| panned.borrow_mut().push(pan))
            .child(Node::new().test_id("item"));
        // What is around the node hears of every loss.
        Node::new().on_pointer(InteractionEvent::LostPointerCapture, move |_| lost.set(lost.get() + 1)).child(pad)
    });
    let (pad, item) = (h.find("pad"), h.find("item"));
    let mut time = 10_000;
    let mut send = |node, event, (x, y): (f32, f32), pointer_type, flags, norm| {
        time += 10_000;
        let mut batch = EventBatchBuf::new();
        let buttons = u16::from(event != InteractionEvent::PointerUp);
        let input = nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(time), event, x, y);
        batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons, pointer_type, flags, norm, ..input });
        h.dispatch(&batch);
    };
    let phases = || log.borrow_mut().drain(..).map(|pan| pan.phase).collect::<Vec<_>>();
    use InteractionEvent::{LostPointerCapture, PointerCancel, PointerDown, PointerMove, PointerUp};
    let (free, held) = (EventFlags::EMPTY, EventFlags::CAPTURE);

    // A click with an unsteady hand.
    send(item, PointerDown, (10.0, 10.0), 0, free, None);
    send(item, PointerMove, (12.0, 11.0), 0, free, None);
    send(item, PointerUp, (12.0, 11.0), 0, free, None);
    assert_eq!(phases(), []);

    // A pan starts where the pointer went down. The place within the item is none within the node, also where the host
    // keeps a pen at the item.
    for (pointer, kept) in [(0, free), (nativeview_abi::NV_POINTER_TYPE_PEN, held)] {
        send(item, PointerDown, (10.0, 10.0), pointer, kept, None);
        send(item, PointerMove, (16.0, 10.0), pointer, kept, Some((0.9, 0.9)));
        {
            let events = log.borrow();
            assert_eq!((events[0].phase, events[0].x), (PanPhase::Start, 10.0));
            assert_eq!((events[1].phase, events[1].x, events[1].total_dx), (PanPhase::Move, 16.0, 6.0));
            assert_eq!(events[1].norm_x, None, "{pointer}");
        }
        // The item loses a pen to the node that it is in. The pan goes on.
        send(item, LostPointerCapture, (16.0, 10.0), pointer, free, None);
        send(pad, PointerMove, (40.0, 10.0), pointer, held, Some((0.4, 0.1)));
        assert_eq!(log.borrow().last().and_then(|pan| pan.norm_x), Some(0.4));
        send(pad, PointerUp, (40.0, 10.0), pointer, held, None);
        assert_eq!(phases(), [PanPhase::Start, PanPhase::Move, PanPhase::Move, PanPhase::End]);
    }

    // Somebody else takes the pointer from the node itself.
    send(item, PointerDown, (10.0, 10.0), 0, free, None);
    send(item, PointerMove, (16.0, 10.0), 0, free, None);
    send(pad, LostPointerCapture, (16.0, 10.0), 0, free, None);
    assert_eq!(phases(), [PanPhase::Start, PanPhase::Move, PanPhase::Cancel]);
    assert_eq!(losses.get(), 3);

    // Lost before it began, nobody hears of it, and the next one begins from its own place.
    send(item, PointerDown, (10.0, 10.0), 0, free, None);
    send(item, PointerCancel, (10.0, 10.0), 0, free, None);
    send(item, PointerMove, (90.0, 90.0), 0, free, None);
    assert_eq!(phases(), []);

    // A finger scrolls.
    send(item, PointerDown, (10.0, 10.0), nativeview_abi::NV_POINTER_TYPE_TOUCH, free, None);
    send(item, PointerMove, (10.0, 90.0), nativeview_abi::NV_POINTER_TYPE_TOUCH, free, None);
    assert_eq!(phases(), []);
    assert_eq!(*asked.borrow(), [false, false, false, false, false, true]);
}

#[test]
fn context_menu_uses_nv_context_menu_table_in_native_mode_and_delivers_action_and_lifecycle_events() {
    let selected_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let open_log: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));

    let selected_cb = Rc::clone(&selected_log);
    let open_cb = Rc::clone(&open_log);
    let items = vec![
        MenuItem::new("copy", "Copy"),
        MenuItem::new("paste", "Paste").disabled(true),
        MenuItem::new("delete", "Delete").destructive(true),
    ];

    let mut h = UiHarness::new(move || {
        let selected_cb = Rc::clone(&selected_cb);
        let open_cb = Rc::clone(&open_cb);
        // The host declares its `nv.context_menu` presenter.
        let presenter = RealizedTables::from_keys([ContextMenuTable::DESC.key.0]);
        TraitScope::new(
            TraitOverrides::new().with::<RealizedTables>(presenter),
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(
                    PresentationPolicyProvider::builder()
                        .policy(PresentationPolicy::NATIVE)
                        .children(AnyView::new(
                            ContextMenu::builder()
                                .test_id("ctx")
                                .items(items.clone())
                                .on_select(move |id: String| selected_cb.borrow_mut().push(id))
                                .on_open_change(move |open: bool| open_cb.borrow_mut().push(open))
                                .children(AnyView::new(
                                    Node::new().test_id("target").child(Text("Right click me")),
                                ))
                                .build(),
                        ))
                        .build(),
                )
                .build(),
        )
    });

    let trigger = h.find("ctx-trigger");
    let row = h
        .surface
        .store()
        .try_row::<ContextMenuTable>(trigger)
        .expect("nv.context_menu row must attach in Native presentation mode");
    let spec = read_context_menu_spec(h.surface.store(), row.spec()).expect("ContextMenuSpec");
    let entries: Vec<_> = spec.items().iter().collect();
    assert_eq!(entries.len(), 3);
    match entries[0] {
        ContextMenuElementRef::Action {
            id,
            title,
            attributes,
            ..
        } => {
            assert_eq!(id, 1);
            assert_eq!(title, "Copy");
            assert!(!attributes.is_disabled());
        }
        other => panic!("expected Action, got {other:?}"),
    }
    match entries[1] {
        ContextMenuElementRef::Action {
            id,
            title,
            attributes,
            ..
        } => {
            assert_eq!(id, 2);
            assert_eq!(title, "Paste");
            assert!(attributes.is_disabled());
        }
        other => panic!("expected Action, got {other:?}"),
    }
    match entries[2] {
        ContextMenuElementRef::Action {
            id,
            title,
            attributes,
            ..
        } => {
            assert_eq!(id, 3);
            assert_eq!(title, "Delete");
            assert!(attributes.is_destructive());
        }
        other => panic!("expected Action, got {other:?}"),
    }

    // Native open event updates open_log and keeps custom popover unmounted.
    let mut batch = EventBatchBuf::with_capacity(4, 0);
    batch.push_context_menu_will_open(SurfaceId::ROOT, trigger, TimestampUs(42_000));
    batch.push_context_menu_did_open(SurfaceId::ROOT, trigger, TimestampUs(42_100));
    h.dispatch(&batch);

    assert_eq!(*open_log.borrow(), vec![true], "on_open_change(true) must fire on DidOpen");
    assert!(
        h.maybe_find("ctx-menu").is_none(),
        "custom fallback popover must stay closed in Native mode"
    );

    // Disabled item (1-based id 2) is ignored; enabled destructive item (id 3 = "delete") fires on_select.
    batch.clear();
    batch.push_context_menu_action(SurfaceId::ROOT, trigger, TimestampUs(43_000), 2);
    batch.push_context_menu_action(SurfaceId::ROOT, trigger, TimestampUs(43_100), 3);
    batch.push_context_menu_will_close(SurfaceId::ROOT, trigger, TimestampUs(43_200));
    batch.push_context_menu_did_close(SurfaceId::ROOT, trigger, TimestampUs(43_300));
    h.dispatch(&batch);

    assert_eq!(*selected_log.borrow(), vec!["delete".to_string()]);
    assert_eq!(*open_log.borrow(), vec![true, false]);
}

#[test]
fn context_menu_falls_back_to_anchored_popover_menu_without_native_backend() {
    let mut h = UiHarness::new(|| {
        let selected = LocalSignal::new(String::from("none"));
        let items = vec![
            MenuItem::new("rename", "Rename"),
            MenuItem::new("disabled_op", "Locked").disabled(true),
            MenuItem::new("delete", "Delete").destructive(true),
        ];
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children((
                Text(move || selected.get()).test_id("picked"),
                ContextMenu::builder()
                    .test_id("fb")
                    .items(items)
                    .viewport(Viewport::new(800.0, 600.0))
                    .on_select(move |id: String| selected.set(id))
                    .children(AnyView::new(Node::new().test_id("fb-body").child(Text("Body"))))
                    .build(),
            ))
            .build()
    });

    assert!(h.maybe_find("fb-menu").is_none());
    let trigger = h.find("fb-trigger");
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(50_000), 150.0, 90.0);
    h.dispatch(&batch);

    let menu = h.find("fb-menu");
    assert_eq!(h.raw_str(menu, "accessibilityRole"), Some("menu"));
    assert_eq!(h.raw_str(h.find("fb-item-rename"), "accessibilityRole"), Some("menuitem"));

    // Opens without a highlight, so Enter picks nothing yet.
    h.keydown("fb-menu", "Enter", false);
    assert_eq!(h.text_of("picked"), "none");
    // The first ArrowDown highlights "rename", the next skips the disabled item to "delete".
    h.keydown("fb-menu", "ArrowDown", false);
    h.keydown("fb-menu", "ArrowDown", false);
    h.keydown("fb-menu", "Enter", false);
    assert_eq!(h.text_of("picked"), "delete");
    assert!(h.maybe_find("fb-menu").is_none(), "menu closes after selection");

    // Reopen and dismiss via runtime close request (`close` custom event).
    h.dispatch(&batch);
    assert!(h.maybe_find("fb-menu").is_some());
    h.custom("fb-menu", "close", false);
    assert!(h.maybe_find("fb-menu").is_none());
}
