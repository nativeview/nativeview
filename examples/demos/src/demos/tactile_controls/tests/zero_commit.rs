//! Zero-commit 120 Hz `MotionValue` -> `NvParamOverride` verification tests for
//! `tactile_controls`: verifies that camera tilt, polarity crossfade, accent springs,
//! switches, mixer fader, rotary controls, Thermostat OLED projection, and the continuous
//! AnalogClock animate smoothly across ticks with ZERO `NodeStore` commits, and that settled
//! controls stop emitting dirty params so Skia's picture cache serves cached pictures cleanly.

use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, FrameId, InteractionEvent, NodeId, SurfaceId, TimestampUs,
};
use nativeview_motion::MotionValues;
use nativeview_motion::value::{MotionChannel, provide_motion_values};
use nativeview_tables::tables::{Accessibility, Interaction, register_core_tables};
use nativeview_view::{Node, ReactiveSurface, TypedEventModifier};

use super::super::controls::rotary::thermostat_oled_projection;
use super::super::shaders::TACTILE_ACCENT_DEFAULT;
use super::super::stage::{TACTILE_ACCENTS, provide_tactile_stage};
use super::super::{AnalogClock, INITIAL_CLOCK_SECONDS, view};
use super::{
    collect_node_param_overrides, dispatch_key, dispatch_press, find_by_test_id, push_pointer,
    read_effective_shader_float, read_effective_shader_vec4,
};

