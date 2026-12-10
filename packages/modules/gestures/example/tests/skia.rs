//! CPU-Skia render of the Gesture Lab: every panel lays out inside the window, paints non-blank
//! pixels, and a PNG of the window lands in `CARGO_TARGET_TMPDIR` for visual inspection.
#![cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]

use nativeview_abi::{ColorRgba, FrameId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{has_non_uniform_pixels, render_node_interior};
use nativeview_gestures_showcase::create_gestures_surface;
use nativeview_gestures_showcase::desktop::{WINDOW_WIDTH, write_screenshot};

/// Tall enough for both rows of panels without scrolling.
const HEIGHT: u32 = 1_240;
use nativeview_tables::TestIdExt;

#[test]
fn every_panel_paints_inside_the_window_and_a_png_is_written() {
    let mut surface = create_gestures_surface();
    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(255, 0, 255);
    for (frame, panel) in ["panel-transform", "panel-swipe", "panel-reorder", "panel-lab", "transform-art"].into_iter().enumerate() {
        let px = render_node_interior(&mut surface, &mut backend, FrameId(frame as u64 + 1), WINDOW_WIDTH, HEIGHT, clear, panel, 2)
            .unwrap_or_else(|e| panic!("{panel}: {e}"));
        assert!(has_non_uniform_pixels(&px.rgba), "{panel} painted uniform pixels");
        let node = surface.store().get_by_test_id(panel).expect(panel);
        let rect = backend.visual_rect_of(surface.store(), node).expect("laid out");
        let min_width = if panel == "transform-art" { 160.0 } else { 300.0 };
        assert!(rect.width > min_width && rect.x >= 0.0 && rect.x + rect.width <= WINDOW_WIDTH as f32, "{panel}: {rect:?}");
    }

    let png = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("gestures-showcase.png");
    write_screenshot(&png).expect("write PNG");
    assert!(std::fs::metadata(&png).expect("PNG exists").len() > 10_000);
}
