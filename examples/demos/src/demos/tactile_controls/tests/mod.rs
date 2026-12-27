use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput,
    NV_POINTER_TYPE_TOUCH, NodeId, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_haptics::{
    HapticTrigger, HapticsService, ImpactStyle, InteractionHaptic, MemoryHaptics, PressHaptic,
    RecordedHaptic, node_haptic_for,
};
use nativeview_reactive::provide_context;
use nativeview_shader::{Shader, ShaderUniformValue, ShaderUniforms};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, Interaction, Overflow, Visual,
    register_core_tables,
};
use nativeview_ui::parts::LayoutRect;
use nativeview_view::{Node, ReactiveSurface, TypedEventModifier};

use super::controls::clock::{decompose_clock_hands, format_clock_time};
use super::controls::rotary::thermostat_oled_projection;
use super::controls::switches::{resolve_switch_drag_commit, rubber_band_switch_progress};
use super::shaders::TACTILE_ACCENT_DEFAULT;
use super::stage::{
    TACTILE_ACCENTS, format_range_value_text, lerp_color, provide_tactile_stage,
};
use super::{
    INITIAL_CLOCK_SECONDS, KnurledKnob, MechanicalToggle, MixerFader, PillSwitch, ThermostatDial,
    preview, studio_cell_size, view,
};

#[cfg(not(target_arch = "wasm32"))]
mod skia_contact_sheet;

fn find_by_test_id(surface: &ReactiveSurface, id: &str) -> NodeId {
    let store = surface.store();
    let found = store.live_nodes().find(|&n| {
        store
            .try_row::<DebugId>(n)
            .is_some_and(|d| d.test_id() == id)
    });
    assert!(found.is_some(), "missing node with test_id='{id}'");
    found.unwrap_or(NodeId::ROOT)
}

fn read_shader_uniform(surface: &ReactiveSurface, test_id: &str, name: &str) -> ShaderUniformValue {
    let node = find_by_test_id(surface, test_id);
    let row = surface
        .store()
        .try_row::<Shader>(node)
        .expect("shader row on test_id");
    let uview = surface
        .store()
        .resource::<ShaderUniforms>(row.uniforms())
        .expect("shader uniforms resource");
    uview.get(name).expect("expected shader uniform")
}

fn read_shader_float(surface: &ReactiveSurface, test_id: &str, name: &str) -> f32 {
    match read_shader_uniform(surface, test_id, name) {
        ShaderUniformValue::Float(v) => v,
        other => {
            assert!(
                matches!(other, ShaderUniformValue::Float(_)),
                "expected Float uniform '{name}', got {other:?}"
            );
            0.0
        }
    }
}

fn dispatch_key(surface: &mut ReactiveSurface, node: NodeId, key: &str, frame: u64) {
    let mut batch = EventBatchBuf::with_capacity(4, 256);
    batch.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(frame * 16_000),
            key,
            code: key,
            flags: EventFlags::EMPTY,
            key_code: 0,
        },
    );
    let _ = surface.dispatch_events(batch.as_validated());
    let _ = surface.reconcile(FrameId(frame));
}

fn dispatch_press_at(surface: &mut ReactiveSurface, node: NodeId, ms: u64, frame: u64) {
    let mut batch = EventBatchBuf::with_capacity(4, 256);
    batch.push_press(SurfaceId::ROOT, node, TimestampUs(ms * 1_000), 12.0, 12.0);
    let _ = surface.dispatch_events(batch.as_validated());
    let _ = surface.reconcile(FrameId(frame));
}

fn dispatch_press(surface: &mut ReactiveSurface, node: NodeId, frame: u64) {
    dispatch_press_at(surface, node, frame * 16, frame);
}

