//! Integration tests verifying Skia CPU rasterization across every interactive scene mode,
//! palette/clip/zoom controls, `DrawList` validation, and ephemeral `Canvas::generation` updates.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_canvas::{Canvas, CanvasOpRef, CanvasPaintSize, DrawList};
use nativeview_canvas_showcase::desktop::{
    canvas_generation, has_non_uniform_pixels, press_test_id, render_surface_rgba,
    run_headless_smoke, WINDOW_HEIGHT, WINDOW_WIDTH,
};
use nativeview_canvas_showcase::{
    build_showcase_draw_list, create_showcase_surface, SceneParams, ShowcasePalette, ShowcaseScene,
    CANVAS_HEIGHT, CANVAS_WIDTH,
};
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_store::FlatResource;
use nativeview_tables::TestIdExt;

#[test]
fn every_scene_draw_list_validates_and_covers_all_canonical_primitives() {
    let size = CanvasPaintSize::new(CANVAS_WIDTH, CANVAS_HEIGHT);
    let mut saw_clear = false;
    let mut saw_fill_rect = false;
    let mut saw_rounded_rect = false;
    let mut saw_circle = false;
    let mut saw_line = false;
    let mut saw_polyline = false;
    let mut saw_single_dot = false;
    let mut saw_clip = false;
    let mut saw_restore = false;

    for scene in ShowcaseScene::ALL {
        for clip_enabled in [false, true] {
            let params = SceneParams {
                scene,
                palette: ShowcasePalette::Ocean,
                clip_enabled,
                zoom_percent: 100,
                phase_step: 2,
            };
            let dl = build_showcase_draw_list(size, &params);
            assert!(dl.op_count() > 0, "scene {:?} must emit ops", scene);
            assert!(
                DrawList::validate(dl.words()),
                "scene {:?} emitted invalid flat DrawList words",
                scene
            );

            for op in dl.ops() {
                match op {
                    CanvasOpRef::Clear { .. } => saw_clear = true,
                    CanvasOpRef::FillRect { .. } => saw_fill_rect = true,
                    CanvasOpRef::FillRoundedRect { .. } => saw_rounded_rect = true,
                    CanvasOpRef::FillCircle { .. } => saw_circle = true,
                    CanvasOpRef::StrokeLine { .. } => saw_line = true,
                    CanvasOpRef::StrokePolyline { points, .. } => {
                        if points.len() == 1 {
                            saw_single_dot = true;
                        } else if points.len() >= 2 {
                            saw_polyline = true;
                        }
                    }
                    CanvasOpRef::ClipRect { .. } => saw_clip = true,
                    CanvasOpRef::RestoreClip => saw_restore = true,
                }
            }
        }
    }

    assert!(saw_clear, "missing clear op");
    assert!(saw_fill_rect, "missing fill_rect op");
    assert!(saw_rounded_rect, "missing fill_rounded_rect op");
    assert!(saw_circle, "missing fill_circle op");
    assert!(saw_line, "missing stroke_line op");
    assert!(saw_polyline, "missing multi-point stroke_polyline op");
    assert!(saw_single_dot, "missing 1-point round-dot stroke_polyline op");
    assert!(saw_clip, "missing clip_rect op");
    assert!(saw_restore, "missing restore_clip op");
}

#[test]
fn skia_renders_distinct_non_blank_pixels_for_every_interactive_scene_and_control() {
    let report = run_headless_smoke(None).expect("headless smoke should pass");
    assert_eq!(report.scenes_verified, ShowcaseScene::ALL.len());
    assert_eq!(report.distinct_scene_frames, ShowcaseScene::ALL.len());
    assert!(report.final_generation >= 5);

    let mut surface = create_showcase_surface(SurfaceId::ROOT);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_id = FrameId(1);
    let base_rgba =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("initial Skia render");
    assert!(has_non_uniform_pixels(&base_rgba));

    // Switching palette updates rasterized pixels and bumps generation.
    let gen0 = canvas_generation(&surface).expect("initial generation");
    press_test_id(&mut surface, ShowcasePalette::Sunset.test_id()).expect("press Sunset");
    frame_id = frame_id.next();
    let sunset_rgba =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render Sunset");
    assert_ne!(sunset_rgba, base_rgba);
    let gen1 = canvas_generation(&surface).expect("gen after palette");
    assert!(gen1 > gen0);

    // Toggling clip mask updates pixels and bumps generation.
    press_test_id(&mut surface, "toggle-clip-btn").expect("toggle clip");
    frame_id = frame_id.next();
    let clipped_rgba =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render clipped");
    assert_ne!(clipped_rgba, sunset_rgba);
    let gen2 = canvas_generation(&surface).expect("gen after clip");
    assert!(gen2 > gen1);

    // Cycling zoom updates pixels and bumps generation.
    press_test_id(&mut surface, "cycle-zoom-btn").expect("cycle zoom");
    frame_id = frame_id.next();
    let zoomed_rgba =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render zoomed");
    assert_ne!(zoomed_rgba, clipped_rgba);
    let gen3 = canvas_generation(&surface).expect("gen after zoom");
    assert!(gen3 > gen2);
}

#[test]
fn ephemeral_draw_list_updates_bump_generation_without_panics_and_update_pixels() {
    let mut surface = create_showcase_surface(SurfaceId::ROOT);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_id = FrameId(1);
    let initial_pixels =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("initial render");
    let initial_gen = canvas_generation(&surface).expect("initial gen");

    // Step across Telemetry sparkline frames repeatedly to confirm monotonic ephemeral updates.
    press_test_id(&mut surface, ShowcaseScene::Telemetry.test_id()).expect("select Telemetry");
    frame_id = frame_id.next();
    let mut prev_pixels =
        render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render Telemetry");
    let mut prev_gen = canvas_generation(&surface).expect("Telemetry gen");
    assert!(prev_gen > initial_gen);
    assert_ne!(prev_pixels, initial_pixels);

    let canvas_node = surface
        .store()
        .get_by_test_id("showcase-canvas")
        .expect("showcase-canvas node");

    for step in 0..4 {
        press_test_id(&mut surface, "step-phase-btn").expect("press step");
        frame_id = frame_id.next();
        let next_pixels =
            render_surface_rgba(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
                .expect("render stepped frame");
        let next_gen = canvas_generation(&surface).expect("stepped gen");
        assert!(
            next_gen > prev_gen,
            "step {step}: generation must advance ({prev_gen} -> {next_gen})"
        );
        assert_ne!(
            next_pixels, prev_pixels,
            "step {step}: rasterized pixels must update on ephemeral DrawList change"
        );
        let row = surface
            .store()
            .try_row::<Canvas>(canvas_node)
            .expect("canvas row");
        assert_eq!(row.generation(), next_gen);
        let dl = surface
            .store()
            .resource::<DrawList>(row.draw_list())
            .expect("ephemeral draw list");
        assert!(!dl.is_empty());
        prev_gen = next_gen;
        prev_pixels = next_pixels;
    }
}
