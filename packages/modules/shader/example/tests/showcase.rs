#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_shader_showcase::desktop::{
    WINDOW_HEIGHT, WINDOW_WIDTH, render_shader_interior, run_headless_smoke,
};
use nativeview_shader_showcase::{ShaderMode, ShowcaseApp, build_custom_shader_source};
use nativeview_shader_skia::ShaderSkiaSystem;
use nativeview_view::ReactiveSurface;

#[test]
fn custom_shader_source_validates_all_four_targets() {
    let src = build_custom_shader_source();
    assert!(src.validate_targets().is_ok());
}

#[test]
fn headless_smoke_renders_all_six_distinct_shader_modes() {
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
