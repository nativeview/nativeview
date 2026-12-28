use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput,
    NV_POINTER_TYPE_TOUCH, NodeId, NvParamOverride, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_haptics::{
    HapticTrigger, HapticsService, ImpactStyle, InteractionHaptic, MemoryHaptics, RecordedHaptic,
    node_haptic_for,
};
use nativeview_motion::MotionValues;
use nativeview_motion::value::provide_motion_values;
use nativeview_reactive::provide_context;
use nativeview_shader::{
    Shader, ShaderUniformKind, ShaderUniformValue, ShaderUniforms, UniformNameHash,
    resolve_uniform_for_kind,
};
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, Overflow, Visual, register_core_tables,
};
use nativeview_ui::parts::LayoutRect;
use nativeview_view::ReactiveSurface;

use super::controls::clock::{decompose_clock_hands, format_clock_time};
use super::controls::rotary::thermostat_oled_projection;
use super::controls::switches::{resolve_switch_drag_commit, rubber_band_switch_progress};
use super::stage::{TACTILE_ACCENTS, format_range_value_text, lerp_color};
use super::{INITIAL_CLOCK_SECONDS, preview, studio_cell_size, view};

mod interactions;
#[cfg(not(target_arch = "wasm32"))]
mod skia_contact_sheet;
mod zero_commit;

pub(super) fn find_by_test_id(surface: &ReactiveSurface, id: &str) -> NodeId {
    let store = surface.store();
    let found = store.live_nodes().find(|&n| {
        store
            .try_row::<DebugId>(n)
            .is_some_and(|d| d.test_id() == id)
    });
    assert!(found.is_some(), "missing node with test_id='{id}'");
    found.unwrap_or(NodeId::ROOT)
}

pub(super) fn read_authored_shader_uniform(
    surface: &ReactiveSurface,
    test_id: &str,
    name: &str,
) -> Option<ShaderUniformValue> {
    let node = find_by_test_id(surface, test_id);
    let row = surface.store().try_row::<Shader>(node)?;
    let uview = surface.store().resource::<ShaderUniforms>(row.uniforms())?;
    uview.get(name)
}

pub(super) fn collect_node_param_overrides(
    values: MotionValues,
    node: NodeId,
) -> (Vec<NvParamOverride>, bool) {
    let mut ovs = Vec::new();
    let animating = values.with_arena_ref(|a| a.write_node_param_overrides(node, &mut ovs));
    (ovs, animating)
}

pub(super) fn read_effective_shader_uniform(
    surface: &ReactiveSurface,
    values: MotionValues,
    test_id: &str,
    name: &str,
    kind: ShaderUniformKind,
) -> Option<ShaderUniformValue> {
    let node = find_by_test_id(surface, test_id);
    let row = surface.store().try_row::<Shader>(node)?;
    let uview = surface.store().resource::<ShaderUniforms>(row.uniforms());
    let (ovs, _) = collect_node_param_overrides(values, node);
    resolve_uniform_for_kind(&ovs, uview, UniformNameHash::of(name), name, kind)
}

pub(super) fn read_effective_shader_float(
    surface: &ReactiveSurface,
    values: MotionValues,
    test_id: &str,
    name: &str,
) -> f32 {
    let val = read_effective_shader_uniform(surface, values, test_id, name, ShaderUniformKind::Float);
    assert!(
        matches!(val, Some(ShaderUniformValue::Float(_))),
        "expected Float uniform '{name}' on '{test_id}', got {val:?}"
    );
    match val {
        Some(ShaderUniformValue::Float(v)) => v,
        _ => 0.0,
    }
}

pub(super) fn read_effective_shader_vec4(
    surface: &ReactiveSurface,
    values: MotionValues,
    test_id: &str,
    name: &str,
) -> [f32; 4] {
    let val = read_effective_shader_uniform(surface, values, test_id, name, ShaderUniformKind::Vec4);
    assert!(
        matches!(val, Some(ShaderUniformValue::Vec4(_))),
        "expected Vec4 uniform '{name}' on '{test_id}', got {val:?}"
    );
    match val {
        Some(ShaderUniformValue::Vec4(v)) => v,
        _ => [0.0; 4],
    }
}