#[test]
fn studio_and_control_animations_produce_zero_store_commits_and_settle_cleanly() {
    register_core_tables();
    let values = MotionValues::new();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        view()
    });
    let _ = surface.reconcile(FrameId(1));

    let btn_flat = find_by_test_id(&surface, "tactile-angle-flat");
    let btn_dark = find_by_test_id(&surface, "tactile-studio-dark");
    let btn_cobalt = find_by_test_id(&surface, "tactile-accent-cobalt");
    let toggle = find_by_test_id(&surface, "tactile-mechanical-toggle");
    let pill = find_by_test_id(&surface, "tactile-pill-switch");
    let fader = find_by_test_id(&surface, "tactile-mixer-fader");
    let knob = find_by_test_id(&surface, "tactile-knurled-knob");
    let thermo = find_by_test_id(&surface, "tactile-thermostat-dial");

    let clock_shader = find_by_test_id(&surface, "tactile-analog-clock-shader");
    let knob_shader = find_by_test_id(&surface, "tactile-knurled-knob-shader");
    let fader_shader = find_by_test_id(&surface, "tactile-mixer-fader-shader");
    let thermo_shader = find_by_test_id(&surface, "tactile-thermostat-dial-shader");
    let toggle_shader = find_by_test_id(&surface, "tactile-mechanical-toggle-shader");
    let pill_shader = find_by_test_id(&surface, "tactile-pill-switch-shader");
    let oled_layer = find_by_test_id(&surface, "tactile-thermostat-oled-layer");
    let stage_root = find_by_test_id(&surface, "tactile-controls-stage");

    // Fire discrete user events that launch springs across the entire studio.
    dispatch_press(&mut surface, btn_flat, 2);
    dispatch_press(&mut surface, btn_dark, 3);
    dispatch_press(&mut surface, btn_cobalt, 4);
    dispatch_press(&mut surface, toggle, 5);
    dispatch_press(&mut surface, pill, 6);
    dispatch_key(&mut surface, fader, "Home", 7);
    dispatch_key(&mut surface, knob, "ArrowUp", 8);
    dispatch_key(&mut surface, thermo, "ArrowUp", 9);

    // Trigger pointer hover on knob to exercise interaction.hover_mv spring too.
    let mut hover_batch = EventBatchBuf::with_capacity(4, 256);
    push_pointer(
        &mut hover_batch,
        knob,
        InteractionEvent::PointerEnter,
        160,
        100.0,
        100.0,
        0,
        None,
    );
    let _ = surface.dispatch_events(hover_batch.as_validated());
    let _ = surface.reconcile(FrameId(10));

    let mut tilt_samples = Vec::new();
    let mut dark_samples = Vec::new();
    let mut accent_r_samples = Vec::new();
    let mut toggle_samples = Vec::new();
    let mut pill_samples = Vec::new();
    let mut fader_samples = Vec::new();
    let mut clock_sec_samples = Vec::new();
    let mut oled_y_samples = Vec::new();
    let mut cyclorama_bg_samples = Vec::new();

    // Advance 20 x 16.67 ms ticks: assert ZERO NodeStore commits while every bound
    // NvParamOverride and channel override animates smoothly.
    let mut now_ms = 200u64;
    for step in 0..20u64 {
        let _ = values.tick(1.0 / 60.0);
        let _ = surface.tick(now_ms);
        now_ms += 17;
        let changes = surface.reconcile(FrameId(11 + step));
        assert!(
            changes.is_empty(),
            "animation tick {step} must produce ZERO NodeStore commits, got created={} removed={} tables={}",
            changes.created.len(),
            changes.removed.len(),
            changes.tables.len(),
        );

        tilt_samples.push(read_effective_shader_float(
            &surface,
            values,
            "tactile-knurled-knob-shader",
            "uTilt",
        ));
        dark_samples.push(read_effective_shader_float(
            &surface,
            values,
            "tactile-knurled-knob-shader",
            "uDark",
        ));
        accent_r_samples.push(
            read_effective_shader_vec4(&surface, values, "tactile-knurled-knob-shader", "uAccent")
                [0],
        );
        toggle_samples.push(read_effective_shader_float(
            &surface,
            values,
            "tactile-mechanical-toggle-shader",
            "uProgress",
        ));
        pill_samples.push(read_effective_shader_float(
            &surface,
            values,
            "tactile-pill-switch-shader",
            "uProgress",
        ));
        fader_samples.push(read_effective_shader_float(
            &surface,
            values,
            "tactile-mixer-fader-shader",
            "uValue",
        ));
        clock_sec_samples.push(read_effective_shader_float(
            &surface,
            values,
            "tactile-analog-clock-shader",
            "uSeconds",
        ));

        let (oled_ty, oled_sx, oled_sy, stage_bg) = values.with_arena_ref(|a| {
            let tf = a.resolve_transform(oled_layer, None).unwrap_or_default();
            let mut bg = ColorRgba::TRANSPARENT;
            for b in a.bindings_of(stage_root) {
                if b.channel == MotionChannel::Background {
                    bg = a.color(nativeview_motion::value::MotionValueId(b.value));
                }
            }
            (tf.translate_y, tf.scale_x, tf.scale_y, bg)
        });
        oled_y_samples.push(oled_ty);
        cyclorama_bg_samples.push(stage_bg);

        // Verify derived LUT matches analytical thermostat_oled_projection within < 0.1 px.
        let live_tilt = *tilt_samples.last().unwrap_or(&0.0);
        let (exp_ty, exp_sx, exp_sy) = thermostat_oled_projection(live_tilt, 0.0, 200.0);
        assert!(
            (oled_ty - exp_ty).abs() < 0.10
                && (oled_sx - exp_sx).abs() < 0.01
                && (oled_sy - exp_sy).abs() < 0.01,
            "OLED LUT drifted from analytical projection at tilt={live_tilt}: got=({oled_ty},{oled_sx},{oled_sy}), expected=({exp_ty},{exp_sx},{exp_sy})"
        );
    }

    // Verify smooth motion across ticks for every channel.
    assert!(tilt_samples[0] > tilt_samples[10] && tilt_samples[10] > tilt_samples[19]);
    assert!(dark_samples[0] < dark_samples[10] && dark_samples[10] < dark_samples[19]);
    assert!(accent_r_samples[0] > accent_r_samples[19], "vermilion -> cobalt lowers red channel");
    assert!(toggle_samples[0] > toggle_samples[5], "MechanicalToggle must spring toward 0.0");
    assert!(pill_samples[0] > pill_samples[5], "PillSwitch must spring toward 0.0");
    assert!(fader_samples[0] > fader_samples[10], "MixerFader must spring toward 0.0");
    assert!(
        clock_sec_samples[19] - clock_sec_samples[0] > 0.25,
        "AnalogClock uSeconds must advance continuously across ticks"
    );
    assert!(
        oled_y_samples[0] < oled_y_samples[19],
        "Thermostat OLED translate_y must glide from tilted negative offset toward 0.0"
    );
    assert!(
        cyclorama_bg_samples[0].r > cyclorama_bg_samples[19].r,
        "Cyclorama background must crossfade smoothly toward dark studio via MotionChannel::Background"
    );

    // Advance 180 more ticks (3.0 s) so all finite springs settle completely with ZERO commits.
    for step in 0..180u64 {
        let _ = values.tick(1.0 / 60.0);
        let _ = surface.tick(now_ms);
        now_ms += 17;
        let changes = surface.reconcile(FrameId(40 + step));
        assert!(changes.is_empty(), "settle tick {step} committed to NodeStore");
    }

    // Drain any previous dirty flags, tick one more 16.67 ms frame, and inspect param_dirty.
    values.with_arena(|a| a.drain_changed_params(|_, _| {}));
    let _ = values.tick(1.0 / 60.0);
    let mut dirty_nodes: Vec<NodeId> = Vec::new();
    values.with_arena(|a| {
        a.drain_changed_params(|node, _| {
            if !dirty_nodes.contains(&node) {
                dirty_nodes.push(node);
            }
        });
    });

    // Settled non-clock controls must drop out of param_dirty & report animating == false so
    // Skia's PluginPictureCache serves cached pictures with 0 re-recordings.
    for (name, node) in [
        ("knurled_knob", knob_shader),
        ("mixer_fader", fader_shader),
        ("thermostat_dial", thermo_shader),
        ("mechanical_toggle", toggle_shader),
        ("pill_switch", pill_shader),
    ] {
        assert!(
            !dirty_nodes.contains(&node),
            "settled control {name} must not stay in param_dirty"
        );
        let (ovs, animating) = collect_node_param_overrides(values, node);
        assert!(!ovs.is_empty(), "{name} must keep its active NvParamOverrides bound");
        assert!(!animating, "settled control {name} must report any_animating == false");
    }

    // AnalogClock continues ticking smoothly with zero NodeStore commits.
    assert!(
        dirty_nodes.contains(&clock_shader),
        "live AnalogClock must continue updating its hand overrides"
    );
    let (_, clock_animating) = collect_node_param_overrides(values, clock_shader);
    assert!(clock_animating);

    // Also verify 1:1 fader drag updates uValue immediately with zero shader NodeStore commits.
    let mut drag_batch = EventBatchBuf::with_capacity(4, 256);
    push_pointer(
        &mut drag_batch,
        fader,
        InteractionEvent::PointerDown,
        5_000,
        50.0,
        20.0,
        1,
        Some((0.5, 0.25)),
    );
    let _ = surface.dispatch_events(drag_batch.as_validated());
    let _ = surface.reconcile(FrameId(250));
    let dragged_val =
        read_effective_shader_float(&surface, values, "tactile-mixer-fader-shader", "uValue");
    assert!(
        (dragged_val - 0.75).abs() < 0.03,
        "1:1 vertical fader drag at norm_y=0.25 must set uValue to ~0.75 immediately, got {dragged_val}"
    );
    let _ = TACTILE_ACCENTS[0];
}

