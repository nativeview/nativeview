//! End-to-end coverage for Slice 3: zero-cost `PanNodeExt::on_pan` (OS event-clock velocity,
//! pointer-id isolation, capture-loss cancel, norm forwarding) and `ContextMenu` (native
//! `desktop-menu` `show_context_menu` path + anchored top-layer popover fallback with roving
//! focus, selection, and Escape close-request dismissal).

use crate::common;

use std::cell::RefCell;
use std::rc::Rc;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_reactive::LocalSignal;
use nativeview_ui::{
    menu_item_id_from_native, provide_native_context_menu_provider, ContextMenu, MenuItem,
    NativeContextMenuCallbacks, NativeContextMenuDispatcher, NativeContextMenuProvider,
    NativeContextMenuRequest, PanEvent, PanNodeExt, PanPhase, Theme, ThemeProvider, Viewport,
};
use nativeview_view::{AnyView, Node, Text};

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

struct TestNativeMenuProvider {
    requests: Rc<RefCell<Vec<NativeContextMenuRequest>>>,
    dispatcher: Rc<NativeContextMenuDispatcher>,
    accept: bool,
}

impl NativeContextMenuProvider for TestNativeMenuProvider {
    fn show_context_menu(
        &self,
        request: NativeContextMenuRequest,
        callbacks: NativeContextMenuCallbacks,
    ) -> bool {
        if !self.accept {
            return false;
        }
        self.dispatcher.register_pending(&request, callbacks);
        self.requests.borrow_mut().push(request);
        true
    }
}

#[test]
fn context_menu_uses_native_provider_and_delivers_action_and_closed_events() {
    let requests: Rc<RefCell<Vec<NativeContextMenuRequest>>> = Rc::new(RefCell::new(Vec::new()));
    let dispatcher = Rc::new(NativeContextMenuDispatcher::new());
    let selected_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let open_log: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));

    let requests_cb = Rc::clone(&requests);
    let dispatcher_cb = Rc::clone(&dispatcher);
    let selected_cb = Rc::clone(&selected_log);
    let open_cb = Rc::clone(&open_log);
    let items = vec![
        MenuItem::new("copy", "Copy"),
        MenuItem::new("paste", "Paste").disabled(true),
        MenuItem::new("delete", "Delete").destructive(true),
    ];
    let items_check = items.clone();

    let mut h = UiHarness::new(move || {
        provide_native_context_menu_provider(TestNativeMenuProvider {
            requests: Rc::clone(&requests_cb),
            dispatcher: Rc::clone(&dispatcher_cb),
            accept: true,
        });
        let selected_cb = Rc::clone(&selected_cb);
        let open_cb = Rc::clone(&open_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(
                ContextMenu::builder()
                    .test_id("ctx")
                    .items(items.clone())
                    .on_select(move |id: String| selected_cb.borrow_mut().push(id))
                    .on_open_change(move |open: bool| open_cb.borrow_mut().push(open))
                    .children(AnyView::new(Node::new().test_id("target").child(Text("Right click me"))))
                    .build(),
            )
            .build()
    });

    let trigger = h.find("ctx-trigger");
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(42_000), 120.0, 84.0);
    h.dispatch(&batch);

    let reqs = requests.borrow();
    assert_eq!(reqs.len(), 1, "native show_context_menu must be called once");
    assert_eq!((reqs[0].x, reqs[0].y), (120.0, 84.0));
    assert_eq!(reqs[0].items.len(), 3);
    assert!(!reqs[0].items[0].disabled);
    assert!(reqs[0].items[1].disabled);
    assert_eq!(menu_item_id_from_native(&items_check, 1), Some("copy"));
    assert_eq!(menu_item_id_from_native(&items_check, 3), Some("delete"));
    let req_id = reqs[0].request_id;
    let surface_id = reqs[0].surface_id;
    drop(reqs);

    assert_eq!(*open_log.borrow(), vec![true], "on_open_change(true) must fire on open");
    assert!(
        h.maybe_find("ctx-menu").is_none(),
        "fallback popover must stay closed when native provider handled the request"
    );

    // Wrong surface and disabled item (1-based id 2) must be ignored.
    assert!(!dispatcher.dispatch_menu_action(surface_id.wrapping_add(1), 1));
    assert!(!dispatcher.dispatch_menu_action(surface_id, 2));
    assert!(selected_log.borrow().is_empty());

    // Simulate MenuAction for 1-based item 3 ("delete") outside reactive runtime -> drained on poll_work.
    assert!(dispatcher.dispatch_menu_action(surface_id, 3));
    let waker = std::task::Waker::noop();
    let _ = h.surface.poll_work(waker);
    assert_eq!(*selected_log.borrow(), vec!["delete".to_string()]);

    // Mismatched ContextMenuClosed request_id is ignored; matching id fires on_open_change(false) once.
    assert!(!dispatcher.dispatch_context_menu_closed(req_id + 999));
    let _ = h.surface.poll_work(waker);
    assert_eq!(*open_log.borrow(), vec![true]);
    assert!(dispatcher.dispatch_context_menu_closed(req_id));
    assert!(!dispatcher.dispatch_context_menu_closed(req_id));
    let _ = h.surface.poll_work(waker);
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

    // ArrowDown skips the disabled item and selects "delete" on Enter.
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
