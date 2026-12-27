use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
    LayoutEventInput, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH, NodeId, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_reactive::{LocalSignal, create_effect};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AriaOrientation, AriaRole, Interaction, PointerCaptureMode, TouchAction,
};
use nativeview_view::{AnyView, LazyChildren, ReactiveSurface};

use super::state::decimal_places;
use super::*;

fn push_ptr(
    b: &mut EventBatchBuf,
    node: NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    buttons: u16,
    norm: Option<(f32, f32)>,
) {
    let flags = if norm.is_some() {
        EventFlags::TARGET_LOCAL_NORM
    } else {
        EventFlags::EMPTY
    };
    b.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(10_000),
        event,
        x,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags,
        norm,
    });
}

fn send_key(surface: &mut ReactiveSurface, node: NodeId, key: &str, frame: u64) {
    let mut b = EventBatchBuf::with_capacity(4, 256);
    b.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(frame * 10_000),
            key,
            code: key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        },
    );
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(frame));
}

#[test]
fn quantize_is_drift_free_and_reaches_non_dividing_max() {
    let r = SliderRange::new(0.0, 1.0, 0.1);
    for i in 0..=10 {
        let expected = f64::from(i) / 10.0;
        assert_eq!(r.quantize(expected + 1e-12), expected);
    }
    assert_eq!(r.format(0.300_000_000_000_000_04), "0.3");

    let r = SliderRange::new(0.0, 10.0, 3.0);
    assert_eq!(r.value_from_norm(0.0, false), 0.0);
    assert_eq!(r.value_from_norm(0.3, false), 3.0);
    assert_eq!(r.value_from_norm(0.9, false), 9.0);
    assert_eq!(r.quantize(9.4), 9.0);
    assert_eq!(r.quantize(9.6), 10.0);
    assert_eq!(r.quantize(9.99), 10.0);
    assert_eq!(r.value_from_norm(1.0, false), 10.0);
    assert_eq!(r.value_from_norm(1.25, false), 10.0);
    assert_eq!(r.value_from_norm(0.25, true), 9.0);
    assert_eq!(r.step_by(9.0, 1), 10.0);
    assert_eq!(r.step_by(10.0, -1), 9.0);
    assert_eq!(r.step_by(10.0, -2), 6.0);
    assert_eq!(r.step_by(9.0, -1), 6.0);
    assert_eq!(r.step_by(0.0, -1), 0.0);
    assert_eq!(r.step_by(1.5, 1), 3.0);
    assert_eq!(r.step_by(1.5, -1), 0.0);
}

#[test]
fn format_precision_grid_bounds_and_overflow_safety() {
    let r = SliderRange::new(0.25, 10.25, 0.5);
    assert_eq!(r.quantize(2.3), 2.25);
    assert_eq!(r.format(2.25), "2.25");
    assert_eq!(decimal_places(2.0 / 3.0), None);
    assert_eq!(decimal_places(std::f64::consts::PI), None);

    let odd = SliderRange::new(0.0, 10.0, 3.0);
    assert_eq!(odd.grid_ceil(9.5), 10.0);
    assert_eq!(odd.grid_floor(9.5), 9.0);
    assert_eq!(odd.grid_floor(f64::NAN), 0.0);
    assert_eq!(odd.grid_ceil(f64::NAN), 0.0);
    assert_eq!(odd.grid_floor(f64::NEG_INFINITY), 0.0);
    assert_eq!(odd.grid_floor(f64::INFINITY), 10.0);
    assert_eq!(odd.grid_ceil(f64::NEG_INFINITY), 0.0);
    assert_eq!(odd.grid_ceil(f64::INFINITY), 10.0);

    let shifted = SliderRange::new(10.0, 50.0, 5.0);
    assert_eq!(shifted.grid_floor(f64::NAN), 10.0);
    assert_eq!(shifted.grid_ceil(f64::NAN), 10.0);
    let shifted_cont = SliderRange::new(10.0, 50.0, 0.0);
    assert_eq!(shifted_cont.grid_floor(f64::NAN), 10.0);
    assert_eq!(shifted_cont.grid_ceil(f64::NAN), 10.0);

    let balance = SliderRange::new(-50.0, 50.0, 0.0);
    assert_eq!(balance.format_display(-31.6339111328125), "-32");
    assert_eq!(balance.format_display(-0.0001), "0");

    let cont = SliderRange::new(-1e308, 1e308, 0.0);
    assert_eq!(cont.percent(0.0), 50.0);
    assert_eq!(cont.value_from_norm(0.5, false), 0.0);

    assert_eq!(pick_range_thumb(50.0, 50.0, 60.0, 1e-6), Some(1));
    assert_eq!(pick_range_thumb(50.0, 50.0, 40.0, 1e-6), Some(0));
    assert_eq!(pick_range_thumb(50.0, 50.0, 50.0, 1e-6), None);
}

