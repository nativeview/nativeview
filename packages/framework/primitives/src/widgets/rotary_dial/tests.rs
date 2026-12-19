use core::f32::consts::{FRAC_PI_2, PI, TAU};

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NV_POINTER_TYPE_TOUCH,
    NodeId, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_gestures::AngularDragPhase;
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, PointerCaptureMode, TouchAction};
use nativeview_tables::LayoutDirection;
use nativeview_view::{AnyView, ReactiveSurface};

use super::*;

#[test]
fn mapping_and_keyboard_stepping_handle_bounded_unbounded_and_rtl() {
    let map = RotaryDialMapping {
        min: 0.0,
        max: 100.0,
        step: 5.0,
        detent_count: Some(20),
        ..RotaryDialMapping::default()
    };
    assert_eq!(map.angle_for_value(0.0), map.start_rad());
    assert!((map.angle_for_value(100.0) - map.end_rad()).abs() < 1e-5);
    assert_eq!(map.value_for_angle(map.start_rad()), 0.0);
    assert_eq!(map.value_for_angle(map.mid_rad()), 50.0);
    assert_eq!(map.value_for_angle(map.end_rad()), 100.0);
    assert_eq!(map.step_by(20.0, 1), 25.0);
    assert_eq!(map.step_by(20.0, -5), 0.0);

    // LTR vs RTL horizontal arrows, vertical arrows never mirror.
    assert_eq!(parse_rotary_dial_key("ArrowRight", false, 5), Some(RotaryDialKeyAction::Steps(1)));
    assert_eq!(parse_rotary_dial_key("ArrowRight", true, 5), Some(RotaryDialKeyAction::Steps(-1)));
    assert_eq!(parse_rotary_dial_key("ArrowLeft", true, 5), Some(RotaryDialKeyAction::Steps(1)));
    assert_eq!(parse_rotary_dial_key("ArrowUp", true, 5), Some(RotaryDialKeyAction::Steps(1)));
    assert_eq!(parse_rotary_dial_key("PageUp", false, 5), Some(RotaryDialKeyAction::Steps(5)));
    assert_eq!(parse_rotary_dial_key("Home", false, 5), Some(RotaryDialKeyAction::ToMin));
    assert_eq!(parse_rotary_dial_key("End", false, 5), Some(RotaryDialKeyAction::ToMax));

    // Unbounded mode maps multi-turn angles without clamping.
    let unb = RotaryDialMapping {
        unbounded: true,
        value_per_turn: 360.0,
        step: 0.0,
        detent_count: Some(24),
        ..RotaryDialMapping::default()
    };
    assert!((unb.value_for_angle(2.5 * TAU) - 900.0).abs() < 1e-2);
    assert!((unb.angle_for_value(-720.0) + 2.0 * TAU).abs() < 1e-4);
}

