//! Integration tests verifying `<Canvas>` interior CPU-Skia pixels across every interactive
//! scene mode, canonical 96x96 cross-host parity probes, palette/clip/zoom controls, `DrawList`
//! validation, and ephemeral `Canvas::generation` updates.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_canvas::parity::verify_canonical_parity_96x96;
use nativeview_canvas::{Canvas, CanvasOpRef, CanvasPaintSize, DrawList};
use nativeview_canvas_showcase::desktop::{
    canvas_generation, has_non_uniform_pixels, press_test_id, render_canvas_interior,
    run_headless_smoke, WINDOW_HEIGHT, WINDOW_WIDTH,
};
use nativeview_canvas_showcase::{
    build_showcase_draw_list, SceneParams, ShowcaseApp, ShowcasePalette, CanvasScene,
    CANVAS_HEIGHT, CANVAS_WIDTH,
};
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_store::FlatResource;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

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

    for scene in CanvasScene::ALL {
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
fn canvas_interior_renders_distinct_non_blank_pixels_and_passes_canonical_parity() {
    // Non-vacuous proof: without `CanvasSkiaSystem`, the cropped `<Canvas>` interior is blank/uniform.
    {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank_interior = render_canvas_interior(
            &mut surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render without CanvasSkiaSystem");
        assert!(
            !has_non_uniform_pixels(&blank_interior.rgba),
            "cropped canvas interior must be uniform when CanvasSkiaSystem is unregistered"
        );
    }

    // Full headless smoke validates all 4 scenes' cropped canvas interiors + Parity96 pixel probes.
    let report = run_headless_smoke(None).expect("headless smoke should pass");
    assert_eq!(report.scenes_verified, CanvasScene::ALL.len());
    assert_eq!(report.distinct_scene_frames, CanvasScene::ALL.len());
    assert!(report.final_generation >= 5);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_id = FrameId(1);
    let base =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("initial Skia canvas interior render");
    assert_eq!(base.width, CANVAS_WIDTH as u32);
    assert_eq!(base.height, CANVAS_HEIGHT as u32);
    assert!(has_non_uniform_pixels(&base.rgba));

    // Switching palette updates canvas interior pixels directly and bumps generation.
    let gen0 = canvas_generation(&surface).expect("initial generation");
    press_test_id(&mut surface, ShowcasePalette::Sunset.test_id()).expect("press Sunset");
    frame_id = frame_id.next();
    let sunset =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render Sunset canvas interior");
    assert_ne!(sunset.rgba, base.rgba);
    let gen1 = canvas_generation(&surface).expect("gen after palette");
    assert!(gen1 > gen0);

    // Toggling clip mask updates canvas interior pixels directly and bumps generation.
    press_test_id(&mut surface, "toggle-clip-btn").expect("toggle clip");
    frame_id = frame_id.next();
    let clipped =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render clipped canvas interior");
    assert_ne!(clipped.rgba, sunset.rgba);
    let gen2 = canvas_generation(&surface).expect("gen after clip");
    assert!(gen2 > gen1);

    // Cycling zoom updates canvas interior pixels directly and bumps generation.
    press_test_id(&mut surface, "cycle-zoom-btn").expect("cycle zoom");
    frame_id = frame_id.next();
    let zoomed =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render zoomed canvas interior");
    assert_ne!(zoomed.rgba, clipped.rgba);
    let gen3 = canvas_generation(&surface).expect("gen after zoom");
    assert!(gen3 > gen2);

    // Switching to Parity96 verifies every single-source canonical 96x96 probe bit-exactly.
    press_test_id(&mut surface, CanvasScene::Parity96.test_id()).expect("select Parity96");
    frame_id = frame_id.next();
    let parity =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render Parity96 canvas interior");
    verify_canonical_parity_96x96(|x, y| parity.pixel(x, y), 0)
        .expect("canonical 96x96 parity probes must match bit-exactly on canvas interior");
}

#[test]
fn ephemeral_draw_list_updates_bump_generation_without_panics_and_update_canvas_pixels() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());

    let mut frame_id = FrameId(1);
    let initial =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("initial render");
    let initial_gen = canvas_generation(&surface).expect("initial gen");

    // Step across Telemetry sparkline frames repeatedly to confirm monotonic ephemeral updates.
    press_test_id(&mut surface, CanvasScene::Telemetry.test_id()).expect("select Telemetry");
    frame_id = frame_id.next();
    let mut prev =
        render_canvas_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render Telemetry");
    let mut prev_gen = canvas_generation(&surface).expect("Telemetry gen");
    assert!(prev_gen > initial_gen);
    assert_ne!(prev.rgba, initial.rgba);

    let canvas_node = surface
        .store()
        .get_by_test_id("showcase-canvas")
        .expect("showcase-canvas node");

    for step in 0..4 {
        press_test_id(&mut surface, "step-phase-btn").expect("press step");
        frame_id = frame_id.next();
        let next = render_canvas_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render stepped frame");
        let next_gen = canvas_generation(&surface).expect("stepped gen");
        assert!(
            next_gen > prev_gen,
            "step {step}: generation must advance ({prev_gen} -> {next_gen})"
        );
        assert_ne!(
            next.rgba, prev.rgba,
            "step {step}: canvas interior pixels must update on ephemeral DrawList change"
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
        prev = next;
    }
}
