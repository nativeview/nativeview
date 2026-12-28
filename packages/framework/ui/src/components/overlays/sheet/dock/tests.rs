use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NV_POINTER_TYPE_TOUCH, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{KeyboardInsetFlags, KeyboardInsets};
use nativeview_reactive::{LocalSignal, Signal, StoredValue};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{CursorKind, DebugId, Interaction};
use nativeview_view::{ReactiveSurface, TraitValueScope, view};

use super::super::{Sheet, SheetDetent, SheetDock, SheetEdge, use_sheet_dock};
use crate::components::layout::keyboard::avoiding::use_keyboard_insets;
use crate::theme::{Theme, ThemeProvider};

#[test]
fn docked_sheet_close_event_docks_and_returns_focus_to_dock_id() {
    let docked_count = Rc::new(Cell::new(0u32));
    let closed_count = Rc::new(Cell::new(0u32));
    let last_focus = Rc::new(RefCell::new(Option::<String>::None));
    let d_cnt = Rc::clone(&docked_count);
    let c_cnt = Rc::clone(&closed_count);
    let l_foc = Rc::clone(&last_focus);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = Signal::new(true);
        let dock = use_sheet_dock("close-docks-draft");
        let d_cnt = Rc::clone(&d_cnt);
        let c_cnt = Rc::clone(&c_cnt);
        let l_foc = Rc::clone(&l_foc);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                SheetDock(
                    id: "ks-test-dock-pill",
                    dock: dock,
                    floating: true,
                    test_id: "close-docks-pill",
                    on_press: move |()| open.set(true),
                ) {
                    Text("Draft")
                }
                Sheet(
                    open: open,
                    edge: SheetEdge::Bottom,
                    dock: dock,
                    detents: vec![SheetDetent::Full],
                    viewport_extent: 800.0,
                    test_id: "close-docks-sheet",
                    previous_focus: move || {
                        if dock.is_docked() {
                            Some("ks-test-dock-pill")
                        } else {
                            Some("ks-test-open-btn")
                        }
                    },
                    on_open_change: move |next: bool| open.set(next),
                    on_dock: move |()| {
                        d_cnt.set(d_cnt.get() + 1);
                        open.set(false);
                    },
                    on_close: move |()| {
                        c_cnt.set(c_cnt.get() + 1);
                        open.set(false);
                    },
                    on_focus_change: move |fid: Option<String>| *l_foc.borrow_mut() = fid,
                ) {
                    Text("Body")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    let pill_id = surface
        .store()
        .find_by_test_id("close-docks-pill")
        .expect("dock mounted");
    let pill_dbg = surface
        .store()
        .try_row::<DebugId>(pill_id)
        .expect("dock debug id");
    assert_eq!(pill_dbg.id(), "ks-test-dock-pill");

    let sheet_id = surface
        .store()
        .find_by_test_id("close-docks-sheet")
        .expect("sheet open");
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, sheet_id, TimestampUs(10_000), "close", b"");
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(
        docked_count.get(),
        1,
        "Escape/backdrop close with mounted dock must dock"
    );
    assert_eq!(
        closed_count.get(),
        0,
        "Escape/backdrop close with mounted dock must not destroy draft"
    );
    assert_eq!(
        last_focus.borrow().as_deref(),
        Some("ks-test-dock-pill"),
        "focus must return to SheetDock id when docking"
    );
}

