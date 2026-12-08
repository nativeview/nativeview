//! Live headless-Chrome `wasm-bindgen-test` browser mount & Canvas2D pixel verification for
//! `packages/modules/gpu-canvas/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/gpu-canvas/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_gpu_canvas_showcase::web::start_gpu_canvas_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing target element")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn text_by_test_id(container: &web_sys::Element, test_id: &str) -> String {
    let selector = format!("[data-testid='{test_id}']");
    container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing target element")
        .text_content()
        .unwrap_or_default()
}

fn sample_canvas_rgba(ctx: &web_sys::CanvasRenderingContext2d, w: f64, h: f64) -> Vec<u8> {
    ctx.get_image_data(0.0, 0.0, w, h)
        .expect("getImageData")
        .data()
        .0
}

fn diff_pixel_count(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

#[wasm_bindgen_test]
fn web_gpu_canvas_showcase_renders_switches_presets_pans_zooms_o1_and_picks() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-gpu-canvas-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_gpu_canvas_showcase(mount_id).expect("start_gpu_canvas_showcase");

    // 1. Live `<canvas data-testid='showcase-viewport'>` mounted with non-blank rendered pixels.
    let canvas_el = container
        .query_selector("canvas[data-testid='showcase-viewport']")
        .expect("querySelector")
        .expect("mounted canvas[data-testid='showcase-viewport']");
    let canvas: web_sys::HtmlCanvasElement = canvas_el
        .dyn_into()
        .expect("showcase-viewport must be HTMLCanvasElement");
    assert!(
        canvas.width() >= 720 && canvas.height() >= 340,
        "unexpected canvas backing size {}x{}",
        canvas.width(),
        canvas.height()
    );
    let ctx: web_sys::CanvasRenderingContext2d = canvas
        .get_context("2d")
        .expect("getContext 2d")
        .expect("2d context")
        .dyn_into()
        .expect("CanvasRenderingContext2d");

    let sample_w = f64::from(canvas.width()).min(720.0);
    let sample_h = f64::from(canvas.height()).min(340.0);

    let cluster_px = sample_canvas_rgba(&ctx, sample_w, sample_h);
    let first = &cluster_px[0..4];
    assert!(
        cluster_px.as_chunks::<4>().0.iter().any(|p| p != first),
        "initial Cluster Network frame must paint non-uniform pixels"
    );

    let prims_cluster = text_by_test_id(&container, "badge-prims");
    assert!(
        prims_cluster.contains("Prims: 52"),
        "expected 52 primitives in Cluster Network, got: {prims_cluster}"
    );

    let label_count = container
        .query_selector_all("[data-testid='showcase-label-layer'] > *")
        .expect("query placed labels")
        .length();
    assert!(
        label_count >= 10,
        "expected >= 10 greedy placed labels on Cluster Network, got {label_count}"
    );

    // 2. Switch to Chip Topology and verify telemetry + canvas pixels update.
    click_test_id(&container, "preset-btn-chip");
    handle.flush();
    let chip_px = sample_canvas_rgba(&ctx, sample_w, sample_h);
    let chip_diff = diff_pixel_count(&cluster_px, &chip_px);
    assert!(
        chip_diff >= 3_000,
        "switching Cluster Network -> Chip Topology changed only {chip_diff} pixels"
    );
    let prims_chip = text_by_test_id(&container, "badge-prims");
    assert_ne!(prims_chip, prims_cluster);

    // 3. Switch to Stress 1k and verify O(1) zoom + pan keep GeoGen constant while updating
    //    VisibleCounts, Zoom badge, and rendered Canvas2D pixels.
    click_test_id(&container, "preset-btn-stress");
    handle.flush();
    let prims_stress = text_by_test_id(&container, "badge-prims");
    assert!(
        prims_stress.contains("Prims: 1050"),
        "expected 1050 primitives in Stress 1k, got: {prims_stress}"
    );
    let stress_fit_px = sample_canvas_rgba(&ctx, sample_w, sample_h);
    let geo_gen_before = text_by_test_id(&container, "badge-geo-gen");
    let visible_before = text_by_test_id(&container, "badge-visible");
    let cam_before = text_by_test_id(&container, "badge-cam");

    click_test_id(&container, "zoom-in-btn");
    click_test_id(&container, "zoom-in-btn");
    click_test_id(&container, "zoom-in-btn");
    handle.flush();
    let stress_zoomed_px = sample_canvas_rgba(&ctx, sample_w, sample_h);
    let zoom_diff = diff_pixel_count(&stress_fit_px, &stress_zoomed_px);
    assert!(
        zoom_diff >= 3_000,
        "zooming into Stress 1k changed only {zoom_diff} pixels"
    );

    click_test_id(&container, "pan-right-btn");
    handle.flush();
    let stress_panned_px = sample_canvas_rgba(&ctx, sample_w, sample_h);
    let pan_diff = diff_pixel_count(&stress_zoomed_px, &stress_panned_px);
    assert!(
        pan_diff >= 2_000,
        "panning Stress 1k changed only {pan_diff} pixels"
    );

    let geo_gen_after = text_by_test_id(&container, "badge-geo-gen");
    let visible_after = text_by_test_id(&container, "badge-visible");
    let cam_after = text_by_test_id(&container, "badge-cam");
    assert_eq!(
        geo_gen_after, geo_gen_before,
        "O(1) pan/zoom must keep geometry_generation unchanged ({geo_gen_before} vs {geo_gen_after})"
    );
    assert_ne!(
        visible_after, visible_before,
        "zoom/pan into Stress 1k must update frustum-culled VisibleCounts ({visible_before})"
    );
    assert_ne!(
        cam_after, cam_before,
        "zoom/pan must update camera zoom & placed label telemetry"
    );

    // 4. Spatial picking (`SpatialGrid2D::pick_world`) updates picked PrimitiveId telemetry.
    click_test_id(&container, "preset-btn-cluster");
    handle.flush();
    let pick_before = text_by_test_id(&container, "badge-picked");
    assert_eq!(pick_before, "Pick: none");

    click_test_id(&container, "pick-probe-btn");
    handle.flush();
    let pick_after_1 = text_by_test_id(&container, "badge-picked");
    assert!(
        pick_after_1.contains("Circle #205") && pick_after_1.contains("Sched"),
        "first spatial probe should hit Sched circle #205, got: {pick_after_1}"
    );
    let pick_detail = text_by_test_id(&container, "pick-detail");
    assert!(
        pick_detail.contains("PrimitiveId(205)"),
        "expected SpatialGrid2D detail for PrimitiveId(205), got: {pick_detail}"
    );

    click_test_id(&container, "pick-probe-btn");
    handle.flush();
    let pick_after_2 = text_by_test_id(&container, "badge-picked");
    assert!(
        pick_after_2.contains("Rect #104") && pick_after_2.contains("Telemetry Bus"),
        "second spatial probe should hit Telemetry Bus rect #104, got: {pick_after_2}"
    );

    // 5. Dropping handle detaches DOM and disarms DPR watchers cleanly.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    assert_eq!(
        nativeview_canvas_web::CanvasWebSystem::debug_dpr_watcher_counts().js_watchers,
        0
    );
    container.remove();
}
