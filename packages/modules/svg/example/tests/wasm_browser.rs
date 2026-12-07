//! Live headless-Chrome `wasm-bindgen-test` browser mount & inline `<svg>` DOM verification for
//! `packages/modules/svg/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/svg/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_svg_showcase::web_mount::start_svg_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn web_svg_showcase_mounts_inline_svg_updates_paths_tint_rtl_mirror_and_unmounts_cleanly() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-svg-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_svg_showcase(mount_id).expect("start_svg_showcase");

    // 1. Real SVG-namespace `<svg data-testid='showcase-svg'>` with `viewBox` and `<path>` children.
    let svg_el = container
        .query_selector("svg[data-testid='showcase-svg']")
        .expect("querySelector")
        .expect("mounted svg[data-testid='showcase-svg']");
    assert_eq!(
        svg_el.namespace_uri().as_deref(),
        Some("http://www.w3.org/2000/svg"),
        "showcase-svg must be created in SVG namespace"
    );
    let vb_initial = svg_el.get_attribute("viewBox").expect("viewBox attr");
    assert_eq!(vb_initial, "0 0 320 140");
    let initial_paths = svg_el.query_selector_all("path").expect("query paths").length();
    assert!(initial_paths >= 6, "Icons & Tint must render multiple <path> elements, got {initial_paths}");
    let initial_html = svg_el.inner_html();
    assert!(
        initial_html.contains("var(--nv-svg-tint,currentColor)"),
        "expected currentColor tint variable in SVG markup: {initial_html}"
    );

    // 2. Switching to Bezier & FillRules updates `<path>` markup including `fill-rule="evenodd"`.
    let bezier_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='scene-btn-bezier']")
        .expect("query bezier btn")
        .expect("bezier btn")
        .dyn_into()
        .expect("HtmlElement");
    bezier_btn.click();
    handle.flush();
    let bezier_html = svg_el.inner_html();
    assert_ne!(bezier_html, initial_html, "scene switch must update inline <svg> markup");
    assert!(
        bezier_html.contains("fill-rule=\"evenodd\""),
        "Bezier & FillRules must emit fill-rule=\"evenodd\": {bezier_html}"
    );

    // 3. Switching tint updates the computed `--nv-svg-tint` CSS variable without losing paths.
    let tint_before = window
        .get_computed_style(&svg_el)
        .expect("getComputedStyle")
        .expect("computed style")
        .get_property_value("--nv-svg-tint")
        .unwrap_or_default();
    let sunset_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='tint-btn-sunset']")
        .expect("query sunset btn")
        .expect("sunset btn")
        .dyn_into()
        .expect("HtmlElement");
    sunset_btn.click();
    handle.flush();
    let tint_after = window
        .get_computed_style(&svg_el)
        .expect("getComputedStyle")
        .expect("computed style")
        .get_property_value("--nv-svg-tint")
        .unwrap_or_default();
    assert_ne!(
        tint_before.trim(),
        tint_after.trim(),
        "switching tint must update computed --nv-svg-tint ({tint_before:?} -> {tint_after:?})"
    );

    // 4. Switching to RTL Mirroring sets `data-nv-mirror="directional"`, and toggling Direction
    //    sets `dir="rtl"` AND applies the live CSS `transform: scaleX(-1)` (`matrix(-1, 0, 0, 1, 0, 0)`)!
    let rtl_scene_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='scene-btn-rtl']")
        .expect("query rtl scene btn")
        .expect("rtl scene btn")
        .dyn_into()
        .expect("HtmlElement");
    rtl_scene_btn.click();
    handle.flush();
    assert_eq!(
        svg_el.get_attribute("data-nv-mirror").as_deref(),
        Some("directional"),
        "RTL Mirroring scene must set data-nv-mirror=\"directional\""
    );
    assert_eq!(svg_el.get_attribute("dir").as_deref(), Some("ltr"));

    let toggle_dir_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='toggle-dir-btn']")
        .expect("query dir btn")
        .expect("dir btn")
        .dyn_into()
        .expect("HtmlElement");
    toggle_dir_btn.click();
    handle.flush();
    assert_eq!(
        svg_el.get_attribute("dir").as_deref(),
        Some("rtl"),
        "toggling Direction must set dir=\"rtl\" on showcase-svg"
    );
    let computed_transform = window
        .get_computed_style(&svg_el)
        .expect("getComputedStyle")
        .expect("computed style")
        .get_property_value("transform")
        .unwrap_or_default();
    assert!(
        computed_transform.contains("-1"),
        "RTL directional <svg> must resolve scaleX(-1) transform, got: {computed_transform:?}"
    );

    // 5. Cycling zoom updates the `<svg viewBox>` attribute.
    let zoom_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='cycle-zoom-btn']")
        .expect("query zoom btn")
        .expect("zoom btn")
        .dyn_into()
        .expect("HtmlElement");
    zoom_btn.click();
    handle.flush();
    let vb_zoomed = svg_el.get_attribute("viewBox").expect("zoomed viewBox");
    assert_ne!(vb_zoomed, vb_initial, "Zoom toggle must update viewBox ({vb_initial} -> {vb_zoomed})");

    // 6. Dropping handle detaches DOM cleanly.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
