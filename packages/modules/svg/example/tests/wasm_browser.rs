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
    assert!(
        initial_paths >= 6,
        "Icons & Tint must render multiple <path> elements, got {initial_paths}"
    );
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

    // 3. Switching tint (including `Inherited`) updates `--nv-svg-tint` via the zero-HTML-rewrite
    //    CSS fast path without replacing child `<path>` DOM nodes.
    let probe_path = svg_el
        .query_selector("path")
        .expect("query probe path")
        .expect("first path");
    probe_path
        .set_attribute("data-nv-probe", "kept")
        .expect("tag probe path");

    let get_tint = || {
        window
            .get_computed_style(&svg_el)
            .expect("getComputedStyle")
            .expect("computed style")
            .get_property_value("--nv-svg-tint")
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let tint_ocean = get_tint();
    assert!(!tint_ocean.is_empty(), "Ocean tint must set --nv-svg-tint");

    let sunset_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='tint-btn-sunset']")
        .expect("query sunset btn")
        .expect("sunset btn")
        .dyn_into()
        .expect("HtmlElement");
    sunset_btn.click();
    handle.flush();
    let tint_sunset = get_tint();
    assert_ne!(
        tint_ocean, tint_sunset,
        "switching tint to Sunset must update --nv-svg-tint ({tint_ocean:?} -> {tint_sunset:?})"
    );

    let inherited_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='tint-btn-inherited']")
        .expect("query inherited btn")
        .expect("inherited btn")
        .dyn_into()
        .expect("HtmlElement");
    inherited_btn.click();
    handle.flush();
    let tint_inherited = get_tint();
    assert!(
        tint_inherited.is_empty(),
        "Inherited tint must clear --nv-svg-tint so currentColor takes over, got: {tint_inherited:?}"
    );
    let surviving_probe = svg_el
        .query_selector("path[data-nv-probe='kept']")
        .expect("query probe");
    assert!(
        surviving_probe.is_some(),
        "tint toggles must NOT rewrite inline <svg> innerHTML"
    );

    // 4. RTL Mirroring: verify LTR stays unmirrored (left-side geometry), toggling to RTL flips
    //    both computed `scale: -1 1` AND live rendered `<path>` bounding-rect geometry to the
    //    right half, and toggling does NOT rewrite `<path>` DOM nodes.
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
    let ltr_scale = window
        .get_computed_style(&svg_el)
        .expect("getComputedStyle")
        .expect("computed style")
        .get_property_value("scale")
        .unwrap_or_default();
    assert_eq!(
        ltr_scale.trim(),
        "none",
        "LTR directional <svg> must stay unmirrored, got scale={ltr_scale:?}"
    );

    let arrow_path = svg_el
        .query_selector("path")
        .expect("query arrow path")
        .expect("arrow path");
    arrow_path
        .set_attribute("data-nv-rtl-probe", "kept")
        .expect("tag rtl probe");
    let svg_rect_ltr = svg_el.get_bounding_client_rect();
    let path_rect_ltr = arrow_path.get_bounding_client_rect();
    let svg_mid_ltr = svg_rect_ltr.left() + svg_rect_ltr.width() * 0.5;
    let path_mid_ltr = path_rect_ltr.left() + path_rect_ltr.width() * 0.5;
    assert!(
        path_mid_ltr < svg_mid_ltr,
        "LTR asymmetric arrow must render on the LEFT half: path_cx={path_mid_ltr} svg_cx={svg_mid_ltr}"
    );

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
    let rtl_scale = window
        .get_computed_style(&svg_el)
        .expect("getComputedStyle")
        .expect("computed style")
        .get_property_value("scale")
        .unwrap_or_default();
    assert!(
        rtl_scale.contains("-1"),
        "RTL directional <svg> must resolve independent `scale: -1 1`, got: {rtl_scale:?}"
    );
    assert!(
        svg_el
            .query_selector("path[data-nv-rtl-probe='kept']")
            .expect("query rtl probe")
            .is_some(),
        "RTL toggle must NOT rewrite inline <svg> innerHTML"
    );
    let svg_rect_rtl = svg_el.get_bounding_client_rect();
    let path_rect_rtl = arrow_path.get_bounding_client_rect();
    let svg_mid_rtl = svg_rect_rtl.left() + svg_rect_rtl.width() * 0.5;
    let path_mid_rtl = path_rect_rtl.left() + path_rect_rtl.width() * 0.5;
    assert!(
        path_mid_rtl > svg_mid_rtl,
        "RTL mirrored arrow must flip to the RIGHT half: path_cx={path_mid_rtl} svg_cx={svg_mid_rtl}"
    );

    // 5. Verify `:dir(rtl){scale:-1 1}` honors nested `dir="ltr"` inside `dir="rtl"` (stays
    //    unmirrored) AND composes with inline `style="transform:..."` without clobbering.
    let nested_host = document.create_element("div").expect("rtl host");
    nested_host.set_attribute("dir", "rtl").expect("set rtl");
    let ltr_subtree = document.create_element("div").expect("ltr subtree");
    ltr_subtree.set_attribute("dir", "ltr").expect("set ltr");
    let nested_svg = document
        .create_element_ns(Some("http://www.w3.org/2000/svg"), "svg")
        .expect("create nested svg");
    nested_svg
        .set_attribute("data-nv-mirror", "directional")
        .expect("set mirror");
    ltr_subtree.append_child(&nested_svg).expect("append nested svg");
    nested_host.append_child(&ltr_subtree).expect("append ltr subtree");

    let composed_svg = document
        .create_element_ns(Some("http://www.w3.org/2000/svg"), "svg")
        .expect("create composed svg");
    composed_svg
        .set_attribute("data-nv-mirror", "directional")
        .expect("set mirror");
    composed_svg
        .set_attribute("style", "transform:translateX(12px)")
        .expect("set inline transform");
    nested_host.append_child(&composed_svg).expect("append composed svg");
    container.append_child(&nested_host).expect("append nested host");

    let nested_scale = window
        .get_computed_style(&nested_svg)
        .expect("style")
        .expect("computed")
        .get_property_value("scale")
        .unwrap_or_default();
    assert_eq!(
        nested_scale.trim(),
        "none",
        "nested dir=\"ltr\" inside dir=\"rtl\" must stay unmirrored, got scale={nested_scale:?}"
    );
    let composed_style = window
        .get_computed_style(&composed_svg)
        .expect("style")
        .expect("computed");
    let composed_scale = composed_style.get_property_value("scale").unwrap_or_default();
    let composed_transform = composed_style.get_property_value("transform").unwrap_or_default();
    assert!(
        composed_scale.contains("-1"),
        "RTL directional <svg> with inline transform must still apply scale:-1 1, got {composed_scale:?}"
    );
    assert!(
        composed_transform.contains("12"),
        "inline style transform must compose with scale:-1 1 rather than being clobbered, got {composed_transform:?}"
    );
    nested_host.remove();

    // 6. Cycling zoom updates the `<svg viewBox>` attribute.
    let zoom_btn: web_sys::HtmlElement = container
        .query_selector("[data-testid='cycle-zoom-btn']")
        .expect("query zoom btn")
        .expect("zoom btn")
        .dyn_into()
        .expect("HtmlElement");
    zoom_btn.click();
    handle.flush();
    let vb_zoomed = svg_el.get_attribute("viewBox").expect("zoomed viewBox");
    assert_ne!(
        vb_zoomed, vb_initial,
        "Zoom toggle must update viewBox ({vb_initial} -> {vb_zoomed})"
    );

    // 7. Dropping handle detaches DOM cleanly.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