#[test]
fn analog_clock_reduced_motion_steps_at_1hz_and_zero_commits() {
    register_core_tables();
    let values = MotionValues::new();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        let stage = provide_tactile_stage(0.0, Some(false), TACTILE_ACCENT_DEFAULT);
        let toggle_rm = Node::new()
            .test_id("clock-toggle-rm")
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| {
                    let cur = stage.reduced_motion_override().unwrap_or(false);
                    stage.set_reduced_motion_override(Some(!cur));
                }),
            });
        Node::new().children((
            toggle_rm,
            AnalogClock::builder()
                .test_id("rm-clock")
                .initial_seconds(INITIAL_CLOCK_SECONDS)
                .build(),
        ))
    });
    let _ = surface.reconcile(FrameId(1));

    // Smooth mode: advancing 0.45 s yields fractional seconds (30.45) with zero store commits.
    for step in 0..27u64 {
        let _ = values.tick(1.0 / 60.0);
        let changes = surface.reconcile(FrameId(2 + step));
        assert!(changes.is_empty(), "idle clock tick {step} must produce zero commits");
    }
    let smooth_sec =
        read_effective_shader_float(&surface, values, "tactile-analog-clock-shader", "uSeconds");
    assert!(
        (smooth_sec - 30.45).abs() < 0.05,
        "expected smooth uSeconds ~30.45, got {smooth_sec}"
    );

    // Enable reduced motion: uSeconds switches to 1 Hz stepped (30.0) without resetting clock phase.
    let btn = find_by_test_id(&surface, "clock-toggle-rm");
    dispatch_press(&mut surface, btn, 40);
    let stepped_sec_0 =
        read_effective_shader_float(&surface, values, "tactile-analog-clock-shader", "uSeconds");
    assert!(
        (stepped_sec_0 - 30.0).abs() < 1e-4,
        "reduced motion must quantize uSeconds to 30.0, got {stepped_sec_0}"
    );

    // Advance 0.65 s (past 31.0 s total): stepped seconds advances cleanly to 31.0 with zero commits.
    for step in 0..39u64 {
        let _ = values.tick(1.0 / 60.0);
        let changes = surface.reconcile(FrameId(41 + step));
        assert!(changes.is_empty(), "reduced-motion clock tick {step} must produce zero commits");
    }
    let stepped_sec_1 =
        read_effective_shader_float(&surface, values, "tactile-analog-clock-shader", "uSeconds");
    assert!(
        (stepped_sec_1 - 31.0).abs() < 1e-4,
        "reduced motion must step uSeconds to 31.0 after crossing whole second, got {stepped_sec_1}"
    );
}

