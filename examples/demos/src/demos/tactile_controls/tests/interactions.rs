//! Edge-case interaction tests: RTL mirroring, mid-flight grab preservation, reduced-motion
//! overrides, quantized initial values, and studio bar APG roving arrow-key navigation.

use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, InteractionEvent, SurfaceId};
use nativeview_haptics::{HapticTrigger, ImpactStyle, PressHaptic, node_haptic_for};
use nativeview_motion::MotionValues;
use nativeview_motion::value::provide_motion_values;
use nativeview_shader::ShaderUniformValue;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{Accessibility, AriaTriState, Interaction, register_core_tables};
use nativeview_view::{Node, ReactiveSurface, TypedEventModifier};

use super::super::shaders::TACTILE_ACCENT_DEFAULT;
use super::super::stage::provide_tactile_stage;
use super::super::{
    KnurledKnob, MechanicalToggle, MixerFader, PillSwitch, ThermostatDial, view,
};
use super::{
    dispatch_key, dispatch_press, dispatch_press_at, drag_horizontal, find_by_test_id,
    push_pointer, read_authored_shader_uniform, read_effective_shader_float,
};

#[test]
fn rtl_switch_drag_direction_and_mid_flight_grab_preserve_physics() {
    register_core_tables();

    // 1. RTL drag direction: PillSwitch mirrors horizontally (drag RIGHT turns ON -> OFF),
    //    while MechanicalToggle stays physically unmirrored (drag LEFT turns ON -> OFF).
    let rtl_values = MotionValues::new();
    let mut rtl_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(rtl_values);
        let _ = provide_tactile_stage(0.0, Some(false), TACTILE_ACCENT_DEFAULT);
        Node::new().children((
            MechanicalToggle::builder()
                .test_id("rtl-toggle")
                .default_checked(true)
                .direction(Some(LayoutDirection::Rtl))
                .size_px(210.0)
                .build(),
            PillSwitch::builder()
                .test_id("rtl-pill")
                .default_checked(true)
                .direction(Some(LayoutDirection::Rtl))
                .size_px(210.0)
                .build(),
        ))
    });
    rtl_surface.reconcile(FrameId(1));

    assert!(
        matches!(
            read_authored_shader_uniform(&rtl_surface, "tactile-pill-switch-shader", "uLightDir"),
            Some(ShaderUniformValue::Vec2([lx, _])) if lx > 0.0
        ),
        "PillSwitch must counter-flip uLightDir.x under RTL mirroring"
    );
    assert!(
        matches!(
            read_authored_shader_uniform(
                &rtl_surface,
                "tactile-mechanical-toggle-shader",
                "uLightDir"
            ),
            Some(ShaderUniformValue::Vec2([lx, _])) if lx < 0.0
        ),
        "MechanicalToggle must keep unmirrored world uLightDir.x in RTL"
    );

    let rtl_pill = find_by_test_id(&rtl_surface, "rtl-pill");
    let rtl_toggle = find_by_test_id(&rtl_surface, "rtl-toggle");

    // PillSwitch (mirrored in RTL): dragging RIGHT moves from visual ON (left) toward OFF (right).
    drag_horizontal(&mut rtl_surface, rtl_pill, 100, 60.0, 140.0, 2);
    assert_eq!(
        rtl_surface
            .store()
            .try_row::<Accessibility>(rtl_pill)
            .and_then(|r| r.checked()),
        Some(AriaTriState::False),
        "dragging mirrored RTL PillSwitch right must commit OFF"
    );

    // MechanicalToggle (unmirrored in RTL): dragging RIGHT keeps physical ON, dragging LEFT commits OFF.
    drag_horizontal(&mut rtl_surface, rtl_toggle, 200, 60.0, 140.0, 3);
    assert_eq!(
        rtl_surface
            .store()
            .try_row::<Accessibility>(rtl_toggle)
            .and_then(|r| r.checked()),
        Some(AriaTriState::True),
        "dragging unmirrored RTL MechanicalToggle right must stay ON"
    );
    drag_horizontal(&mut rtl_surface, rtl_toggle, 300, 140.0, 60.0, 4);
    assert_eq!(
        rtl_surface
            .store()
            .try_row::<Accessibility>(rtl_toggle)
            .and_then(|r| r.checked()),
        Some(AriaTriState::False),
        "dragging unmirrored RTL MechanicalToggle left must commit OFF"
    );

    // 2. Mid-flight grab preservation: grabbing PillSwitch mid-spring-flight continues from live
    //    progress_mv instead of snapping/teleporting to the binary target checked state.
    let mid_values = MotionValues::new();
    let mut mid_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(mid_values);
        let _ = provide_tactile_stage(0.0, Some(false), TACTILE_ACCENT_DEFAULT);
        PillSwitch::builder()
            .test_id("mid-pill")
            .default_checked(false)
            .size_px(210.0)
            .build()
    });
    mid_surface.reconcile(FrameId(1));
    let mid_pill = find_by_test_id(&mid_surface, "mid-pill");

    // Flip false -> true and advance 3 ticks (~50 ms physics) so the puck is strictly mid-flight.
    dispatch_press_at(&mut mid_surface, mid_pill, 10, 2);
    for _ in 0..3 {
        let _ = mid_values.tick(1.0 / 60.0);
    }
    let mid_progress =
        read_effective_shader_float(&mid_surface, mid_values, "tactile-pill-switch-shader", "uProgress");
    assert!(
        mid_progress > 0.10 && mid_progress < 0.70,
        "expected mid-flight puck progress in (0.10, 0.70), got {mid_progress}"
    );

    // Grab mid-flight and move slightly right (+8 px > 6 px drag slop): must advance smoothly
    // from `mid_progress`, NOT snap to `1.0 + 8 / travel`.
    let mut grab = EventBatchBuf::with_capacity(4, 256);
    push_pointer(&mut grab, mid_pill, InteractionEvent::PointerDown, 80, 100.0, 100.0, 1, None);
    push_pointer(&mut grab, mid_pill, InteractionEvent::PointerMove, 96, 108.0, 100.0, 1, None);
    let _ = mid_surface.dispatch_events(grab.as_validated());
    let _ = mid_surface.reconcile(FrameId(3));

    let grabbed_progress =
        read_effective_shader_float(&mid_surface, mid_values, "tactile-pill-switch-shader", "uProgress");
    let expected = mid_progress + 8.0 / (210.0 * 0.255);
    assert!(
        (grabbed_progress - expected).abs() < 0.05 && grabbed_progress < 0.85,
        "mid-flight grab snapped instead of preserving live progress: mid={mid_progress}, got={grabbed_progress}, expected={expected}"
    );
}