#[test]
fn headless_root_emits_aria_slider_handles_keyboard_and_circular_drag() {
    let observed_val = std::rc::Rc::new(std::cell::Cell::new(25.0_f64));
    let observed_val_cb = std::rc::Rc::clone(&observed_val);
    let detents = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i32>::new()));
    let detents_cb = std::rc::Rc::clone(&detents);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let value_sig = LocalSignal::new(25.0_f64);
        let detents_cb = std::rc::Rc::clone(&detents_cb);
        let observed_val_cb = std::rc::Rc::clone(&observed_val_cb);
        Root::builder()
            .value(move || Some(value_sig.get()))
            .min(0.0)
            .max(100.0)
            .step(5.0)
            .page_steps(4)
            .detent_count(Some(20))
            .rubber_band(true)
            .fallback_size(200.0)
            .accessibility_label("Savings target")
            .value_text(move || Some(Cow::Owned(format!("£{:.0}", value_sig.get()))))
            .on_value_change(move |v| {
                observed_val_cb.set(v);
                value_sig.set(v);
            })
            .on_detent(move |d| detents_cb.borrow_mut().push(d))
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    let node = surface.store().children(NodeId::ROOT)[0];
    let a11y = surface.store().try_row::<Accessibility>(node).expect("a11y row");
    assert_eq!(a11y.role(), Some(AriaRole::Slider));
    assert_eq!(a11y.value_min(), Some(0.0));
    assert_eq!(a11y.value_max(), Some(100.0));
    assert_eq!(a11y.value_now(), Some(25.0));
    assert_eq!(a11y.value_text(), "£25");

    let inter = surface.store().try_row::<Interaction>(node).expect("interaction row");
    assert_eq!(inter.touch_action(), TouchAction::NONE);
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
    assert!(inter.focusable());

    // Keyboard stepping: ArrowUp (+5 → 30), PageUp (+20 → 50), End (→ 100), Home (→ 0).
    let send_key = |s: &mut ReactiveSurface, key: &str| {
        let mut b = EventBatchBuf::with_capacity(4, 256);
        b.push_key(
            InteractionEvent::KeyDown,
            KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(100_000),
                key,
                code: key,
                flags: EventFlags::EMPTY,
                key_code: 0,
            },
        );
        let _ = s.dispatch_events(b.as_validated());
        let _ = s.reconcile(FrameId(2));
    };

    send_key(&mut surface, "ArrowUp");
    assert_eq!(observed_val.get(), 30.0);
    send_key(&mut surface, "PageUp");
    assert_eq!(observed_val.get(), 50.0);
    send_key(&mut surface, "End");
    assert_eq!(observed_val.get(), 100.0);
    send_key(&mut surface, "Home");
    assert_eq!(observed_val.get(), 0.0);

    // Circular drag clockwise across ±π seam (~135° → 315° = +180° = +2/3 of 270° → ~65).
    let mut batch = EventBatchBuf::with_capacity(32, 2048);
    let push_pt = |b: &mut EventBatchBuf, ev: InteractionEvent, ms: u64, theta: f32, buttons: u16| {
        let (sin, cos) = theta.sin_cos();
        let nx = 0.5 + 0.35 * cos;
        let ny = 0.5 + 0.35 * sin;
        b.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(ms * 1_000),
            event: ev,
            x: nx * 200.0,
            y: ny * 200.0,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags: EventFlags::TARGET_LOCAL_NORM,
            norm: Some((nx, ny)),
        });
    };
    let start = DEFAULT_DIAL_START_ANGLE_RAD;
    push_pt(&mut batch, InteractionEvent::PointerDown, 100, start, 1);
    for i in 1..=12u64 {
        let theta = start + (i as f32 / 12.0) * PI;
        push_pt(&mut batch, InteractionEvent::PointerMove, 100 + i * 25, theta, 1);
    }
    push_pt(&mut batch, InteractionEvent::PointerUp, 550, start + PI, 0);
    let _ = surface.dispatch_events(batch.as_validated());
    let mut now = 566u64;
    for _ in 0..120 {
        if surface.tick_demand(now) == TickDemand::Idle {
            break;
        }
        let _ = surface.tick(now);
        now += 16;
    }
    let _ = surface.reconcile(FrameId(3));

    assert!(
        observed_val.get() >= 60.0 && observed_val.get() <= 75.0,
        "expected value near 65 after 180° clockwise drag across ±π, got {}",
        observed_val.get()
    );
    assert!(!detents.borrow().is_empty(), "expected detent crossings during drag");
    let a11y2 = surface.store().try_row::<Accessibility>(node).expect("a11y");
    assert_eq!(a11y2.value_now(), Some(observed_val.get() as f32));
}

#[test]
fn rtl_keyboard_mirrors_horizontal_arrows_and_reduced_motion_snaps_instantly() {
    let observed_val = std::rc::Rc::new(std::cell::Cell::new(50.0_f64));
    let observed_val_cb = std::rc::Rc::clone(&observed_val);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let value_sig = LocalSignal::new(50.0_f64);
        let observed_val_cb = std::rc::Rc::clone(&observed_val_cb);
        Root::builder()
            .value(move || Some(value_sig.get()))
            .min(0.0)
            .max(100.0)
            .step(10.0)
            .direction(Some(LayoutDirection::Rtl))
            .reduced_motion(Some(true))
            .on_value_change(move |v| {
                observed_val_cb.set(v);
                value_sig.set(v);
            })
            .children(AnyView::empty())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];

    let mut b = EventBatchBuf::with_capacity(4, 256);
    b.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(10_000),
            key: "ArrowRight",
            code: "ArrowRight",
            flags: EventFlags::EMPTY,
            key_code: 0,
        },
    );
    let _ = surface.dispatch_events(b.as_validated());
    assert_eq!(observed_val.get(), 40.0, "RTL ArrowRight must decrement");

    // Fast flick under reduced_motion must settle with Idle tick demand immediately.
    let mut drag = EventBatchBuf::with_capacity(16, 1024);
    for (i, theta) in [0.0_f32, 0.25, 0.5, 0.75, 1.0].into_iter().enumerate() {
        let (sin, cos) = theta.sin_cos();
        let nx = 0.5 + 0.35 * cos;
        let ny = 0.5 + 0.35 * sin;
        let ev = if i == 0 {
            InteractionEvent::PointerDown
        } else {
            InteractionEvent::PointerMove
        };
        drag.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs((20 + i as u64 * 8) * 1_000),
            event: ev,
            x: nx * 160.0,
            y: ny * 160.0,
            pointer_id: 1,
            buttons: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags: EventFlags::TARGET_LOCAL_NORM,
            norm: Some((nx, ny)),
        });
    }
    let (sin, cos) = (1.0_f32).sin_cos();
    drag.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(60_000),
        event: InteractionEvent::PointerUp,
        x: (0.5 + 0.35 * cos) * 160.0,
        y: (0.5 + 0.35 * sin) * 160.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::TARGET_LOCAL_NORM,
        norm: Some((0.5 + 0.35 * cos, 0.5 + 0.35 * sin)),
    });
    let _ = surface.dispatch_events(drag.as_validated());
    assert_eq!(surface.tick_demand(76), TickDemand::Idle);
    assert!(observed_val.get() > 40.0);
    let _ = (FRAC_PI_2, AngularDragPhase::Idle);
}
