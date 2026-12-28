//! Unit tests for `nativeview-shader-tui`: all 5 built-in presets, typed uniforms, animation
//! flags, custom fallback, Kitty `U=1` + HalfBlock output, and optional `wgpu` offscreen readback.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TermColor, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_shader::{
    ShaderPreset, ShaderUniforms, ShaderView, SHADER_FLAG_ANIMATE, SHADER_FLAG_PAUSED,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use super::*;

#[test]
fn all_five_presets_and_custom_fallback_render_colored_cells() {
    for preset in [
        ShaderPreset::MeshGradient,
        ShaderPreset::AuroraGlow,
        ShaderPreset::RippleWave,
        ShaderPreset::NoiseGrain,
        ShaderPreset::ChromaticGlass,
        ShaderPreset::Custom,
    ] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            let node = ShaderView::preset(preset)
                .uniforms(
                    ShaderUniforms::new()
                        .with_color("uColorA", ColorRgba::rgb(220, 40, 80))
                        .with_color("uPrimary", ColorRgba::rgb(40, 200, 240)),
                )
                .time_s(0.75)
                .create(&mut tx);
            tx.set_children(NodeId::ROOT, &[node]);
            tx.edit::<Layout>(node)
                .width(Length::points(8.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(10, 4);
        backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.75));
        backend.commit(&store, &changes).expect("commit");

        let mut colored = 0usize;
        for y in 0..4u16 {
            for x in 0..8u16 {
                let c = backend.grid().get(x, y).expect("cell");
                if matches!(c.fg, TermColor::Rgb(_, _, _))
                    || matches!(c.bg, TermColor::Rgb(_, _, _))
                {
                    colored += 1;
                }
            }
        }
        assert!(colored > 0, "expected colored cells for preset {preset:?}");
    }
}

#[test]
fn kitty_protocol_emits_u1_upload_and_placeholders_for_shader() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let node = ShaderView::preset(ShaderPreset::MeshGradient)
            .time_s(0.25)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(3.0 * 16.0));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(10, 4);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.25));
    backend.commit(&store, &changes).expect("commit");

    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let out = String::from_utf8_lossy(&ansi);
    assert!(out.contains("\x1b_Ga=T") && out.contains("U=1"));
    assert!(out.contains('\u{10EEEE}'));
}

#[test]
fn animated_shader_registers_time_varying_while_static_and_paused_stay_idle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let n = ShaderView::preset(ShaderPreset::AuroraGlow)
            .animate(true)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(8, 4);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");
    assert!(
        backend.needs_next_frame(),
        "animated shader must report needs_next_frame() == true"
    );
    assert!(backend.advance_animations(&store, 0.12));

    // Pausing animation must drop needs_next_frame() back to false (0% idle CPU).
    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node)
            .shader_flags(nativeview_shader::ShaderFlags(SHADER_FLAG_ANIMATE | SHADER_FLAG_PAUSED));
        tx.commit_into(&mut c2);
    }
    backend.commit(&store, &c2).expect("commit pause");
    assert!(
        !backend.needs_next_frame(),
        "static/paused shader must report needs_next_frame() == false"
    );

    // Fixed-time deterministic system never reports time-varying.
    let mut fixed_backend = TuiBackend::new(8, 4);
    fixed_backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.5));
    let mut c3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).shader_flags(nativeview_shader::ShaderFlags(SHADER_FLAG_ANIMATE));
        tx.commit_into(&mut c3);
    }
    fixed_backend.commit(&store, &c3).expect("fixed commit");
    assert!(!fixed_backend.needs_next_frame());
}

#[cfg(feature = "wgpu")]
#[test]
fn wgpu_offscreen_readback_matches_all_five_presets_and_custom_wgsl_with_fallback() {
    if !gpu_available() {
        return;
    }
    let w = 16u32;
    let h = 16u32;
    let mut gpu_rgba = vec![0u8; (w * h * 4) as usize];
    let mut cpu_rgba = vec![0u8; (w * h * 4) as usize];

    for preset in [
        ShaderPreset::MeshGradient,
        ShaderPreset::AuroraGlow,
        ShaderPreset::RippleWave,
        ShaderPreset::NoiseGrain,
        ShaderPreset::ChromaticGlass,
    ] {
        gpu_rgba.fill(0);
        cpu_rgba.fill(0);
        assert!(
            gpu::render_shader_wgpu(preset, None, w, h, 0.5, None, &mut gpu_rgba),
            "wgpu preset {preset:?} failed"
        );
        assert!(render_preset_rgba_buffer(
            preset,
            w,
            h,
            0.5,
            None,
            &mut cpu_rgba,
        ));
        let max_diff = gpu_rgba
            .iter()
            .zip(cpu_rgba.iter())
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 6,
            "wgpu {preset:?} diverged from CPU reference by {max_diff} channel units"
        );
    }

    // Custom WGSL reading `iScale` (= 1.0) and a custom uniform `uBoost` (= 0.5), emitting
    // premultiplied RGBA `(0.4, 0.25, 0.0, 0.5)` which must demultiply to straight `(204, 128, 0, 128)`.
    let custom_wgsl = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            iTime: f32,
            iScale: f32,
            uBoost: f32,
        }
        @group(0) @binding(0) var<uniform> u: Uniforms;
        @fragment
        fn fs_main(@builtin(position) _pos: vec4<f32>) -> @location(0) vec4<f32> {
            let a = 0.5;
            return vec4<f32>(0.8 * u.iScale * a, u.uBoost * a, 0.0, a);
        }
    "#;
    let mut store = NodeStore::new();
    let uniforms = ShaderUniforms::new().with_float("uBoost", 0.5);
    let u_id = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Shader>(n).uniforms(Some(&uniforms));
        tx.commit_into(&mut ChangeSet::default());
        store.try_row::<Shader>(n).expect("row").uniforms()
    };
    let uview = store.resource::<ShaderUniforms>(u_id);

    gpu_rgba.fill(0);
    assert!(gpu::render_shader_wgpu(
        ShaderPreset::Custom,
        Some(custom_wgsl),
        w,
        h,
        0.0,
        uview,
        &mut gpu_rgba,
    ));
    assert!(gpu_rgba[0].abs_diff(204) <= 2, "expected demultiplied R~204, got {}", gpu_rgba[0]);
    assert!(gpu_rgba[1].abs_diff(128) <= 2, "expected demultiplied G~128, got {}", gpu_rgba[1]);
    assert_eq!(gpu_rgba[2], 0);
    assert!(gpu_rgba[3].abs_diff(128) <= 2, "expected A~128, got {}", gpu_rgba[3]);

    // Invalid WGSL must fail via error scope and return false (never panic), leaving GPU alive!
    assert!(!gpu::render_shader_wgpu(
        ShaderPreset::Custom,
        Some("this is not valid wgsl @@@"),
        w,
        h,
        0.0,
        None,
        &mut gpu_rgba,
    ));
    assert!(gpu_available(), "invalid custom WGSL must not kill shared GPU device");
}
