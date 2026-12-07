//! Live headless-Chrome `wasm-bindgen-test` browser mount & Canvas2D verification for
//! `packages/modules/canvas/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/canvas/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_canvas::parity::verify_canonical_parity_96x96;
use nativeview_canvas_showcase::web_mount::start_canvas_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn web_canvas_showcase_mounts_paints_canvas2d_and_switches_to_parity96() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-canvas-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_canvas_showcase(mount_id).expect("start_canvas_showcase");

    // 1. Live `<canvas>` element is mounted with `data-nv-draw-ops` and non-zero backing size.
    let canvas_el = container
        .query_selector("canvas[data-testid='showcase-canvas']")
        .expect("querySelector")
        .expect("mounted canvas[data-testid='showcase-canvas']");
    let draw_ops: usize = canvas_el
        .get_attribute("data-nv-draw-ops")
        .expect("data-nv-draw-ops attr")
        .parse()
        .expect("numeric draw ops");
    assert!(draw_ops > 0, "expected >0 draw ops on initial mount");

    let canvas: web_sys::HtmlCanvasElement = canvas_el
        .dyn_into()
        .expect("showcase-canvas must be HTMLCanvasElement");
    assert!(canvas.width() >= 640 && canvas.height() >= 280);

    let ctx: web_sys::CanvasRenderingContext2d = canvas
        .get_context("2d")
        .expect("getContext 2d")
        .expect("2d context")
        .dyn_into()
        .expect("CanvasRenderingContext2d");

    // Verify initial Primitives frame painted non-uniform pixels onto Canvas2D.
    let initial_data = ctx
        .get_image_data(0.0, 0.0, 200.0, 200.0)
        .expect("initial getImageData")
        .data()
        .0;
    let (pxs, _) = initial_data.as_chunks::<4>();
    let first = pxs[0];
    assert!(
        pxs.iter().any(|p| *p != first),
        "initial Canvas2D pixels must be non-blank"
    );

    // 2. Click Parity 96x96 button and verify canonical cross-host 96x96 probes on live Canvas2D.
    let parity_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='scene-btn-parity']")
        .expect("querySelector parity btn")
        .expect("parity button")
        .dyn_into()
        .expect("HtmlElement");
    parity_btn.click();
    handle.flush();

    let dpr = window.device_pixel_ratio().max(1.0);
    let parity_img = ctx
        .get_image_data(0.0, 0.0, (96.0 * dpr).round(), (96.0 * dpr).round())
        .expect("parity getImageData");
    let bw = parity_img.width();
    let bytes = parity_img.data().0;
    verify_canonical_parity_96x96(
        |x, y| {
            let sx = (((x as f64) + 0.5) * dpr).floor() as u32;
            let sy = (((y as f64) + 0.5) * dpr).floor() as u32;
            let idx = ((sy * bw + sx) as usize) * 4;
            [bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]]
        },
        2,
    )
    .expect("live Canvas2D Parity96 probes must match canonical parity");

    // 3. Click Step Frame button and verify Canvas::generation badge increments.
    let gen_before = container
        .query_selector("[data-testid='badge-gen']")
        .expect("query badge-gen")
        .expect("badge-gen")
        .text_content()
        .unwrap_or_default();
    let step_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='step-phase-btn']")
        .expect("query step btn")
        .expect("step button")
        .dyn_into()
        .expect("HtmlElement");
    step_btn.click();
    handle.flush();
    let gen_after = container
        .query_selector("[data-testid='badge-gen']")
        .expect("query badge-gen")
        .expect("badge-gen")
        .text_content()
        .unwrap_or_default();
    assert_ne!(gen_before, gen_after, "Step Frame must advance Canvas::generation");

    // 4. Dropping handle disarms CanvasWebSystem DPR watchers and detaches DOM cleanly.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    assert_eq!(
        nativeview_canvas_web::CanvasWebSystem::debug_dpr_watcher_counts().js_watchers,
        0
    );
    container.remove();
}
