#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_shader::ShaderLanguage;
use nativeview_shader_showcase::desktop::{
    WINDOW_HEIGHT, WINDOW_WIDTH, render_shader_interior, run_headless_smoke,
};
use nativeview_shader_showcase::{
    ShaderMode, ShowcaseApp, WeslPrismShader, build_custom_shader_source,
};
use nativeview_shader_skia::ShaderSkiaSystem;
use nativeview_view::ReactiveSurface;

#[test]
fn custom_shader_source_validates_all_four_targets() {
    let src = build_custom_shader_source();
    assert!(src.validate_targets().is_ok());
}

#[test]
fn wesl_prism_macro_emits_and_validates_all_six_gpu_targets() {
    assert!(WeslPrismShader::SKSL.is_some());
    assert!(WeslPrismShader::GLSL_ES300.is_some());
    assert!(WeslPrismShader::WGSL.is_some());
    assert!(WeslPrismShader::MSL.is_some());
    assert!(WeslPrismShader::HLSL.is_some());
    assert!(WeslPrismShader::SPIRV.is_some());
    let src = WeslPrismShader::source();
    for lang in [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
        ShaderLanguage::Spirv,
    ] {
        assert!(src.has_language(lang), "missing target {}", lang.as_str());
    }
    assert!(src.validate_targets().is_ok());
}

#[cfg(feature = "runtime-compiler")]
#[test]
fn opt_in_runtime_wgsl_compiler_emits_all_six_targets() {
    let wgsl = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            iTime: f32,
            uGain: f32,
        };
        @group(0) @binding(0) var<uniform> u: Uniforms;
        @fragment
        fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
            let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
            return vec4<f32>(clamp(uv.x * u.uGain, 0.0, 1.0), uv.y, 0.5 + 0.5 * sin(u.iTime), 1.0);
        }
    "#;
    let src = nativeview_shader_showcase::compile_live_wgsl_source(wgsl)
        .expect("live runtime WGSL compilation");
    assert!(src.validate_targets().is_ok());
    assert!(src.has_language(ShaderLanguage::Hlsl));
    assert!(src.has_language(ShaderLanguage::Spirv));
}

#[test]
fn headless_smoke_renders_all_seven_distinct_shader_modes() {
    let report = run_headless_smoke(None).expect("headless smoke");
    assert_eq!(report.modes_verified, ShaderMode::ALL.len());
    assert_eq!(report.distinct_mode_frames, ShaderMode::ALL.len());
}

#[test]
fn palette_and_time_step_buttons_update_rendered_pixels() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ShaderSkiaSystem::new());

    let frame0 = render_shader_interior(&mut surface, &mut backend, FrameId(1), WINDOW_WIDTH, WINDOW_HEIGHT)
        .expect("initial render");
    assert!(has_non_uniform_pixels(&frame0.rgba));

    press_test_id(&mut surface, "btn-palette").expect("press palette");
    let frame1 = render_shader_interior(&mut surface, &mut backend, FrameId(2), WINDOW_WIDTH, WINDOW_HEIGHT)
        .expect("palette render");
    assert_ne!(frame0.rgba, frame1.rgba, "palette change must alter rendered pixels");

    press_test_id(&mut surface, "btn-step-time").expect("press time step");
    let frame2 = render_shader_interior(&mut surface, &mut backend, FrameId(3), WINDOW_WIDTH, WINDOW_HEIGHT)
        .expect("time step render");
    assert_ne!(frame1.rgba, frame2.rgba, "iTime step must alter rendered pixels");
}
