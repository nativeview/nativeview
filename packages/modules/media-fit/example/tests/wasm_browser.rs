//! Live headless-Chrome `wasm-bindgen-test` verification for `packages/modules/media-fit/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/media-fit/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_media_fit::{ImageFit, ImageSampling};
use nativeview_media_fit_showcase::state::{
    AnchorPreset, ContainerPreset, DecodeCapPreset, SourcePreset, fit_test_id, sampling_test_id,
};
use nativeview_media_fit_showcase::web::start_media_fit_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing clickable test_id")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn text_of(container: &web_sys::Element, test_id: &str) -> String {
    let selector = format!("[data-testid='{test_id}']");
    container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing text test_id")
        .text_content()
        .unwrap_or_default()
}

fn relative_rect(container: &web_sys::Element, parent_id: &str, child_id: &str) -> (f64, f64, f64, f64) {
    let parent = container
        .query_selector(&format!("[data-testid='{parent_id}']"))
        .expect("query parent")
        .expect("missing parent");
    let child = container
        .query_selector(&format!("[data-testid='{child_id}']"))
        .expect("query child")
        .expect("missing child");
    let pr = parent.get_bounding_client_rect();
    let cr = child.get_bounding_client_rect();
    (cr.left() - pr.left(), cr.top() - pr.top(), cr.width(), cr.height())
}

fn canvas_rgba(container: &web_sys::Element, test_id: &str) -> Vec<u8> {
    let canvas: web_sys::HtmlCanvasElement = container
        .query_selector(&format!("canvas[data-testid='{test_id}']"))
        .expect("query canvas")
        .expect("missing canvas")
        .dyn_into()
        .expect("HtmlCanvasElement");
    let w = canvas.width();
    let h = canvas.height();
    assert!(w > 0 && h > 0, "canvas {test_id} must have non-zero backing size");
    let ctx: web_sys::CanvasRenderingContext2d = canvas
        .get_context("2d")
        .expect("getContext(2d)")
        .expect("2d context")
        .dyn_into()
        .expect("CanvasRenderingContext2d");
    let data = ctx
        .get_image_data(0.0, 0.0, f64::from(w), f64::from(h))
        .expect("getImageData");
    data.data().0
}

fn is_non_uniform(rgba: &[u8]) -> bool {
    let pixels = rgba.as_chunks::<4>().0;
    let Some(first) = pixels.first() else {
        return false;
    };
    pixels.iter().any(|px| px != first)
}

fn assert_close(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= 1.5,
        "{label}: expected ~{expected:.1}, got {actual:.1}"
    );
}