#[test]
fn horizontal_pointer_press_to_jump_pan_detents_and_single_commit() {
    let changes = Rc::new(RefCell::new(Vec::<f64>::new()));
    let commits = Rc::new(RefCell::new(Vec::<f64>::new()));
    let detents = Rc::new(RefCell::new(Vec::<i32>::new()));
    let snap_log = Rc::new(RefCell::new(Vec::<SliderSnapshot>::new()));

    let ch_cb = Rc::clone(&changes);
    let cm_cb = Rc::clone(&commits);
    let dt_cb = Rc::clone(&detents);
    let sl_cb = Rc::clone(&snap_log);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ch_cb = Rc::clone(&ch_cb);
        let cm_cb = Rc::clone(&cm_cb);
        let dt_cb = Rc::clone(&dt_cb);
        let sl_cb = Rc::clone(&sl_cb);
        Root::builder()
            .default_value(20.0)
            .min(0.0)
            .max(100.0)
            .step(10.0)
            .accessibility_label("Volume")
            .on_value_change(move |v| ch_cb.borrow_mut().push(v))
            .on_commit(move |v| cm_cb.borrow_mut().push(v))
            .on_detent(move |d| dt_cb.borrow_mut().push(d))
            .children(AnyView::new(LazyChildren(move || {
                let sl = Rc::clone(&sl_cb);
                create_effect(move || {
                    sl.borrow_mut().push(use_slider());
                });
                AnyView::empty()
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let node = surface.store().children(NodeId::ROOT)[0];
    let a11y = surface.store().try_row::<Accessibility>(node).expect("a11y");
    assert_eq!(a11y.role(), Some(AriaRole::Slider));
    assert_eq!(a11y.orientation(), Some(AriaOrientation::Horizontal));
    assert_eq!(a11y.value_min(), Some(0.0));
    assert_eq!(a11y.value_max(), Some(100.0));
    assert_eq!(a11y.value_now(), Some(20.0));

    let inter = surface.store().try_row::<Interaction>(node).expect("interaction");
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
    assert_eq!(inter.touch_action(), TouchAction::NONE);
    assert!(inter.focusable());

    // Frame 2: Press at 42% (press-to-jump -> 40), drag to 68% (-> 70), drag past end 115% (-> 100).
    let mut b = EventBatchBuf::with_capacity(16, 1024);
    push_ptr(&mut b, node, InteractionEvent::PointerDown, 84.0, 12.0, 1, Some((0.42, 0.5)));
    push_ptr(&mut b, node, InteractionEvent::PointerMove, 136.0, 12.0, 1, Some((0.68, 0.5)));
    push_ptr(&mut b, node, InteractionEvent::PointerMove, 230.0, 12.0, 1, Some((1.15, 0.5)));
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(2));
    assert!(commits.borrow().is_empty(), "on_commit must not fire mid-pan");

    // Frame 3: Release at 79% (-> 80).
    let mut b_up = EventBatchBuf::with_capacity(4, 256);
    push_ptr(&mut b_up, node, InteractionEvent::PointerUp, 158.0, 12.0, 0, Some((0.79, 0.5)));
    let _ = surface.dispatch_events(b_up.as_validated());
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(*changes.borrow(), vec![40.0, 70.0, 100.0, 80.0]);
    assert_eq!(*commits.borrow(), vec![80.0], "on_commit must fire exactly once on release");
    assert_eq!(*detents.borrow(), vec![4, 7, 10, 8]);

    let final_snap = *snap_log.borrow().last().expect("snapshot recorded");
    assert_eq!(final_snap.value, 80.0);
    assert!((final_snap.ratio - 0.8).abs() < 1e-6);
    assert!(!final_snap.dragging);
    assert_eq!(final_snap.orientation, Orientation::Horizontal);
    assert_eq!(final_snap.detent_index, Some(8));
    assert!(snap_log.borrow().iter().any(|s| s.dragging), "dragging must be true mid-pan");

    let a11y2 = surface.store().try_row::<Accessibility>(node).expect("a11y2");
    assert_eq!(a11y2.value_now(), Some(80.0));
}

#[test]
fn vertical_pointer_pan_uses_layout_rect_fallback_and_grows_bottom_to_top() {
    let val_out = Rc::new(Cell::new(0.0_f64));
    let ratio_out = Rc::new(Cell::new(0.0_f32));
    let commits = Rc::new(RefCell::new(Vec::<f64>::new()));

    let v_cb = Rc::clone(&val_out);
    let r_cb = Rc::clone(&ratio_out);
    let cm_cb = Rc::clone(&commits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let v_cb = Rc::clone(&v_cb);
        let r_cb = Rc::clone(&r_cb);
        let cm_cb = Rc::clone(&cm_cb);
        Root::builder()
            .default_value(0.0)
            .min(0.0)
            .max(100.0)
            .step(0.0)
            .orientation(Orientation::Vertical)
            .on_value_change(move |v| v_cb.set(v))
            .on_commit(move |v| cm_cb.borrow_mut().push(v))
            .children(AnyView::new(LazyChildren(move || {
                let r_cb = Rc::clone(&r_cb);
                create_effect(move || {
                    r_cb.set(use_slider_ratio());
                });
                AnyView::empty()
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    let a11y = surface.store().try_row::<Accessibility>(node).expect("a11y");
    assert_eq!(a11y.orientation(), Some(AriaOrientation::Vertical));

    // Report node layout rect: (x=40, y=100, w=40, h=200).
    let mut b = EventBatchBuf::with_capacity(8, 512);
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(5_000),
        x: 40.0,
        y: 100.0,
        width: 40.0,
        height: 200.0,
    });
    // Press at y=250 -> 75% down from top -> vertical value = 25.0.
    push_ptr(&mut b, node, InteractionEvent::PointerDown, 60.0, 250.0, 1, None);
    // Drag up to y=150 -> 25% down from top -> vertical value = 75.0.
    push_ptr(&mut b, node, InteractionEvent::PointerMove, 60.0, 150.0, 1, None);
    push_ptr(&mut b, node, InteractionEvent::PointerUp, 60.0, 150.0, 0, None);
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(2));

    assert!((val_out.get() - 75.0).abs() < 1e-6, "got {}", val_out.get());
    assert!((ratio_out.get() - 0.75).abs() < 1e-5, "got {}", ratio_out.get());
    assert_eq!(*commits.borrow(), vec![75.0]);
}

#[test]
fn rtl_horizontal_inverts_pointer_and_arrows_while_vertical_does_not() {
    let val_out = Rc::new(Cell::new(50.0_f64));
    let v_cb = Rc::clone(&val_out);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig = LocalSignal::new(50.0_f64);
        let v_cb = Rc::clone(&v_cb);
        Root::builder()
            .value(move || Some(sig.get()))
            .min(0.0)
            .max(100.0)
            .step(10.0)
            .page_steps(2)
            .direction(Some(LayoutDirection::Rtl))
            .on_value_change(move |v: f64| {
                v_cb.set(v);
                sig.set(v);
            })
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    // RTL pointer press at norm_x = 0.2 (near left edge) => value = 80.0.
    let mut b = EventBatchBuf::with_capacity(4, 256);
    push_ptr(&mut b, node, InteractionEvent::PointerDown, 40.0, 10.0, 1, Some((0.2, 0.5)));
    push_ptr(&mut b, node, InteractionEvent::PointerUp, 40.0, 10.0, 0, Some((0.2, 0.5)));
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(val_out.get(), 80.0);

    // RTL ArrowRight decrements, ArrowLeft increments, ArrowUp increments, Home/End go to min/max.
    send_key(&mut surface, node, "ArrowRight", 3);
    assert_eq!(val_out.get(), 70.0);
    send_key(&mut surface, node, "ArrowLeft", 4);
    assert_eq!(val_out.get(), 80.0);
    send_key(&mut surface, node, "ArrowUp", 5);
    assert_eq!(val_out.get(), 90.0);
    send_key(&mut surface, node, "PageDown", 6);
    assert_eq!(val_out.get(), 70.0);
    send_key(&mut surface, node, "Home", 7);
    assert_eq!(val_out.get(), 0.0);
    send_key(&mut surface, node, "End", 8);
    assert_eq!(val_out.get(), 100.0);

    // Vertical slider never mirrors horizontal arrows even in RTL.
    assert_eq!(parse_slider_key("ArrowRight", true, true, 10), Some(SliderKeyStep::Steps(1)));
    assert_eq!(parse_slider_key("ArrowLeft", true, true, 10), Some(SliderKeyStep::Steps(-1)));
}

#[test]
fn disabled_guard_blocks_pointer_keyboard_and_a11y_and_sets_aria_valuetext() {
    let changes = Rc::new(Cell::new(0u32));
    let commits = Rc::new(Cell::new(0u32));
    let ch = Rc::clone(&changes);
    let cm = Rc::clone(&commits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ch = Rc::clone(&ch);
        let cm = Rc::clone(&cm);
        Root::builder()
            .default_value(35.0)
            .min(0.0)
            .max(100.0)
            .step(5.0)
            .disabled(true)
            .value_text(Some("35 percent".to_owned()))
            .on_value_change(move |_| ch.set(ch.get() + 1))
            .on_commit(move |_| cm.set(cm.get() + 1))
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    let inter = surface.store().try_row::<Interaction>(node).expect("interaction");
    assert!(inter.disabled());
    assert!(!inter.focusable());
    assert_eq!(inter.capture_mode(), PointerCaptureMode::None);
    assert_eq!(inter.touch_action(), TouchAction::AUTO);

    let a11y = surface.store().try_row::<Accessibility>(node).expect("a11y");
    assert_eq!(a11y.value_text(), "35 percent");

    let mut b = EventBatchBuf::with_capacity(8, 512);
    push_ptr(&mut b, node, InteractionEvent::PointerDown, 150.0, 10.0, 1, Some((0.75, 0.5)));
    push_ptr(&mut b, node, InteractionEvent::PointerUp, 150.0, 10.0, 0, Some((0.75, 0.5)));
    b.push_custom(SurfaceId::ROOT, node, TimestampUs(20_000), "setnumericvalue", b"90");
    let _ = surface.dispatch_events(b.as_validated());
    send_key(&mut surface, node, "ArrowRight", 2);

    assert_eq!(changes.get(), 0);
    assert_eq!(commits.get(), 0);
}

#[test]
fn secondary_mouse_button_is_ignored_and_cancel_commits_once() {
    let commits = Rc::new(RefCell::new(Vec::<f64>::new()));
    let cm_cb = Rc::clone(&commits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cm_cb = Rc::clone(&cm_cb);
        Root::builder()
            .default_value(10.0)
            .min(0.0)
            .max(100.0)
            .step(1.0)
            .on_commit(move |v| cm_cb.borrow_mut().push(v))
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    // Right-click (pointer button 2) must be ignored completely.
    let mut b = EventBatchBuf::with_capacity(8, 512);
    b.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(10_000),
        event: InteractionEvent::PointerDown,
        x: 100.0,
        y: 10.0,
        pointer_id: 1,
        buttons: 2,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::TARGET_LOCAL_NORM.with_pointer_button(2),
        norm: Some((0.5, 0.5)),
    });
    // Start valid primary drag then cancel followed by LostPointerCapture: commit must fire ONCE.
    push_ptr(&mut b, node, InteractionEvent::PointerDown, 120.0, 10.0, 1, Some((0.6, 0.5)));
    push_ptr(&mut b, node, InteractionEvent::PointerCancel, 120.0, 10.0, 0, Some((0.6, 0.5)));
    push_ptr(&mut b, node, InteractionEvent::LostPointerCapture, 120.0, 10.0, 0, None);
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(2));

    assert_eq!(*commits.borrow(), vec![60.0]);
}

#[test]
fn fallback_length_and_continuous_detent_count_and_a11y_setnumericvalue() {
    let changes = Rc::new(RefCell::new(Vec::<f64>::new()));
    let detents = Rc::new(RefCell::new(Vec::<i32>::new()));
    let commits = Rc::new(RefCell::new(Vec::<f64>::new()));
    let ch = Rc::clone(&changes);
    let dt = Rc::clone(&detents);
    let cm = Rc::clone(&commits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ch = Rc::clone(&ch);
        let dt = Rc::clone(&dt);
        let cm = Rc::clone(&cm);
        Root::builder()
            .default_value(0.0)
            .min(0.0)
            .max(1.0)
            .step(0.0)
            .fallback_length(100.0)
            .detent_count(Some(4))
            .on_value_change(move |v| ch.borrow_mut().push(v))
            .on_detent(move |d| dt.borrow_mut().push(d))
            .on_commit(move |v| cm.borrow_mut().push(v))
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    // No LayoutEvent and no TARGET_LOCAL_NORM: uses fallback_length = 100.0.
    let mut b = EventBatchBuf::with_capacity(8, 512);
    push_ptr(&mut b, node, InteractionEvent::PointerDown, 50.0, 10.0, 1, None);
    push_ptr(&mut b, node, InteractionEvent::PointerMove, 75.0, 10.0, 1, None);
    push_ptr(&mut b, node, InteractionEvent::PointerUp, 75.0, 10.0, 0, None);
    b.push_custom(SurfaceId::ROOT, node, TimestampUs(30_000), "setnumericvalue", b"0.25");
    let _ = surface.dispatch_events(b.as_validated());
    let _ = surface.reconcile(FrameId(2));

    assert_eq!(*changes.borrow(), vec![0.5, 0.75, 0.25]);
    assert_eq!(*detents.borrow(), vec![2, 3, 1]);
    assert_eq!(*commits.borrow(), vec![0.75, 0.25]);
}

#[test]
fn mid_drag_disable_releases_pointer_capture_and_resets_dragging() {
    let disabled_handle: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let snap = Rc::new(Cell::new(SliderSnapshot::default()));
    let commits = Rc::new(RefCell::new(Vec::<f64>::new()));

    let dh = Rc::clone(&disabled_handle);
    let sn = Rc::clone(&snap);
    let cm = Rc::clone(&commits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dis_sig = LocalSignal::new(false);
        dh.set(Some(dis_sig));
        let sn = Rc::clone(&sn);
        let cm = Rc::clone(&cm);
        Root::builder()
            .default_value(20.0)
            .min(0.0)
            .max(100.0)
            .step(10.0)
            .disabled(move || dis_sig.get())
            .on_commit(move |v| cm.borrow_mut().push(v))
            .children(AnyView::new(LazyChildren(move || {
                let sn = Rc::clone(&sn);
                create_effect(move || {
                    sn.set(use_slider());
                });
                AnyView::empty()
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let dis_sig = disabled_handle.get().expect("disabled signal mounted");

    let push_captured = |b: &mut EventBatchBuf, ev: InteractionEvent, x: f32, buttons: u16, nx: f32| {
        b.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(15_000),
            event: ev,
            x,
            y: 12.0,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags: EventFlags::TARGET_LOCAL_NORM
                .union(EventFlags::CAPTURE)
                .union(EventFlags::NO_BUBBLE),
            norm: Some((nx, 0.5)),
        });
    };

    // Case 1: Disabled flips mid-drag BEFORE reconcile; next captured PointerMove releases capture & resets dragging.
    let mut b1 = EventBatchBuf::with_capacity(4, 256);
    push_ptr(&mut b1, node, InteractionEvent::PointerDown, 80.0, 12.0, 1, Some((0.4, 0.5)));
    let _ = surface.dispatch_events(b1.as_validated());
    let mut reqs = Vec::<PointerCaptureRequest>::new();
    surface.drain_pointer_capture_requests(&mut |r| reqs.push(r));
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].capture);
    let _ = surface.reconcile(FrameId(2));
    assert!(snap.get().dragging);
    assert_eq!(snap.get().value, 40.0);

    surface.run_in_runtime(|| dis_sig.set(true));
    let mut b2 = EventBatchBuf::with_capacity(4, 256);
    push_captured(&mut b2, InteractionEvent::PointerMove, 160.0, 1, 0.8);
    let _ = surface.dispatch_events(b2.as_validated());
    reqs.clear();
    surface.drain_pointer_capture_requests(&mut |r| reqs.push(r));
    assert!(
        reqs.iter().any(|r| !r.capture),
        "disabling mid-drag before reconcile must release pointer capture: {reqs:?}"
    );
    let _ = surface.reconcile(FrameId(3));
    assert!(!snap.get().dragging);
    assert!(snap.get().disabled);
    assert_eq!(snap.get().value, 40.0);
    assert!(commits.borrow().is_empty());

    // Case 2: Re-enable, start a new drag, disable AND reconcile BEFORE the next captured PointerUp.
    surface.run_in_runtime(|| dis_sig.set(false));
    let _ = surface.reconcile(FrameId(4));
    let mut b3 = EventBatchBuf::with_capacity(4, 256);
    push_ptr(&mut b3, node, InteractionEvent::PointerDown, 100.0, 12.0, 1, Some((0.5, 0.5)));
    let _ = surface.dispatch_events(b3.as_validated());
    reqs.clear();
    surface.drain_pointer_capture_requests(&mut |r| reqs.push(r));
    assert!(reqs.iter().any(|r| r.capture));
    let _ = surface.reconcile(FrameId(5));
    assert!(snap.get().dragging);

    surface.run_in_runtime(|| dis_sig.set(true));
    let _ = surface.reconcile(FrameId(6));
    assert!(!snap.get().dragging);

    let mut b4 = EventBatchBuf::with_capacity(4, 256);
    push_captured(&mut b4, InteractionEvent::PointerUp, 180.0, 0, 0.9);
    let _ = surface.dispatch_events(b4.as_validated());
    reqs.clear();
    surface.drain_pointer_capture_requests(&mut |r| reqs.push(r));
    assert!(
        reqs.iter().any(|r| !r.capture),
        "disabling mid-drag after reconcile must still release capture on subsequent PointerUp: {reqs:?}"
    );
    assert_eq!(snap.get().value, 50.0);
    assert!(commits.borrow().is_empty());
}

#[test]
fn controlled_pointer_up_emits_on_detent_from_effective_value_after_change() {
    let cap_limit = Rc::new(Cell::new(100.0_f64));
    let log = Rc::new(RefCell::new(Vec::<String>::new()));

    let lim_cb = Rc::clone(&cap_limit);
    let l_change = Rc::clone(&log);
    let l_detent = Rc::clone(&log);
    let l_commit = Rc::clone(&log);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig = LocalSignal::new(20.0_f64);
        let lim_cb = Rc::clone(&lim_cb);
        let l_change = Rc::clone(&l_change);
        let l_detent = Rc::clone(&l_detent);
        let l_commit = Rc::clone(&l_commit);
        Root::builder()
            .value(move || Some(sig.get()))
            .min(0.0)
            .max(100.0)
            .step(10.0)
            .on_value_change(move |v: f64| {
                l_change.borrow_mut().push(format!("change:{v:.0}"));
                let capped = v.min(lim_cb.get());
                if capped != sig.get() {
                    sig.set(capped);
                }
            })
            .on_detent(move |d| l_detent.borrow_mut().push(format!("detent:{d}")))
            .on_commit(move |v| l_commit.borrow_mut().push(format!("commit:{v:.0}")))
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    // 1. Parent clamps updates at 50: press at 20% (no change), release at 90% -> change:90, detent:5 (NOT 9!), commit:50.
    cap_limit.set(50.0);
    let mut b1 = EventBatchBuf::with_capacity(8, 512);
    push_ptr(&mut b1, node, InteractionEvent::PointerDown, 40.0, 12.0, 1, Some((0.2, 0.5)));
    push_ptr(&mut b1, node, InteractionEvent::PointerUp, 180.0, 12.0, 0, Some((0.9, 0.5)));
    let _ = surface.dispatch_events(b1.as_validated());
    let _ = surface.reconcile(FrameId(2));

    assert_eq!(
        *log.borrow(),
        vec!["change:90", "detent:5", "commit:50"],
        "PointerUp must invoke on_value_change before deriving on_detent from effective controlled value"
    );

    // 2. Parent rejects any further increase above 50: press at 50%, release at 80% -> no spurious on_detent!
    log.borrow_mut().clear();
    let mut b2 = EventBatchBuf::with_capacity(8, 512);
    push_ptr(&mut b2, node, InteractionEvent::PointerDown, 100.0, 12.0, 1, Some((0.5, 0.5)));
    push_ptr(&mut b2, node, InteractionEvent::PointerUp, 160.0, 12.0, 0, Some((0.8, 0.5)));
    let _ = surface.dispatch_events(b2.as_validated());
    let _ = surface.reconcile(FrameId(3));

    assert_eq!(*log.borrow(), vec!["change:80", "commit:50"]);
}

#[test]
fn keydown_prevents_default_and_preserves_active_drag_state() {
    let snap = Rc::new(Cell::new(SliderSnapshot::default()));
    let sn = Rc::clone(&snap);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sn = Rc::clone(&sn);
        Root::builder()
            .default_value(40.0)
            .min(0.0)
            .max(100.0)
            .step(10.0)
            .orientation(Orientation::Vertical)
            .children(AnyView::new(LazyChildren(move || {
                let sn = Rc::clone(&sn);
                create_effect(move || {
                    sn.set(use_slider());
                });
                AnyView::empty()
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    for (idx, key) in [
        "ArrowUp", "ArrowDown", "ArrowRight", "ArrowLeft", "PageUp", "PageDown", "Home", "End",
    ]
    .into_iter()
    .enumerate()
    {
        send_key(&mut surface, node, key, 2 + idx as u64);
        assert_eq!(
            surface.take_key_outcome(),
            KeyOutcome::DefaultPrevented,
            "handled slider key `{key}` must prevent default browser scrolling"
        );
    }

    // Unhandled key leaves default action untouched.
    send_key(&mut surface, node, "Tab", 20);
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Unconsumed);

    // Pressing a key while a pointer drag is active keeps `snapshot.dragging == true` until release.
    let mut b_down = EventBatchBuf::with_capacity(4, 256);
    push_ptr(&mut b_down, node, InteractionEvent::PointerDown, 12.0, 100.0, 1, Some((0.5, 0.5)));
    let _ = surface.dispatch_events(b_down.as_validated());
    let _ = surface.reconcile(FrameId(21));
    assert!(snap.get().dragging);
    assert_eq!(snap.get().value, 50.0);

    send_key(&mut surface, node, "ArrowUp", 22);
    assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
    assert!(snap.get().dragging, "dragging must remain true while pointer is still captured");
    assert_eq!(snap.get().value, 60.0);

    let mut b_up = EventBatchBuf::with_capacity(4, 256);
    push_ptr(&mut b_up, node, InteractionEvent::PointerUp, 12.0, 80.0, 0, Some((0.5, 0.4)));
    let _ = surface.dispatch_events(b_up.as_validated());
    let _ = surface.reconcile(FrameId(23));
    assert!(!snap.get().dragging);
    assert_eq!(snap.get().value, 60.0);
}