#[allow(clippy::too_many_arguments)]
fn push_pointer(
    batch: &mut EventBatchBuf,
    node: NodeId,
    event: InteractionEvent,
    ms: u64,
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
    batch.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(ms * 1_000),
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

fn drag_horizontal(
    surface: &mut ReactiveSurface,
    node: NodeId,
    start_ms: u64,
    x0: f32,
    x1: f32,
    frame: u64,
) {
    let mid = x0 + (x1 - x0) * 0.5;
    let mut batch = EventBatchBuf::with_capacity(8, 512);
    push_pointer(&mut batch, node, InteractionEvent::PointerDown, start_ms, x0, 100.0, 1, None);
    push_pointer(&mut batch, node, InteractionEvent::PointerMove, start_ms + 16, mid, 100.0, 1, None);
    push_pointer(&mut batch, node, InteractionEvent::PointerMove, start_ms + 32, x1, 100.0, 1, None);
    push_pointer(&mut batch, node, InteractionEvent::PointerUp, start_ms + 48, x1, 100.0, 0, None);
    let _ = surface.dispatch_events(batch.as_validated());
    let _ = surface.reconcile(FrameId(frame));
}

#[test]
fn pure_helpers_cover_oled_projection_clock_switch_and_layout_edges() {
    // Thermostat OLED projection: flat (tilt=0) is dead center, 3D (tilt=1) shifts upward & foreshortens.
    let (ty0, sx0, sy0) = thermostat_oled_projection(0.0, 0.0, 210.0);
    assert!(ty0.abs() < 1e-4 && (sx0 - 1.0).abs() < 0.03 && (sy0 - 1.0).abs() < 0.03);
    let (ty1, sx1, sy1) = thermostat_oled_projection(1.0, 0.0, 210.0);
    assert!(ty1 < -4.0 && ty1 > -14.0, "unexpected angled OLED shift {ty1}");
    assert!(sy1 < sx1 * 0.88 && sy1 > 0.72, "unexpected foreshortening sy={sy1}");
    assert_eq!(thermostat_oled_projection(f32::NAN, 0.0, 210.0), (0.0, 1.0, 1.0));
    assert_eq!(thermostat_oled_projection(1.0, 0.0, 0.0), (0.0, 1.0, 1.0));

    // Analog clock hand decomposition & time formatting (including negative wrap & 12 o'clock).
    let (h, m, s) = decompose_clock_hands(INITIAL_CLOCK_SECONDS, false);
    assert!((h - 10.158_334).abs() < 1e-3 && (m - 9.5).abs() < 1e-3 && (s - 30.0).abs() < 1e-3);
    assert_eq!(format_clock_time(INITIAL_CLOCK_SECONDS), "10:09:30");
    assert_eq!(format_clock_time(0.0), "12:00:00");
    assert_eq!(format_clock_time(-60.0), "11:59:00");
    let (_, _, stepped_s) = decompose_clock_hands(INITIAL_CLOCK_SECONDS + 0.75, true);
    assert!((stepped_s - 30.0).abs() < 1e-4);

    // Range value_text formatting appends '%' only for [0, 100].
    assert_eq!(format_range_value_text(72.0, 0.0, 100.0, 1.0), "72%");
    assert_eq!(format_range_value_text(3.0, -12.0, 12.0, 1.0), "3");
    assert_eq!(format_range_value_text(2.5, 0.0, 10.0, 0.5), "2.5");
    assert_eq!(format_range_value_text(-0.0, -10.0, 10.0, 1.0), "0");

    // Switch drag rubber-band and flick commit decisions.
    assert!((rubber_band_switch_progress(0.5, 0.1) - 0.5).abs() < 1e-5);
    assert!(rubber_band_switch_progress(2.0, 0.1) > 1.0 && rubber_band_switch_progress(2.0, 0.1) < 1.1);
    assert!(rubber_band_switch_progress(-1.5, 0.1) < 0.0 && rubber_band_switch_progress(-1.5, 0.1) > -0.1);
    assert!(resolve_switch_drag_commit(0.6, 0.0));
    assert!(!resolve_switch_drag_commit(0.4, 0.0));
    assert!(resolve_switch_drag_commit(0.35, 3.5));
    assert!(!resolve_switch_drag_commit(0.65, -3.5));

    // Responsive cell sizing and color interpolation.
    let wide = studio_cell_size(Some(LayoutRect { x: 0.0, y: 0.0, width: 920.0, height: 560.0 }));
    let phone = studio_cell_size(Some(LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 844.0 }));
    assert!(wide >= 190.0 && wide <= 210.0);
    assert!(phone >= 146.0 && phone <= 184.0);
    assert_eq!(
        lerp_color(ColorRgba::rgb(0, 0, 0), ColorRgba::rgb(100, 200, 50), 0.5),
        ColorRgba::rgb(50, 100, 25)
    );
}