#[test]
fn analog_clock_focus_refreshes_aria_valuetext_with_zero_idle_commits() {
    register_core_tables();
    let values = MotionValues::new();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        let _ = provide_tactile_stage(0.0, Some(false), TACTILE_ACCENT_DEFAULT);
        AnalogClock::builder()
            .test_id("focus-clock")
            .initial_seconds(INITIAL_CLOCK_SECONDS)
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let clock = find_by_test_id(&surface, "focus-clock");
    assert_eq!(
        surface.store().try_row::<Accessibility>(clock).map(|r| r.value_text()),
        Some("10:09:30")
    );

    // Advance 3.0 s idle: zero NodeStore commits while ticking.
    for step in 0..180u64 {
        let _ = values.tick(1.0 / 60.0);
        let changes = surface.reconcile(FrameId(2 + step));
        assert!(changes.is_empty(), "idle clock tick {step} must produce zero commits");
    }
    assert_eq!(
        surface.store().try_row::<Accessibility>(clock).map(|r| r.value_text()),
        Some("10:09:30"),
        "idle ticking must not commit ARIA updates before focus"
    );

    // Focus the clock: ARIA valuetext and value_now refresh to live 10:09:33.
    let mut focus_batch = EventBatchBuf::with_capacity(2, 64);
    focus_batch.push_focus(SurfaceId::ROOT, clock, TimestampUs(3_000_000));
    let _ = surface.dispatch_events(focus_batch.as_validated());
    let _ = surface.reconcile(FrameId(200));
    let a11y = surface.store().try_row::<Accessibility>(clock);
    assert_eq!(a11y.map(|r| r.value_text()), Some("10:09:33"));
    assert_eq!(a11y.and_then(|r| r.value_now()), Some(INITIAL_CLOCK_SECONDS + 3.0));
}