pub(super) fn dispatch_key(surface: &mut ReactiveSurface, node: NodeId, key: &str, frame: u64) {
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

pub(super) fn dispatch_press_at(surface: &mut ReactiveSurface, node: NodeId, ms: u64, frame: u64) {
    let mut batch = EventBatchBuf::with_capacity(4, 256);
    batch.push_press(SurfaceId::ROOT, node, TimestampUs(ms * 1_000), 12.0, 12.0);
    let _ = surface.dispatch_events(batch.as_validated());
    let _ = surface.reconcile(FrameId(frame));
}

pub(super) fn dispatch_press(surface: &mut ReactiveSurface, node: NodeId, frame: u64) {
    dispatch_press_at(surface, node, frame * 16, frame);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_pointer(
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

pub(super) fn drag_horizontal(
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
    assert!((190.0..=210.0).contains(&wide));
    assert!((146.0..=184.0).contains(&phone));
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

    let values = MotionValues::new();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        view()
    });
    surface.reconcile(FrameId(1));
    let store = surface.store();

    let live_shaders = store
        .live_nodes()
        .filter(|&n| store.has::<Shader>(n))
        .count();
    assert_eq!(live_shaders, 6, "live studio showcase must mount all 6 tactile shaders");

    let stage_node = find_by_test_id(&surface, "tactile-controls-stage");
    assert_eq!(
        store.try_row::<Visual>(stage_node).map(|r| r.overflow_y()),
        Some(Overflow::Auto)
    );

    let accent_group = find_by_test_id(&surface, "tactile-accent-group");
    assert_eq!(
        store.try_row::<Accessibility>(accent_group).and_then(|r| r.role()),
        Some(AriaRole::RadioGroup)
    );

    let clock = find_by_test_id(&surface, "tactile-analog-clock");
    let knob = find_by_test_id(&surface, "tactile-knurled-knob");
    let fader = find_by_test_id(&surface, "tactile-mixer-fader");
    let thermo = find_by_test_id(&surface, "tactile-thermostat-dial");
    let toggle = find_by_test_id(&surface, "tactile-mechanical-toggle");
    let pill = find_by_test_id(&surface, "tactile-pill-switch");

    let clock_a11y = store.try_row::<Accessibility>(clock);
    assert!(clock_a11y.is_some(), "missing clock a11y");
    if let Some(a) = clock_a11y {
        assert_eq!(a.role(), Some(AriaRole::Slider));
        assert_eq!(a.value_text(), "10:09:30");
        assert_eq!(a.hint(), "Drag bezel or use arrow keys to adjust clock");
        assert_eq!(a.value_min(), Some(0.0));
        assert_eq!(a.value_max(), Some(43_200.0));
        assert_eq!(a.value_now(), Some(INITIAL_CLOCK_SECONDS));
    }

    let knob_a11y = store.try_row::<Accessibility>(knob);
    assert!(knob_a11y.is_some(), "missing knob a11y");
    if let Some(a) = knob_a11y {
        assert_eq!(a.role(), Some(AriaRole::Slider));
        assert_eq!(a.value_now(), Some(72.0));
        assert_eq!(a.value_text(), "72%");
    }

    let fader_a11y = store.try_row::<Accessibility>(fader);
    assert!(fader_a11y.is_some(), "missing fader a11y");
    if let Some(a) = fader_a11y {
        assert_eq!(a.role(), Some(AriaRole::Slider));
        assert_eq!(a.value_now(), Some(78.0));
        assert_eq!(a.value_text(), "78%");
    }

    let thermo_a11y = store.try_row::<Accessibility>(thermo);
    assert!(thermo_a11y.is_some(), "missing thermo a11y");
    if let Some(a) = thermo_a11y {
        assert_eq!(a.role(), Some(AriaRole::Slider));
        assert_eq!(a.value_now(), Some(24.0));
        assert_eq!(a.value_text(), "24°");
    }

    let toggle_a11y = store.try_row::<Accessibility>(toggle);
    assert!(toggle_a11y.is_some(), "missing toggle a11y");
    if let Some(a) = toggle_a11y {
        assert_eq!(a.role(), Some(AriaRole::Switch));
        assert_eq!(a.checked(), Some(AriaTriState::True));
    }
    assert_eq!(
        node_haptic_for(store, toggle, HapticTrigger::PressActivate),
        None
    );

    let pill_a11y = store.try_row::<Accessibility>(pill);
    assert!(pill_a11y.is_some(), "missing pill a11y");
    if let Some(a) = pill_a11y {
        assert_eq!(a.role(), Some(AriaRole::Switch));
        assert_eq!(a.checked(), Some(AriaTriState::True));
    }
    assert_eq!(
        node_haptic_for(store, pill, HapticTrigger::PressActivate),
        None
    );
}

#[test]
fn interactive_keyboard_pointer_drag_haptics_and_stage_controls_work() {
    register_core_tables();
    let values = MotionValues::new();
    let haptics = Arc::new(MemoryHaptics::new());
    let haptics_for_mount = Arc::clone(&haptics);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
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
        surface.store().try_row::<Accessibility>(knob).and_then(|r| r.value_now()),
        Some(73.0)
    );
    let knob_val = read_effective_shader_float(&surface, values, "tactile-knurled-knob-shader", "uValue");
    assert!((knob_val - 0.73).abs() < 0.015, "knob uValue param must update to ~0.73, got {knob_val}");

    dispatch_key(&mut surface, thermo, "ArrowUp", 3);
    assert_eq!(
        surface.store().try_row::<Accessibility>(thermo).and_then(|r| r.value_now()),
        Some(25.0)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(thermo).map(|r| r.value_text()),
        Some("25°")
    );

    dispatch_key(&mut surface, fader, "Home", 4);
    assert_eq!(
        surface.store().try_row::<Accessibility>(fader).and_then(|r| r.value_now()),
        Some(0.0)
    );
    assert!(
        haptics.log().contains(&RecordedHaptic::Impact(ImpactStyle::Medium)),
        "reaching fader boundary must trigger medium impact haptic"
    );

    dispatch_key(&mut surface, clock, "ArrowRight", 5);
    assert_eq!(
        surface.store().try_row::<Accessibility>(clock).map(|r| r.value_text()),
        Some("10:10:30"),
        "ArrowRight on AnalogClock must advance value_text by +1 minute"
    );

    // 2. Press toggle on MechanicalToggle flips checked from true -> false with ToggleOff haptic.
    let before_toggle = haptics.log().len();
    dispatch_press(&mut surface, toggle, 6);
    assert_eq!(
        surface.store().try_row::<Accessibility>(toggle).and_then(|r| r.checked()),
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
        surface.store().try_row::<Accessibility>(pill).and_then(|r| r.checked()),
        Some(AriaTriState::False)
    );

    dispatch_press_at(&mut surface, pill, 160, 8);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).and_then(|r| r.checked()),
        Some(AriaTriState::False)
    );
    let drag_slice = haptics.log();
    let drag_events = &drag_slice[before_drag..];
    assert_eq!(
        drag_events
            .iter()
            .filter(|h| **h == RecordedHaptic::Interaction(InteractionHaptic::ToggleOff))
            .count(),
        1
    );
    assert_eq!(
        drag_events
            .iter()
            .filter(|h| **h == RecordedHaptic::Interaction(InteractionHaptic::ToggleOn))
            .count(),
        0
    );

    // Stale post-drag suppression expires so a later genuine Press toggles cleanly.
    drag_horizontal(&mut surface, pill, 200, 30.0, 140.0, 9);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).and_then(|r| r.checked()),
        Some(AriaTriState::True)
    );
    dispatch_press_at(&mut surface, pill, 450, 10);
    assert_eq!(
        surface.store().try_row::<Accessibility>(pill).and_then(|r| r.checked()),
        Some(AriaTriState::False)
    );

    // 4. TactileStage bar: starts in 3D view; toggle Flat, dark studio, and cobalt accent, then back to 3D.
    let btn_flat = find_by_test_id(&surface, "tactile-angle-flat");
    let btn_3d = find_by_test_id(&surface, "tactile-angle-3d");
    let btn_dark = find_by_test_id(&surface, "tactile-studio-dark");
    let btn_cobalt = find_by_test_id(&surface, "tactile-accent-cobalt");
    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_3d).and_then(|r| r.selected()),
        Some(AriaTriState::True)
    );
    assert!(
        read_effective_shader_float(&surface, values, "tactile-knurled-knob-shader", "uTilt") > 0.95
    );

    dispatch_press(&mut surface, btn_flat, 11);
    dispatch_press(&mut surface, btn_dark, 12);
    dispatch_press(&mut surface, btn_cobalt, 13);

    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_flat).and_then(|r| r.selected()),
        Some(AriaTriState::True)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_dark).and_then(|r| r.selected()),
        Some(AriaTriState::True)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(btn_cobalt).and_then(|r| r.checked()),
        Some(AriaTriState::True)
    );

    // Step MotionValues so studio springs settle to Flat / Dark / Cobalt with zero store commits.
    for _ in 0..120 {
        let _ = values.tick(1.0 / 60.0);
    }

    let tilt_flat =
        read_effective_shader_float(&surface, values, "tactile-knurled-knob-shader", "uTilt");
    assert!(tilt_flat < 0.08, "uTilt must animate to ~0.0 in Flat mode, got {tilt_flat}");
    let dark_val =
        read_effective_shader_float(&surface, values, "tactile-knurled-knob-shader", "uDark");
    assert!(dark_val > 0.9, "uDark must animate to ~1.0 in Dark mode, got {dark_val}");
    let accent =
        read_effective_shader_vec4(&surface, values, "tactile-knurled-knob-shader", "uAccent");
    let cobalt = TACTILE_ACCENTS[2].color;
    assert!(
        (accent[0] - f32::from(cobalt.r) / 255.0).abs() < 0.02
            && (accent[1] - f32::from(cobalt.g) / 255.0).abs() < 0.02
            && (accent[2] - f32::from(cobalt.b) / 255.0).abs() < 0.02
            && (accent[3] - 1.0).abs() < 0.02,
        "uAccent must settle to Cobalt, got {accent:?}"
    );

    // Toggle back to 3D and verify spring returns to ~1.0.
    dispatch_press(&mut surface, btn_3d, 14);
    for _ in 0..120 {
        let _ = values.tick(1.0 / 60.0);
    }
    let tilt_3d =
        read_effective_shader_float(&surface, values, "tactile-knurled-knob-shader", "uTilt");
    assert!(tilt_3d > 0.9, "uTilt must animate back to ~1.0 in 3D mode, got {tilt_3d}");
}