#[wasm_bindgen_test]
fn media_fit_showcase_updates_dom_geometry_canvas_pixels_and_telemetry() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-media-fit-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_media_fit_showcase(mount_id).expect("start_media_fit_showcase");
    handle.flush();

    // 1. Default state: Landscape 16:9 (640x360) in Square (240x240) with Contain + Center.
    let (dx, dy, dw, dh) = relative_rect(&container, "stage-viewport", "stage-dst-rect");
    assert_close(dx, 0.0, "default Contain dst_x");
    assert_close(dy, 52.5, "default Contain dst_y");
    assert_close(dw, 240.0, "default Contain dst_w");
    assert_close(dh, 135.0, "default Contain dst_h");

    assert!(text_of(&container, "telemetry-src-rect").contains("(0.0, 0.0) 640.0x360.0"));
    assert!(text_of(&container, "telemetry-dst-rect").contains("(0.0, 52.5) 240.0x135.0"));
    assert!(text_of(&container, "telemetry-invariants").contains("PASS"));

    let contain_pixels = canvas_rgba(&container, "stage-canvas");
    assert!(is_non_uniform(&contain_pixels), "stage-canvas must render non-uniform pixels");
    let map_pixels = canvas_rgba(&container, "source-map-canvas");
    assert!(is_non_uniform(&map_pixels), "source-map-canvas must render non-uniform pixels");

    // 2. Switch to Cover: dst fills 240x240, src crops to (140, 0, 360, 360), pixels change.
    click_test_id(&container, fit_test_id(ImageFit::Cover));
    handle.flush();

    let (dx, dy, dw, dh) = relative_rect(&container, "stage-viewport", "stage-dst-rect");
    assert_close(dx, 0.0, "Cover dst_x");
    assert_close(dy, 0.0, "Cover dst_y");
    assert_close(dw, 240.0, "Cover dst_w");
    assert_close(dh, 240.0, "Cover dst_h");
    assert!(text_of(&container, "telemetry-src-rect").contains("(140.0, 0.0) 360.0x360.0"));
    assert!(text_of(&container, "telemetry-status").contains("Clipped=true"));

    let cover_center_pixels = canvas_rgba(&container, "stage-canvas");
    assert_ne!(contain_pixels, cover_center_pixels, "Cover must diverge visually from Contain");

    // 3. Switch anchors TopLeft vs BottomRight under Cover: live source-crop-rect & canvas shift.
    click_test_id(&container, AnchorPreset::TopLeft.test_id());
    handle.flush();
    let (cx_tl, _, cw_tl, _) = relative_rect(&container, "source-map-frame", "source-crop-rect");
    assert_close(cx_tl, 0.0, "Cover TopLeft crop_x");
    assert!(text_of(&container, "telemetry-src-rect").contains("(0.0, 0.0) 360.0x360.0"));
    let cover_tl_pixels = canvas_rgba(&container, "stage-canvas");

    click_test_id(&container, AnchorPreset::BottomRight.test_id());
    handle.flush();
    let (cx_br, _, cw_br, _) = relative_rect(&container, "source-map-frame", "source-crop-rect");
    assert_close(cw_tl, cw_br, "Cover crop width stays constant across anchors");
    assert!(
        cx_br > cx_tl + 50.0,
        "BottomRight anchor must shift live source-crop-rect right: tl={cx_tl:.1} br={cx_br:.1}"
    );
    assert!(text_of(&container, "telemetry-src-rect").contains("(280.0, 0.0) 360.0x360.0"));
    let cover_br_pixels = canvas_rgba(&container, "stage-canvas");
    assert_ne!(cover_tl_pixels, cover_br_pixels, "Cover TopLeft vs BottomRight must change pixels");

    // 4. Switch to Contain with BottomRight vs TopLeft: live stage-dst-rect shifts top <-> bottom.
    click_test_id(&container, fit_test_id(ImageFit::Contain));
    handle.flush();
    let (_, dy_br, _, _) = relative_rect(&container, "stage-viewport", "stage-dst-rect");
    assert_close(dy_br, 105.0, "Contain BottomRight dst_y");

    click_test_id(&container, AnchorPreset::TopLeft.test_id());
    handle.flush();
    let (_, dy_tl, _, _) = relative_rect(&container, "stage-viewport", "stage-dst-rect");
    assert_close(dy_tl, 0.0, "Contain TopLeft dst_y");

    // 5. Small 120x80 exercises ScaleDown (120x80) vs Contain (240x160).
    click_test_id(&container, AnchorPreset::Center.test_id());
    click_test_id(&container, SourcePreset::Small120x80.test_id());
    click_test_id(&container, fit_test_id(ImageFit::ScaleDown));
    handle.flush();
    let (sd_x, sd_y, sd_w, sd_h) = relative_rect(&container, "stage-viewport", "stage-dst-rect");
    assert_close(sd_x, 60.0, "Small ScaleDown dst_x");
    assert_close(sd_y, 80.0, "Small ScaleDown dst_y");
    assert_close(sd_w, 120.0, "Small ScaleDown dst_w");
    assert_close(sd_h, 80.0, "Small ScaleDown dst_h");

    click_test_id(&container, fit_test_id(ImageFit::Contain));
    handle.flush();
    let (_, _, c_w, c_h) = relative_rect(&container, "stage-viewport", "stage-dst-rect");
    assert_close(c_w, 240.0, "Small Contain dst_w");
    assert_close(c_h, 160.0, "Small Contain dst_h");

    // 6. Portrait 9:16 + Wide container + 256px decode cap + Cover magnifies (144x256 -> 340x192)
    //    and deterministically resolves Auto -> Linear, High -> Cubic, Nearest -> Nearest.
    click_test_id(&container, SourcePreset::Portrait9x16.test_id());
    click_test_id(&container, ContainerPreset::Wide.test_id());
    click_test_id(&container, DecodeCapPreset::Px256.test_id());
    click_test_id(&container, fit_test_id(ImageFit::Cover));
    click_test_id(&container, sampling_test_id(ImageSampling::Auto));
    handle.flush();

    let vp = container
        .query_selector("[data-testid='stage-viewport']")
        .expect("query stage-viewport")
        .expect("stage-viewport")
        .get_bounding_client_rect();
    assert_close(vp.width(), 340.0, "Wide viewport width");
    assert_close(vp.height(), 192.0, "Wide viewport height");
    for (sampling, expected_mode) in [
        (ImageSampling::Auto, "Sampling: Linear"),
        (ImageSampling::High, "Sampling: Cubic"),
        (ImageSampling::Nearest, "Sampling: Nearest"),
    ] {
        click_test_id(&container, sampling_test_id(sampling));
        handle.flush();
        let decoded = text_of(&container, "telemetry-decoded");
        assert!(
            decoded.contains("144x256")
                && decoded.contains(expected_mode)
                && decoded.contains("minify=false"),
            "expected 144x256 + {expected_mode} + minify=false for {sampling:?}, got `{decoded}`"
        );
        assert!(text_of(&container, "telemetry-invariants").contains("PASS"));
    }

    // 7. Clean unmount on drop.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