#[test]
fn reduced_motion_override_and_initial_quantized_controls_work() {
    register_core_tables();
    let values = MotionValues::new();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        let stage = provide_tactile_stage(0.0, Some(false), TACTILE_ACCENT_DEFAULT);
        let snap_btn = Node::new()
            .test_id("q-snap-3d")
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| {
                    stage.set_reduced_motion_override(Some(true));
                    stage.set_tilted(true);
                }),
            });
        Node::new().children((
            snap_btn,
            KnurledKnob::builder()
                .test_id("q-knob")
                .min(-12.0)
                .max(12.0)
                .step(0.5)
                .default_value(2.6)
                .build(),
            ThermostatDial::builder()
                .test_id("q-thermo")
                .default_value(40.0)
                .build(),
            MixerFader::builder()
                .test_id("q-fader")
                .min(-24.0)
                .max(6.0)
                .step(1.0)
                .default_value(10.0)
                .build(),
        ))
    });
    surface.reconcile(FrameId(1));

    let knob = find_by_test_id(&surface, "q-knob");
    let thermo = find_by_test_id(&surface, "q-thermo");
    let fader = find_by_test_id(&surface, "q-fader");
    let snap_btn = find_by_test_id(&surface, "q-snap-3d");

    assert_eq!(
        surface.store().try_row::<Accessibility>(knob).map(|r| r.value_text()),
        Some("2.5"),
        "KnurledKnob initial value_text must quantize and omit '%' outside 0..100"
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(thermo).map(|r| r.value_text()),
        Some("32°"),
        "ThermostatDial initial value_text must clamp/quantize to max 32°"
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(fader).map(|r| r.value_text()),
        Some("6"),
        "MixerFader initial value_text must clamp/quantize to max 6"
    );
    assert_eq!(
        node_haptic_for(surface.store(), fader, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Medium)),
        "MixerFader initialized at quantized boundary must set Medium boundary haptic immediately"
    );

    // Enabling stage reduced_motion_override inside the reactive runtime must snap stage
    // MotionValue param overrides on reconcile with zero animation ticks.
    dispatch_press(&mut surface, snap_btn, 2);
    let snapped_tilt =
        read_effective_shader_float(&surface, values, "tactile-knurled-knob-shader", "uTilt");
    assert!(
        snapped_tilt > 0.99,
        "reduced_motion_override(Some(true)) must snap uTilt to 1.0 without spring frames, got {snapped_tilt}"
    );
}

#[test]
fn studio_control_bar_supports_apg_arrow_navigation() {
    register_core_tables();
    let values = MotionValues::new();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        view()
    });
    surface.reconcile(FrameId(1));

    let btn_flat = find_by_test_id(&surface, "tactile-angle-flat");
    let btn_3d = find_by_test_id(&surface, "tactile-angle-3d");
    let btn_light = find_by_test_id(&surface, "tactile-studio-light");
    let btn_dark = find_by_test_id(&surface, "tactile-studio-dark");
    let acc_vermilion = find_by_test_id(&surface, "tactile-accent-vermilion");
    let acc_amber = find_by_test_id(&surface, "tactile-accent-amber");
    let acc_emerald = find_by_test_id(&surface, "tactile-accent-emerald");

    // Angle TabList: starts 3D, ArrowLeft flips to Flat.
    dispatch_key(&mut surface, btn_3d, "ArrowLeft", 2);
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(btn_flat)
            .and_then(|r| r.selected()),
        Some(AriaTriState::True),
        "ArrowLeft on 3D tab must select Flat"
    );

    // Polarity TabList: starts Light, ArrowRight flips to Dark.
    dispatch_key(&mut surface, btn_light, "ArrowRight", 3);
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(btn_dark)
            .and_then(|r| r.selected()),
        Some(AriaTriState::True),
        "ArrowRight on Light tab must select Dark"
    );

    // Accent RadioGroup: ArrowRight advances Vermilion -> Amber; ArrowLeft wraps Vermilion -> Emerald.
    dispatch_key(&mut surface, acc_vermilion, "ArrowRight", 4);
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(acc_amber)
            .and_then(|r| r.checked()),
        Some(AriaTriState::True),
        "ArrowRight on Vermilion radio must select Amber"
    );
    dispatch_key(&mut surface, acc_vermilion, "ArrowLeft", 5);
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(acc_emerald)
            .and_then(|r| r.checked()),
        Some(AriaTriState::True),
        "ArrowLeft on Vermilion radio must wrap to Emerald"
    );
}