#[test]
fn thermostat_dial_flat_mode_press_has_zero_y_drift() {
    register_core_tables();
    let values = MotionValues::new();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        view()
    });
    let _ = surface.reconcile(FrameId(1));

    let btn_flat = find_by_test_id(&surface, "tactile-angle-flat");
    let thermo = find_by_test_id(&surface, "tactile-thermostat-dial");
    let oled_layer = find_by_test_id(&surface, "tactile-thermostat-oled-layer");
    let press_layer = surface.store().children(oled_layer)[0];

    // 3D mode (default): pressing depresses OLED slightly downward along +Y.
    let mut down = EventBatchBuf::with_capacity(2, 128);
    push_pointer(&mut down, thermo, InteractionEvent::PointerDown, 100, 100.0, 100.0, 1, None);
    let _ = surface.dispatch_events(down.as_validated());
    let _ = surface.reconcile(FrameId(2));
    for _ in 0..30 {
        let _ = values.tick(1.0 / 60.0);
    }
    let y_3d = values.with_arena_ref(|a| {
        a.resolve_transform(press_layer, None).map_or(0.0, |t| t.translate_y)
    });
    assert!(y_3d > 0.3 && y_3d < 1.0, "3D press Y shift must match OLED depression, got {y_3d}");

    // Switch to Flat mode while pressed: press Y shift must drop strictly to 0.0 px.
    dispatch_press(&mut surface, btn_flat, 3);
    for _ in 0..30 {
        let _ = values.tick(1.0 / 60.0);
    }
    let y_flat = values.with_arena_ref(|a| {
        a.resolve_transform(press_layer, None).map_or(0.0, |t| t.translate_y)
    });
    assert_eq!(y_flat, 0.0, "Flat mode must have strictly 0.0 px press Y shift, got {y_flat}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn skia_pack_uniforms_reads_live_motion_param_overrides_without_store_mutations() {
    use nativeview_shader::{Shader, ShaderPreset, ShaderUniforms};
    use nativeview_shader_skia::{MAX_PACKED_UNIFORM_BYTES, ShaderEffectCache};

    use super::super::shaders::KnurledKnobShader;

    register_core_tables();
    let values = MotionValues::new();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        view()
    });
    let _ = surface.reconcile(FrameId(1));

    let sksl_opt = KnurledKnobShader::SKSL;
    assert!(sksl_opt.is_some(), "KnurledKnobShader::SKSL missing");
    let cache = ShaderEffectCache::new(8, 1024 * 1024);
    let compiled_opt = sksl_opt.and_then(|sksl| cache.get_or_compile(sksl, ShaderPreset::Custom));
    assert!(compiled_opt.is_some(), "KnurledKnobShader failed to compile in Skia");
    let Some(compiled) = compiled_opt else {
        return;
    };

    let knob_shader = find_by_test_id(&surface, "tactile-knurled-knob-shader");
    let btn_flat = find_by_test_id(&surface, "tactile-angle-flat");

    let pack_now = |surf: &ReactiveSurface, vals: MotionValues| -> Option<Vec<u8>> {
        let row = surf.store().try_row::<Shader>(knob_shader)?;
        let uview = surf.store().resource::<ShaderUniforms>(row.uniforms());
        let (ovs, _) = collect_node_param_overrides(vals, knob_shader);
        let mut buf = [0u8; MAX_PACKED_UNIFORM_BYTES];
        let len = compiled.pack_uniforms(200.0, 200.0, 0.0, uview, &ovs, &mut buf)?;
        Some(buf[..len].to_vec())
    };

    let before_packed = pack_now(&surface, values);
    let before_uniforms_handle = surface
        .store()
        .try_row::<Shader>(knob_shader)
        .map(|r| r.uniforms());

    dispatch_press(&mut surface, btn_flat, 2);
    for step in 0..30u64 {
        let _ = values.tick(1.0 / 60.0);
        let changes = surface.reconcile(FrameId(3 + step));
        assert!(changes.is_empty(), "tilt tick {step} must not commit to NodeStore");
    }

    let after_packed = pack_now(&surface, values);
    let after_uniforms_handle = surface
        .store()
        .try_row::<Shader>(knob_shader)
        .map(|r| r.uniforms());

    assert_eq!(
        before_uniforms_handle, after_uniforms_handle,
        "ShaderUniforms resource handle in NodeStore must remain untouched during tilt animation"
    );
    assert!(before_packed.is_some() && after_packed.is_some());
    assert_ne!(
        before_packed, after_packed,
        "Skia packed GPU uniform bytes must reflect live MotionValue NvParamOverride tilt"
    );
}