#[test]
fn preview_and_view_mount_all_six_controls_with_accessible_roles_and_shaders() {
    register_core_tables();

    let mut prev_surface = ReactiveSurface::new(SurfaceId::ROOT, preview);
    prev_surface.reconcile(FrameId(1));
    let prev_shaders = prev_surface
        .store()
        .live_nodes()
        .filter(|&n| prev_surface.store().has::<Shader>(n))
        .count();
    assert_eq!(prev_shaders, 6, "preview card must mount all 6 tactile shaders");

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, view);
    surface.reconcile(FrameId(1));
    let store = surface.store();

    let live_shaders = store
        .live_nodes()
        .filter(|&n| store.has::<Shader>(n))
        .count();
    assert_eq!(live_shaders, 6, "live studio showcase must mount all 6 tactile shaders");

    // Stage enables vertical scrolling so landscape phones and narrow split-views never clip.
    let stage_node = find_by_test_id(&surface, "tactile-controls-stage");
    let stage_vis = store.try_row::<Visual>(stage_node).expect("stage visual");
    assert_eq!(stage_vis.overflow_y(), Overflow::Auto);

    // Accent picker container exposes WAI-ARIA RadioGroup role.
    let accent_group = find_by_test_id(&surface, "tactile-accent-group");
    let accent_a11y = store
        .try_row::<Accessibility>(accent_group)
        .expect("accent group a11y");
    assert_eq!(accent_a11y.role(), Some(AriaRole::RadioGroup));

    // Verify canonical ARIA roles and initial accessible values across all 6 controls.
    let clock = find_by_test_id(&surface, "tactile-analog-clock");
    let knob = find_by_test_id(&surface, "tactile-knurled-knob");
    let fader = find_by_test_id(&surface, "tactile-mixer-fader");
    let thermo = find_by_test_id(&surface, "tactile-thermostat-dial");
    let toggle = find_by_test_id(&surface, "tactile-mechanical-toggle");
    let pill = find_by_test_id(&surface, "tactile-pill-switch");

    let clock_a11y = store.try_row::<Accessibility>(clock).expect("clock a11y");
    assert_eq!(clock_a11y.role(), Some(AriaRole::Slider));
    assert_eq!(clock_a11y.value_text(), "10:09:30");
    assert_eq!(
        clock_a11y.hint(),
        "Drag bezel or use arrow keys to adjust clock"
    );
    assert_eq!(clock_a11y.value_min(), Some(0.0));
    assert_eq!(clock_a11y.value_max(), Some(43_200.0));
    assert_eq!(clock_a11y.value_now(), Some(INITIAL_CLOCK_SECONDS));

    let knob_a11y = store.try_row::<Accessibility>(knob).expect("knob a11y");
    assert_eq!(knob_a11y.role(), Some(AriaRole::Slider));
    assert_eq!(knob_a11y.value_now(), Some(72.0));
    assert_eq!(knob_a11y.value_text(), "72%");

    let fader_a11y = store.try_row::<Accessibility>(fader).expect("fader a11y");
    assert_eq!(fader_a11y.role(), Some(AriaRole::Slider));
    assert_eq!(fader_a11y.value_now(), Some(78.0));
    assert_eq!(fader_a11y.value_text(), "78%");

    let thermo_a11y = store.try_row::<Accessibility>(thermo).expect("thermo a11y");
    assert_eq!(thermo_a11y.role(), Some(AriaRole::Slider));
    assert_eq!(thermo_a11y.value_now(), Some(24.0));
    assert_eq!(thermo_a11y.value_text(), "24°");

    let toggle_a11y = store.try_row::<Accessibility>(toggle).expect("toggle a11y");
    assert_eq!(toggle_a11y.role(), Some(AriaRole::Switch));
    assert_eq!(toggle_a11y.checked(), Some(AriaTriState::True));
    assert_eq!(
        node_haptic_for(store, toggle, HapticTrigger::PressActivate),
        None,
        "MechanicalToggle must fire toggle haptics inside commit_checked, not PressActivate"
    );

    let pill_a11y = store.try_row::<Accessibility>(pill).expect("pill a11y");
    assert_eq!(pill_a11y.role(), Some(AriaRole::Switch));
    assert_eq!(pill_a11y.checked(), Some(AriaTriState::True));
    assert_eq!(
        node_haptic_for(store, pill, HapticTrigger::PressActivate),
        None,
        "PillSwitch must fire toggle haptics inside commit_checked, not PressActivate"
    );
}