#[test]
fn dock_drag_up_cancel_returns_to_dock_even_past_open_threshold() {
    let is_open = Rc::new(Cell::new(false));
    let is_open_c = Rc::clone(&is_open);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open_sig = Signal::new(false);
        let dock = use_sheet_dock("cancel-dock-draft");
        dock.set_docked(true);
        let is_open_c = Rc::clone(&is_open_c);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                SheetDock(
                    dock: dock,
                    floating: true,
                    test_id: "cancel-dock-pill",
                    on_press: move |()| open_sig.set(true),
                ) {
                    Text("Draft")
                }
                Sheet(
                    open: open_sig,
                    edge: SheetEdge::Bottom,
                    dock: dock,
                    detents: vec![SheetDetent::Full],
                    viewport_extent: 800.0,
                    test_id: "cancel-dock-sheet",
                    on_open_change: move |next: bool| {
                        is_open_c.set(next);
                        open_sig.set(next);
                    },
                ) {
                    Text("Body")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    let dock_id = surface
        .store()
        .find_by_test_id("cancel-dock-pill")
        .expect("dock mounted");
    let ptr = |ev: InteractionEvent, ts: u64, y: f32, buttons: u16| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: dock_id,
        timestamp: TimestampUs(ts),
        event: ev,
        x: 200.0,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(ptr(InteractionEvent::PointerDown, 1_000, 770.0, 1));
    drag.push_pointer(ptr(InteractionEvent::PointerMove, 17_000, 460.0, 1));
    assert!(surface.dispatch_events(drag.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(
        surface
            .store()
            .find_by_test_id("cancel-dock-sheet")
            .is_some()
    );

    let mut cancel = EventBatchBuf::new();
    cancel.push_pointer(ptr(InteractionEvent::PointerCancel, 33_000, 460.0, 0));
    assert!(surface.dispatch_events(cancel.as_validated()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    assert!(
        !is_open.get(),
        "PointerCancel mid drag-up must never commit sheet open"
    );
    assert!(
        surface
            .store()
            .find_by_test_id("cancel-dock-sheet")
            .is_none(),
        "cancelled drag-up must return cleanly to docked closed state"
    );
}

#[test]
fn bottom_sheet_consumes_keyboard_insets_and_non_draggable_dock_uses_pointer_cursor() {
    let bottom_child_kb = Rc::new(Cell::new(-1.0f32));
    let side_child_kb = Rc::new(Cell::new(-1.0f32));
    let b_kb = Rc::clone(&bottom_child_kb);
    let s_kb = Rc::clone(&side_child_kb);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = LocalSignal::new(true);
        let dock_static = use_sheet_dock("static-dock");
        let dock_drag = use_sheet_dock("drag-dock");
        let b_kb = StoredValue::new(Rc::clone(&b_kb));
        let s_kb = StoredValue::new(Rc::clone(&s_kb));
        let kb = KeyboardInsets {
            height: 300.0,
            flags: KeyboardInsetFlags::VISIBLE,
            ..Default::default()
        };
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {TraitValueScope::<KeyboardInsets, _>::new(move || kb, view! {
                    Sheet(open: open, edge: SheetEdge::Bottom, test_id: "kb-bottom-sheet") {
                        Node() {
                            Text(move || {
                                let _ = b_kb.try_with(|c| c.set(use_keyboard_insets().height));
                                "Bottom"
                            })
                        }
                    }
                    Sheet(open: open, edge: SheetEdge::Leading, test_id: "kb-side-sheet") {
                        Node() {
                            Text(move || {
                                let _ = s_kb.try_with(|c| c.set(use_keyboard_insets().height));
                                "Side"
                            })
                        }
                    }
                })}
                SheetDock(
                    dock: dock_static,
                    draggable: false,
                    test_id: "non-drag-dock",
                    on_press: move |()| {},
                ) {
                    Text("Tap only")
                }
                SheetDock(
                    dock: dock_drag,
                    draggable: true,
                    test_id: "drag-dock",
                    on_press: move |()| {},
                ) {
                    Text("Draggable")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    assert_eq!(
        bottom_child_kb.get(),
        0.0,
        "bottom Sheet must consume KeyboardInsets for descendants"
    );
    assert_eq!(
        side_child_kb.get(),
        300.0,
        "side Sheet must preserve outer KeyboardInsets"
    );

    let static_id = surface
        .store()
        .find_by_test_id("non-drag-dock")
        .expect("static dock");
    let drag_id = surface
        .store()
        .find_by_test_id("drag-dock")
        .expect("drag dock");
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(static_id)
            .map(|i| i.cursor()),
        Some(CursorKind::Pointer),
        "non-draggable clickable SheetDock must use cursor-pointer"
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(drag_id)
            .map(|i| i.cursor()),
        Some(CursorKind::Grab),
        "draggable SheetDock must use cursor-grab"
    );
}

#[test]
fn vetoed_close_marks_html_semantics_dirty_to_resync_web_dialog() {
    use nativeview_store::NvTable;
    use nativeview_web_html::HtmlSemantics;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = LocalSignal::new(true);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Sheet(open: open, dismissible: false, test_id: "veto-sheet") {
                    Text("Locked")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    let sheet_id = surface
        .store()
        .find_by_test_id("veto-sheet")
        .expect("sheet mounted");
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, sheet_id, TimestampUs(20_000), "close", b"");
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert!(
        surface.last_changes().touched.contains(&sheet_id),
        "vetoed close must touch sheet node so web-html re-syncs showModal()"
    );
    assert!(
        surface.store().has::<HtmlSemantics>(sheet_id),
        "sheet retains HtmlSemantics dialog row"
    );
    let html_dirty = surface
        .last_changes()
        .tables
        .iter()
        .any(|tc| tc.slot == HtmlSemantics::slot() && tc.nodes.contains(&sheet_id));
    assert!(
        html_dirty,
        "vetoed close must mark HtmlSemantics dirty so web-html re-runs sync_connected -> showModal()"
    );
}

#[test]
fn handle_drag_does_not_bubble_into_body_pan_when_scrolled_or_sub_slop() {
    use nativeview_abi::ScrollEventInput;
    use nativeview_tables::tables::{Accessibility, AriaRole};

    let last_progress = Rc::new(Cell::new(1.0_f32));
    let lp = Rc::clone(&last_progress);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = LocalSignal::new(true);
        let lp = Rc::clone(&lp);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Sheet(
                    open: open,
                    edge: SheetEdge::Bottom,
                    detents: vec![SheetDetent::Full],
                    initial_detent: 0,
                    test_id: "handle-bubble-sheet",
                    on_progress: move |p: f32| lp.set(p),
                    on_open_change: move |next: bool| open.set(next),
                ) {
                    Text("Scrolled body")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    let sheet_id = surface
        .store()
        .find_by_test_id("handle-bubble-sheet")
        .expect("sheet mounted");
    let handle_id = surface
        .store()
        .children(sheet_id)
        .iter()
        .copied()
        .find(|&n| {
            surface
                .store()
                .try_row::<Accessibility>(n)
                .is_some_and(|a| a.role() == Some(AriaRole::Slider))
        })
        .expect("sheet grab handle");
    let body_id = surface
        .store()
        .children(sheet_id)
        .iter()
        .copied()
        .last()
        .expect("sheet body child");

    // Simulate inner scroll offset > 0 before starting a handle drag.
    let mut scroll_batch = EventBatchBuf::new();
    scroll_batch.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: body_id,
        timestamp: TimestampUs(5_000),
        x: 0.0,
        y: 120.0,
        content_width: 400.0,
        content_height: 1200.0,
    });
    surface.dispatch_events(scroll_batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    // PointerDown on handle + small 4px downward drag (< 6px body slop!) must immediately move the
    // sheet because handle drags bypass slop and ignore inner_scroll; body_pan must NOT clobber it.
    let ptr = |ev: InteractionEvent, ts: u64, y: f32, buttons: u16| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: handle_id,
        timestamp: TimestampUs(ts),
        event: ev,
        x: 200.0,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    let mut down = EventBatchBuf::new();
    down.push_pointer(ptr(InteractionEvent::PointerDown, 10_000, 100.0, 1));
    assert!(surface.dispatch_events(down.as_validated()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    let mut mov = EventBatchBuf::new();
    mov.push_pointer(ptr(InteractionEvent::PointerMove, 26_000, 104.0, 1));
    assert!(surface.dispatch_events(mov.as_validated()));
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    assert!(
        last_progress.get() < 1.0,
        "handle drag must move sheet immediately even at 4px (< body slop) and inner_scroll=120, got progress={}",
        last_progress.get()
    );

    // End the handle drag without telling the panel (its up goes to the capturing handle only), as
    // when the handle unmounts mid-drag: a body drag must still start afterwards.
    let steps = [
        (
            InteractionEvent::PointerUp,
            handle_id,
            200_000,
            104.0,
            0,
            EventFlags::NO_BUBBLE,
        ),
        (
            InteractionEvent::PointerDown,
            sheet_id,
            300_000,
            200.0,
            1,
            EventFlags::EMPTY,
        ),
        (
            InteractionEvent::PointerMove,
            sheet_id,
            316_000,
            230.0,
            1,
            EventFlags::EMPTY,
        ),
        (
            InteractionEvent::PointerMove,
            sheet_id,
            332_000,
            280.0,
            1,
            EventFlags::EMPTY,
        ),
    ];
    for (i, (event, node, ts, y, buttons, flags)) in steps.into_iter().enumerate() {
        let mut batch = EventBatchBuf::new();
        if event == InteractionEvent::PointerDown {
            // Back at the top, where a body drag moves the sheet instead of the content.
            batch.push_scroll(ScrollEventInput {
                surface: SurfaceId::ROOT,
                node: body_id,
                timestamp: TimestampUs(ts - 1),
                x: 0.0,
                y: 0.0,
                content_width: 400.0,
                content_height: 1200.0,
            });
            last_progress.set(1.0);
        }
        batch.push_pointer(PointerEventInput {
            node,
            flags,
            ..ptr(event, ts, y, buttons)
        });
        surface.dispatch_events(batch.as_validated());
        surface
            .commit_to(FrameId(5 + i as u64), &mut headless)
            .unwrap();
    }
    assert!(
        last_progress.get() < 1.0,
        "body drag after a handle drag must move the sheet"
    );
}

#[test]
fn vetoed_web_native_close_clears_closed_by_native_for_subsequent_programmatic_close() {
    use nativeview_interop::traits::HostToolkit;

    let open_sig = Rc::new(RefCell::new(Option::<Signal<bool>>::None));
    let open_slot = Rc::clone(&open_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = Signal::new(true);
        *open_slot.borrow_mut() = Some(open);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {TraitValueScope::<HostToolkit, _>::new(move || HostToolkit::WebDom, view! {
                    Sheet(
                        open: open,
                        dismissible: true,
                        test_id: "web-veto-sheet",
                        on_open_change: move |_next: bool| {},
                    ) {
                        Text("Vetoed")
                    }
                })}
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    let sheet_id = surface
        .store()
        .find_by_test_id("web-veto-sheet")
        .expect("sheet mounted");

    // 1. Native Web <dialog> close event fires while parent vetoes open=true.
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, sheet_id, TimestampUs(20_000), "close", b"");
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("web-veto-sheet").is_some(),
        "vetoed sheet must stay mounted"
    );

    // 2. Subsequent programmatic close must animate (stay mounted in Closing state while live)
    // rather than snapping unmounted immediately from stale `closed_by_native == true`.
    open_sig.borrow().expect("open signal").set(false);
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("web-veto-sheet").is_some(),
        "programmatic close after vetoed Web native close must animate (stay mounted during Closing)"
    );
}

/// Taps a floating, draggable `SheetDock` through raw touch samples, after `before` has replayed its
/// own `(event, pointer_id)` samples on the bar; returns how often `on_press` fired.
fn raw_dock_tap_presses(before: &[(InteractionEvent, u32)]) -> u32 {
    use nativeview_abi::RawPointerInput;
    use nativeview_engine::Viewport;
    use nativeview_interop::traits::{ContainerSize, SizeClass};
    use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
    use nativeview_store::ChangeSet;

    let pressed = Rc::new(Cell::new(0u32));
    let p_c = Rc::clone(&pressed);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dock = use_sheet_dock("raw-tap-dock");
        let p_c = Rc::clone(&p_c);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {TraitValueScope::<ContainerSize, _>::new(
                    move || ContainerSize { width: 402.0, height: 874.0, class: SizeClass::Compact },
                    view! {
                        SheetDock(
                            id: "raw-tap-pill",
                            dock: dock,
                            floating: true,
                            draggable: true,
                            test_id: "raw-tap-pill",
                            on_press: move |()| p_c.set(p_c.get() + 1),
                        ) {
                            Text("Q4 Design Review")
                        }
                    },
                )}
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("commit initial dock frame");

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 402.0,
        height: 874.0,
        scale_factor: 1.0,
    });
    let mut all_changes = ChangeSet::default();
    all_changes.created.extend(surface.store().live_nodes());
    scene.commit_frame(surface.store(), &all_changes);

    let dock_id = surface
        .store()
        .find_by_test_id("raw-tap-pill")
        .expect("dock");
    let bar = *scene
        .open_overlays()
        .iter()
        .find(|o| o.node == dock_id)
        .expect("floating dock is an open overlay");
    let (x, y) = (
        bar.origin_x + bar.width * 0.5,
        bar.origin_y + bar.height * 0.5,
    );

    let tap = [
        (InteractionEvent::PointerDown, 90),
        (InteractionEvent::PointerUp, 90),
    ];
    for (i, &(event, pointer_id)) in before.iter().chain(&tap).enumerate() {
        let step = i as u64 + 1;
        let mut raw = EventBatchBuf::new();
        raw.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(step * 40_000),
            event,
            x,
            y,
            pointer_id,
            buttons: u16::from(event == InteractionEvent::PointerDown),
            pointer_type: NV_POINTER_TYPE_TOUCH,
            flags: EventFlags::EMPTY,
        });
        let mut out = EventBatchBuf::new();
        let ev = raw
            .as_validated()
            .iter()
            .next()
            .expect("validated pointer event");
        scene
            .resolve_pointer(surface.store(), &ev, &mut out)
            .expect("resolve pointer");
        surface.dispatch_events(out.as_validated());
        surface
            .commit_to(FrameId(step + 1), &mut headless)
            .expect("commit tap frame");
    }
    pressed.get()
}

#[test]
fn raw_touch_tap_on_floating_draggable_sheet_dock_presses_once() {
    assert_eq!(raw_dock_tap_presses(&[]), 1);
}

/// A scroll view or sheet drag takes a touch over: the host ends it with `PointerCancel`. Without
/// that cancel the lost contact stays primary and the next tap on the bar is dropped.
#[test]
fn sheet_dock_tap_needs_the_taken_over_touch_to_be_cancelled() {
    let (down, cancel) = (
        InteractionEvent::PointerDown,
        InteractionEvent::PointerCancel,
    );
    assert_eq!(raw_dock_tap_presses(&[(down, 7), (cancel, 7)]), 1);
    assert_eq!(
        raw_dock_tap_presses(&[(down, 7), (down, 8), (cancel, 8), (cancel, 7)]),
        1
    );
    assert_eq!(
        raw_dock_tap_presses(&[(down, 7)]),
        0,
        "a leaked contact makes the tap non-primary"
    );
}
