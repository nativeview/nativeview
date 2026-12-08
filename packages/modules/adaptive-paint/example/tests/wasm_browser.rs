//! Live headless-Chrome `wasm-bindgen-test` DOM verification for
//! `packages/modules/adaptive-paint/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/adaptive-paint/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_adaptive_paint_showcase::app::{
    BRAND_CARD_TEST_ID, CANVAS_TEST_ID, FIXED_CARD_TEST_ID, SANDBOX_CARD_TEST_ID,
};
use nativeview_adaptive_paint_showcase::web::start_adaptive_paint_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn query_test_id(container: &web_sys::Element, test_id: &str) -> web_sys::Element {
    let selector = format!("[data-testid='{test_id}']");
    container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing element with data-testid")
}

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let el: web_sys::HtmlElement = query_test_id(container, test_id)
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn text_of(container: &web_sys::Element, test_id: &str) -> String {
    query_test_id(container, test_id)
        .text_content()
        .unwrap_or_default()
}

fn computed_prop(window: &web_sys::Window, el: &web_sys::Element, prop: &str) -> String {
    window
        .get_computed_style(el)
        .expect("getComputedStyle")
        .expect("computed style")
        .get_property_value(prop)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

#[wasm_bindgen_test]
fn adaptive_paint_web_toggles_light_dark_updates_colors_and_sparse_row_telemetry() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-adaptive-paint-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_adaptive_paint_showcase(mount_id).expect("start_adaptive_paint_showcase");
    handle.flush();

    // 1. Initial Light mode telemetry & rendered colors.
    assert!(text_of(&container, "telemetry-scheme").contains("Light"));
    assert!(text_of(&container, "telemetry-rows").contains("12 / 13"));
    assert!(text_of(&container, "telemetry-fixed-proof").contains("Fixed card rows: 0"));

    let canvas = query_test_id(&container, CANVAS_TEST_ID);
    let brand_card = query_test_id(&container, BRAND_CARD_TEST_ID);
    let brand_title = query_test_id(&container, "brand-card-title");
    let fixed_card = query_test_id(&container, FIXED_CARD_TEST_ID);

    let light_canvas_bg = computed_prop(&window, &canvas, "background-color");
    let light_brand_bg = computed_prop(&window, &brand_card, "background-color");
    let light_brand_fg = computed_prop(&window, &brand_title, "color");
    let light_fixed_bg = computed_prop(&window, &fixed_card, "background-color");

    assert_eq!(light_canvas_bg, "rgb(248, 250, 252)");
    assert_eq!(light_brand_bg, "rgb(238, 242, 255)");
    assert_eq!(light_brand_fg, "rgb(49, 46, 129)");
    assert_eq!(light_fixed_bg, "rgb(30, 41, 59)");

    // 2. Toggle Light -> Dark and verify adaptive colors switch while Fixed RGBA stays identical.
    click_test_id(&container, "scheme-btn-dark");
    handle.flush();

    assert!(text_of(&container, "telemetry-scheme").contains("Dark"));
    let dark_canvas_bg = computed_prop(&window, &canvas, "background-color");
    let dark_brand_bg = computed_prop(&window, &brand_card, "background-color");
    let dark_brand_fg = computed_prop(&window, &brand_title, "color");
    let dark_fixed_bg = computed_prop(&window, &fixed_card, "background-color");

    assert_eq!(dark_canvas_bg, "rgb(15, 23, 42)");
    assert_eq!(dark_brand_bg, "rgb(30, 27, 75)");
    assert_eq!(dark_brand_fg, "rgb(224, 231, 255)");
    assert_ne!(light_canvas_bg, dark_canvas_bg);
    assert_ne!(light_brand_bg, dark_brand_bg);
    assert_ne!(light_brand_fg, dark_brand_fg);
    assert_eq!(
        light_fixed_bg, dark_fixed_bg,
        "fixed-rgba-card background must stay invariant between Light and Dark"
    );

    // 3. Exercise Tier 2 (SemanticTone::Attention) and Tier 3 (Fixed RGBA -> row count 12 -> 11).
    let sandbox_card = query_test_id(&container, SANDBOX_CARD_TEST_ID);

    click_test_id(&container, "tier-btn-pair");
    click_test_id(&container, "tone-btn-attention");
    handle.flush();
    assert!(text_of(&container, "sandbox-row-fields").contains("bg_tone: Attention"));
    assert!(text_of(&container, "telemetry-rows").contains("12 / 13"));
    assert_eq!(
        computed_prop(&window, &sandbox_card, "background-color"),
        "rgb(127, 29, 29)"
    );
    assert_eq!(
        computed_prop(&window, &sandbox_card, "border-top-color"),
        "rgb(239, 68, 68)"
    );

    click_test_id(&container, "tier-btn-fixed");
    handle.flush();
    assert!(text_of(&container, "sandbox-row-fields").contains("DETACHED (0 B)"));
    assert!(text_of(&container, "telemetry-rows").contains("11 / 13"));
    assert_eq!(
        computed_prop(&window, &sandbox_card, "background-color"),
        "rgb(51, 65, 85)"
    );
    assert_eq!(
        computed_prop(&window, &sandbox_card, "border-top-color"),
        "rgb(148, 163, 184)"
    );

    // 4. Click Accent swatch in gallery -> jumps back to Tier 1 SystemColor::Accent (rows 11 -> 12).
    click_test_id(&container, "swatch-card-accent");
    handle.flush();
    assert!(text_of(&container, "sandbox-row-fields").contains("bg_system: Accent"));
    assert!(text_of(&container, "telemetry-rows").contains("12 / 13"));
    assert_eq!(
        computed_prop(&window, &sandbox_card, "background-color"),
        "rgb(96, 165, 250)"
    );
    assert_eq!(
        computed_prop(&window, &sandbox_card, "border-top-color"),
        "rgb(100, 116, 139)"
    );

    // 5. Toggle back to Light via scheme-toggle-btn and verify clean restoration.
    click_test_id(&container, "scheme-toggle-btn");
    handle.flush();
    assert!(text_of(&container, "telemetry-scheme").contains("Light"));
    assert_eq!(
        computed_prop(&window, &canvas, "background-color"),
        "rgb(248, 250, 252)"
    );
    assert_eq!(
        computed_prop(&window, &sandbox_card, "background-color"),
        "rgb(37, 99, 235)"
    );
    assert_eq!(
        computed_prop(&window, &sandbox_card, "border-top-color"),
        "rgb(148, 163, 184)"
    );

    // 6. Clean unmount on drop.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