#[test]
fn interactive_keyboard_pointer_drag_haptics_and_stage_controls_work() {
    register_core_tables();
    let haptics = Arc::new(MemoryHaptics::new());
    let haptics_for_mount = Arc::clone(&haptics);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(Arc::new(HapticsService::new(Arc::clone(&haptics_for_mount))));
        view()
    });
    surface.reconcile(FrameId(1));

    let knob = find_by_test_id(&surface, "tactile-knurled-knob");
    let thermo = find_by_test_id(&surface, "tactile-thermostat-dial");
    let fader = find_by_test_id(&surface, "tactile-mixer-fader");
    let toggle = find_by_test_id(&surface, "tactile-mechanical-toggle");
    let pill = find_by_test_id(&surface, "tactile-pill-switch");
    let clock = find_by_test_id(&surface, "tactile-analog-clock");

    // 1. Keyboard stepping on knob, thermostat, fader, and clock.
    dispatch_key(&mut surface, knob, "ArrowUp", 2);
    assert_eq!(
        surface.store().try_row::<Accessibility>(knob).expect("knob").value_now(),
        Some(73.0)
    );

    dispatch_key(&mut surface, thermo, "ArrowUp", 3);
    let t_row = surface.store().try_row::<Accessibility>(thermo).expect("thermo");
    assert_eq!(t_row.value_now(), Some(25.0));
    assert_eq!(t_row.value_text(), "25°");

    dispatch_key(&mut surface, fader, "Home", 4);
    assert_eq!(
        surface.store().try_row::<Accessibility>(fader).expect("fader").value_now(),
        Some(0.0)
    );
    assert!(
        haptics.log().contains(&RecordedHaptic::Impact(ImpactStyle::Medium)),
        "reaching fader boundary must trigger medium impact haptic"
    );

    dispatch_key(&mut surface, clock, "ArrowRight", 5);
    assert_eq!(
        surface.store().try_row::<Accessibility>(clock).expect("clock").value_text(),
        "10:10:30",
        "ArrowRight on AnalogClock must advance value_text by +1 minute"
    );

    // 2. Press toggle on MechanicalToggle flips checked from true -> false with ToggleOff haptic.
    let before_toggle = haptics.log().len();
    dispatch_press(&mut surface, toggle, 6);
    assert_eq!(
        surface.store().try_row::<Accessibility>(toggle).expect("toggle").checked(),
        Some(AriaTriState::False)
    );
    assert_eq!(
        &haptics.log()[before_toggle..],
        &[RecordedHaptic::Interaction(InteractionHaptic::ToggleOff)]
    );

    // 3. Horizontal drag-to-flip on PillSwitch (true -> false) followed by synthetic Press must
    // NOT double-toggle and must fire exactly ONE ToggleOff haptic (zero opposite ToggleOn).
    let before_drag = haptics.log().len();
    drag_horizontal(&mut surface, pill, 100, 140.0, 30.0, 7);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).expect("pill").checked(),
        Some(AriaTriState::False),
        "dragging PillSwitch left must commit OFF"
    );

    // Synthetic Press arriving 12 ms after PointerUp (148 ms -> 160 ms) is suppressed.
    dispatch_press_at(&mut surface, pill, 160, 8);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).expect("pill").checked(),
        Some(AriaTriState::False),
        "synthetic Press after drag commit must not double-toggle switch"
    );
    let drag_slice = haptics.log();
    let drag_events = &drag_slice[before_drag..];
    assert_eq!(
        drag_events
            .iter()
            .filter(|h| **h == RecordedHaptic::Interaction(InteractionHaptic::ToggleOff))
            .count(),
        1,
        "drag+synthetic Press must fire exactly one ToggleOff haptic, got {drag_events:?}"
    );
    assert_eq!(
        drag_events
            .iter()
            .filter(|h| **h == RecordedHaptic::Interaction(InteractionHaptic::ToggleOn))
            .count(),
        0,
        "drag+synthetic Press must never fire an opposite ToggleOn haptic, got {drag_events:?}"
    );

    // Dragging back ON with NO immediate synthetic Press (simulating release outside control):
    // a genuine Press arriving > 120 ms later (248 ms -> 450 ms) must NOT stay suppressed.
    drag_horizontal(&mut surface, pill, 200, 30.0, 140.0, 9);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).expect("pill").checked(),
        Some(AriaTriState::True)
    );
    dispatch_press_at(&mut surface, pill, 450, 10);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).expect("pill").checked(),
        Some(AriaTriState::False),
        "stale post-drag suppression must expire so a later genuine Press toggles cleanly"
    );

    // 4. TactileStage bar: starts in 3D view; toggle Flat, dark studio, and cobalt accent, then back to 3D!
    let btn_flat = find_by_test_id(&surface, "tactile-angle-flat");
    let btn_3d = find_by_test_id(&surface, "tactile-angle-3d");
    let btn_dark = find_by_test_id(&surface, "tactile-studio-dark");
    let btn_cobalt = find_by_test_id(&surface, "tactile-accent-cobalt");
    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_3d).expect("3d tab").selected(),
        Some(AriaTriState::True),
        "studio showcase should default to angled 3D perspective"
    );
    assert!(
        matches!(
            read_shader_uniform(&surface, "tactile-knurled-knob-shader", "uTilt"),
            ShaderUniformValue::Float(tilt) if tilt > 0.95
        ),
        "initial uTilt must start at ~1.0 in 3D mode"
    );

    dispatch_press(&mut surface, btn_flat, 11);
    dispatch_press(&mut surface, btn_dark, 12);
    dispatch_press(&mut surface, btn_cobalt, 13);

    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_flat).expect("flat tab").selected(),
        Some(AriaTriState::True)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_dark).expect("dark tab").selected(),
        Some(AriaTriState::True)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_cobalt).expect("cobalt radio").checked(),
        Some(AriaTriState::True)
    );

    // Step animation frames so studio springs settle to Flat / Dark / Cobalt.
    let mut now_ms = 500u64;
    for frame in 14..114u64 {
        let _ = surface.tick(now_ms);
        surface.reconcile(FrameId(frame));
        now_ms += 16;
    }

    assert!(
        matches!(
            read_shader_uniform(&surface, "tactile-knurled-knob-shader", "uTilt"),
            ShaderUniformValue::Float(tilt) if tilt < 0.08
        ),
        "uTilt must animate to ~0.0 in Flat mode"
    );
    assert!(
        matches!(
            read_shader_uniform(&surface, "tactile-knurled-knob-shader", "uDark"),
            ShaderUniformValue::Float(dark) if dark > 0.9
        ),
        "uDark must animate to ~1.0 in Dark mode"
    );
    assert_eq!(
        read_shader_uniform(&surface, "tactile-knurled-knob-shader", "uAccent"),
        ShaderUniformValue::Color(TACTILE_ACCENTS[2].color),
        "uAccent must settle to Cobalt"
    );

    // Toggle back to 3D and verify spring returns to ~1.0.
    dispatch_press(&mut surface, btn_3d, 115);
    for frame in 116..216u64 {
        let _ = surface.tick(now_ms);
        surface.reconcile(FrameId(frame));
        now_ms += 16;
    }
    assert!(
        matches!(
            read_shader_uniform(&surface, "tactile-knurled-knob-shader", "uTilt"),
            ShaderUniformValue::Float(tilt) if tilt > 0.9
        ),
        "uTilt must animate back to ~1.0 in 3D mode"
    );
}

#[test]
fn rtl_switch_drag_direction_and_mid_flight_grab_preserve_physics() {
    register_core_tables();

    // 1. RTL drag direction: PillSwitch mirrors horizontally (drag RIGHT turns ON -> OFF),
    //    while MechanicalToggle stays physically unmirrored (drag LEFT turns ON -> OFF).
    let mut rtl_surface = ReactiveSurface::new(SurfaceId::ROOT, || {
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
            read_shader_uniform(&rtl_surface, "tactile-pill-switch-shader", "uLightDir"),
            ShaderUniformValue::Vec2([lx, _]) if lx > 0.0
        ),
        "PillSwitch must counter-flip uLightDir.x under RTL mirroring"
    );
    assert!(
        matches!(
            read_shader_uniform(&rtl_surface, "tactile-mechanical-toggle-shader", "uLightDir"),
            ShaderUniformValue::Vec2([lx, _]) if lx < 0.0
        ),
        "MechanicalToggle must keep unmirrored world uLightDir.x in RTL"
    );

    let rtl_pill = find_by_test_id(&rtl_surface, "rtl-pill");
    let rtl_toggle = find_by_test_id(&rtl_surface, "rtl-toggle");

    // PillSwitch (mirrored in RTL): dragging RIGHT moves from visual ON (left) toward OFF (right).
    drag_horizontal(&mut rtl_surface, rtl_pill, 100, 60.0, 140.0, 2);
    assert_eq!(
        rtl_surface.store().try_row::<Accessibility>(rtl_pill).expect("rtl pill").checked(),
        Some(AriaTriState::False),
        "dragging mirrored RTL PillSwitch right must commit OFF"
    );

    // MechanicalToggle (unmirrored in RTL): dragging RIGHT keeps physical ON, dragging LEFT commits OFF.
    drag_horizontal(&mut rtl_surface, rtl_toggle, 200, 60.0, 140.0, 3);
    assert_eq!(
        rtl_surface.store().try_row::<Accessibility>(rtl_toggle).expect("rtl toggle").checked(),
        Some(AriaTriState::True),
        "dragging unmirrored RTL MechanicalToggle right must stay ON"
    );
    drag_horizontal(&mut rtl_surface, rtl_toggle, 300, 140.0, 60.0, 4);
    assert_eq!(
        rtl_surface.store().try_row::<Accessibility>(rtl_toggle).expect("rtl toggle").checked(),
        Some(AriaTriState::False),
        "dragging unmirrored RTL MechanicalToggle left must commit OFF"
    );

    // 2. Mid-flight grab preservation: grabbing PillSwitch mid-spring-flight continues from live
    //    anim_progress instead of snapping/teleporting to the binary target checked state.
    let mut mid_surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let _ = provide_tactile_stage(0.0, Some(false), TACTILE_ACCENT_DEFAULT);
        PillSwitch::builder()
            .test_id("mid-pill")
            .default_checked(false)
            .size_px(210.0)
            .build()
    });
    mid_surface.reconcile(FrameId(1));
    let mid_pill = find_by_test_id(&mid_surface, "mid-pill");

    // Flip false -> true and advance 4 ticks (~48 ms physics) so the puck is strictly mid-flight.
    dispatch_press_at(&mut mid_surface, mid_pill, 10, 2);
    for (i, ms) in [20u64, 36, 52, 68].into_iter().enumerate() {
        let _ = mid_surface.tick(ms);
        mid_surface.reconcile(FrameId(3 + i as u64));
    }
    let mid_progress = read_shader_float(&mid_surface, "tactile-pill-switch-shader", "uProgress");
    assert!(
        mid_progress > 0.10 && mid_progress < 0.70,
        "expected mid-flight puck progress in (0.10, 0.70), got {mid_progress}"
    );

    // Grab mid-flight and move slightly right (+8 px > 6 px drag slop): must advance smoothly
    // from `mid_progress`, NOT snap to `1.0 + 8 / travel`!
    let mut grab = EventBatchBuf::with_capacity(4, 256);
    push_pointer(&mut grab, mid_pill, InteractionEvent::PointerDown, 80, 100.0, 100.0, 1, None);
    push_pointer(&mut grab, mid_pill, InteractionEvent::PointerMove, 96, 108.0, 100.0, 1, None);
    let _ = mid_surface.dispatch_events(grab.as_validated());
    let _ = mid_surface.reconcile(FrameId(8));

    let grabbed_progress =
        read_shader_float(&mid_surface, "tactile-pill-switch-shader", "uProgress");
    let expected = mid_progress + 8.0 / (210.0 * 0.255);
    assert!(
        (grabbed_progress - expected).abs() < 0.05 && grabbed_progress < 0.85,
        "mid-flight grab snapped instead of preserving live progress: mid={mid_progress}, got={grabbed_progress}, expected={expected}"
    );
}

#[test]
fn reduced_motion_override_and_initial_quantized_controls_work() {
    register_core_tables();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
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
        surface.store().try_row::<Accessibility>(knob).expect("q-knob").value_text(),
        "2.5",
        "KnurledKnob initial value_text must quantize and omit '%' outside 0..100"
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(thermo).expect("q-thermo").value_text(),
        "32°",
        "ThermostatDial initial value_text must clamp/quantize to max 32°"
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(fader).expect("q-fader").value_text(),
        "6",
        "MixerFader initial value_text must clamp/quantize to max 6"
    );
    assert_eq!(
        node_haptic_for(surface.store(), fader, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Medium)),
        "MixerFader initialized at quantized boundary must set Medium boundary haptic immediately"
    );

    // Enabling stage reduced_motion_override inside the reactive runtime must snap stage springs
    // on reconcile with zero animation ticks.
    dispatch_press(&mut surface, snap_btn, 2);
    assert!(
        matches!(
            read_shader_uniform(&surface, "tactile-knurled-knob-shader", "uTilt"),
            ShaderUniformValue::Float(tilt) if tilt > 0.99
        ),
        "reduced_motion_override(Some(true)) must snap uTilt to 1.0 without spring frames"
    );
}
