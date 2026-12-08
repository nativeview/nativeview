//! Live headless-Chrome `wasm-bindgen-test` browser mount & DOM verification for
//! `packages/modules/gauge/example`: verifies native `<meter>` attributes for Linear gauges,
//! `<div role="meter">` + inline SVG ring for Circular gauges, dynamic value/range/tint updates,
//! inherited `currentColor` when `tint: None`, and `aria-label` / `aria-valuetext`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/gauge/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_gauge_showcase::state::{GaugeStep, GaugeTint};
use nativeview_gauge_showcase::web_mount::start_gauge_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let btn: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector button")
        .expect("missing button")
        .dyn_into()
        .expect("HtmlElement");
    btn.click();
}

#[wasm_bindgen_test]
fn web_gauge_showcase_renders_meter_and_svg_ring_with_dynamic_updates_and_aria() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-gauge-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_gauge_showcase(mount_id).expect("start_gauge_showcase");

    // 1. Linear gauge mounts as native `<meter>` with min/max/value and ARIA attributes.
    let linear = container
        .query_selector("meter[data-testid='showcase-gauge-linear']")
        .expect("query linear meter")
        .expect("mounted <meter data-testid='showcase-gauge-linear'>");
    assert!(
        linear.tag_name().eq_ignore_ascii_case("meter"),
        "expected <meter>, got {}",
        linear.tag_name()
    );
    assert_eq!(linear.get_attribute("data-nv-gauge-style").as_deref(), Some("linear"));
    assert_eq!(linear.get_attribute("min").as_deref(), Some("0"));
    assert_eq!(linear.get_attribute("max").as_deref(), Some("100"));
    assert_eq!(linear.get_attribute("value").as_deref(), Some("50"));
    assert_eq!(linear.get_attribute("aria-label").as_deref(), Some("System Load"));
    assert_eq!(linear.get_attribute("aria-valuetext").as_deref(), Some("50%"));

    // 2. Circular gauge mounts as `<div role="meter">` hosting an inline `<svg viewBox="0 0 36 36">` ring.
    let circular = container
        .query_selector("div[data-testid='showcase-gauge-circular']")
        .expect("query circular div")
        .expect("mounted <div data-testid='showcase-gauge-circular'>");
    assert_eq!(circular.get_attribute("role").as_deref(), Some("meter"));
    assert_eq!(circular.get_attribute("data-nv-gauge-style").as_deref(), Some("circular"));
    assert_eq!(circular.get_attribute("aria-valuemin").as_deref(), Some("0"));
    assert_eq!(circular.get_attribute("aria-valuemax").as_deref(), Some("100"));
    assert_eq!(circular.get_attribute("aria-valuenow").as_deref(), Some("50"));
    assert_eq!(circular.get_attribute("aria-label").as_deref(), Some("System Load"));
    assert_eq!(circular.get_attribute("aria-valuetext").as_deref(), Some("50%"));

    let ring_svg = circular
        .query_selector("svg")
        .expect("query circular svg")
        .expect("inline ring <svg>");
    assert_eq!(
        ring_svg.namespace_uri().as_deref(),
        Some("http://www.w3.org/2000/svg"),
        "circular ring must be in SVG namespace"
    );
    assert_eq!(ring_svg.get_attribute("viewBox").as_deref(), Some("0 0 36 36"));
    let ring_rect = ring_svg.get_bounding_client_rect();
    assert!(
        ring_rect.width() >= 100.0 && ring_rect.height() >= 100.0,
        "circular SVG ring must have non-zero geometry, got {}x{}",
        ring_rect.width(),
        ring_rect.height()
    );
    assert_eq!(
        ring_svg.query_selector_all("circle").expect("circles").length(),
        2,
        "50% circular gauge must render track + progress <circle>"
    );
    let offset_50 = ring_svg
        .query_selector_all("circle")
        .expect("circles")
        .item(1)
        .expect("progress circle")
        .dyn_into::<web_sys::Element>()
        .expect("Element")
        .get_attribute("stroke-dashoffset")
        .expect("stroke-dashoffset at 50%");

    // 3. Stepping value to 0% removes progress arc (1 circle) and updates both elements' attrs;
    //    stepping to 100% sets dashoffset to 0.00 and value="100".
    click_test_id(&container, GaugeStep::P0.test_id());
    handle.flush();
    assert_eq!(linear.get_attribute("value").as_deref(), Some("0"));
    assert_eq!(linear.get_attribute("aria-valuetext").as_deref(), Some("0%"));
    assert_eq!(circular.get_attribute("aria-valuenow").as_deref(), Some("0"));
    assert_eq!(circular.get_attribute("aria-valuetext").as_deref(), Some("0%"));
    assert_eq!(
        circular
            .query_selector_all("svg circle")
            .expect("circles at 0%")
            .length(),
        1,
        "0% circular gauge must render track <circle> only"
    );

    click_test_id(&container, GaugeStep::P100.test_id());
    handle.flush();
    assert_eq!(linear.get_attribute("value").as_deref(), Some("100"));
    assert_eq!(circular.get_attribute("aria-valuenow").as_deref(), Some("100"));
    let offset_100 = circular
        .query_selector_all("svg circle")
        .expect("circles at 100%")
        .item(1)
        .expect("progress circle")
        .dyn_into::<web_sys::Element>()
        .expect("Element")
        .get_attribute("stroke-dashoffset")
        .expect("stroke-dashoffset at 100%");
    assert_ne!(offset_100, offset_50, "100% dashoffset must differ from 50%");
    assert_eq!(offset_100, "0.00");

    // 4. Custom signed range `-20..120` updates min/max/value, aria-label, and aria-valuetext
    //    across P50 (`50°C`), P0 (`-20°C`), and P100 (`120°C`).
    click_test_id(&container, GaugeStep::P50.test_id());
    click_test_id(&container, "toggle-range-btn");
    handle.flush();
    assert_eq!(linear.get_attribute("min").as_deref(), Some("-20"));
    assert_eq!(linear.get_attribute("max").as_deref(), Some("120"));
    assert_eq!(linear.get_attribute("value").as_deref(), Some("50"));
    assert_eq!(linear.get_attribute("aria-label").as_deref(), Some("Core Temperature"));
    assert_eq!(linear.get_attribute("aria-valuetext").as_deref(), Some("50°C"));
    assert_eq!(circular.get_attribute("aria-valuemin").as_deref(), Some("-20"));
    assert_eq!(circular.get_attribute("aria-valuemax").as_deref(), Some("120"));
    assert_eq!(circular.get_attribute("aria-valuenow").as_deref(), Some("50"));
    assert_eq!(circular.get_attribute("aria-label").as_deref(), Some("Core Temperature"));
    assert_eq!(circular.get_attribute("aria-valuetext").as_deref(), Some("50°C"));
    let svg_text = circular
        .query_selector("svg text")
        .expect("svg text")
        .expect("value_text <text>")
        .text_content()
        .unwrap_or_default();
    assert_eq!(svg_text, "50°C");

    click_test_id(&container, GaugeStep::P0.test_id());
    handle.flush();
    assert_eq!(linear.get_attribute("value").as_deref(), Some("-20"));
    assert_eq!(linear.get_attribute("aria-valuetext").as_deref(), Some("-20°C"));
    assert_eq!(circular.get_attribute("aria-valuenow").as_deref(), Some("-20"));
    assert_eq!(circular.get_attribute("aria-valuetext").as_deref(), Some("-20°C"));
    assert_eq!(
        circular
            .query_selector("svg text")
            .expect("svg text at thermal P0")
            .expect("value_text at thermal P0")
            .text_content()
            .unwrap_or_default(),
        "-20°C"
    );
    assert_eq!(
        circular
            .query_selector_all("svg circle")
            .expect("circles at thermal P0")
            .length(),
        1,
        "thermal P0 (-20°C) must render track <circle> only"
    );

    click_test_id(&container, GaugeStep::P100.test_id());
    handle.flush();
    assert_eq!(linear.get_attribute("value").as_deref(), Some("120"));
    assert_eq!(linear.get_attribute("aria-valuetext").as_deref(), Some("120°C"));
    assert_eq!(circular.get_attribute("aria-valuenow").as_deref(), Some("120"));
    assert_eq!(circular.get_attribute("aria-valuetext").as_deref(), Some("120°C"));
    assert_eq!(
        circular
            .query_selector("svg text")
            .expect("svg text at thermal P100")
            .expect("value_text at thermal P100")
            .text_content()
            .unwrap_or_default(),
        "120°C"
    );
    let thermal_offset_100 = circular
        .query_selector_all("svg circle")
        .expect("circles at thermal P100")
        .item(1)
        .expect("progress circle at thermal P100")
        .dyn_into::<web_sys::Element>()
        .expect("Element")
        .get_attribute("stroke-dashoffset")
        .expect("stroke-dashoffset at thermal P100");
    assert_eq!(thermal_offset_100, "0.00");

    // 5. Capacity style toggle updates `data-nv-gauge-style` on both gauges.
    click_test_id(&container, "toggle-capacity-btn");
    handle.flush();
    assert_eq!(
        linear.get_attribute("data-nv-gauge-style").as_deref(),
        Some("linear-capacity")
    );
    assert_eq!(
        circular.get_attribute("data-nv-gauge-style").as_deref(),
        Some("circular-capacity")
    );

    // 6. Tint updates `--nv-gauge-tint` across Ocean, Emerald, and Amber; `Inherited` clears it
    //    so ancestor `color` (`rgb(250, 204, 21)`) and progress `<circle>` computed `stroke` match.
    let get_prop = |el: &web_sys::Element, prop: &str| {
        window
            .get_computed_style(el)
            .expect("getComputedStyle")
            .expect("computed style")
            .get_property_value(prop)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let ocean_circ_tint = get_prop(&circular, "--nv-gauge-tint");
    let ocean_lin_tint = get_prop(&linear, "--nv-gauge-tint");
    assert!(!ocean_circ_tint.is_empty(), "Ocean tint must set circular --nv-gauge-tint");
    assert!(!ocean_lin_tint.is_empty(), "Ocean tint must set linear --nv-gauge-tint");

    click_test_id(&container, GaugeTint::Emerald.test_id());
    handle.flush();
    let emerald_circ_tint = get_prop(&circular, "--nv-gauge-tint");
    let emerald_lin_tint = get_prop(&linear, "--nv-gauge-tint");
    assert!(!emerald_circ_tint.is_empty(), "Emerald tint must set circular --nv-gauge-tint");
    assert!(!emerald_lin_tint.is_empty(), "Emerald tint must set linear --nv-gauge-tint");
    assert_ne!(emerald_circ_tint, ocean_circ_tint, "Emerald tint must update circular --nv-gauge-tint");
    assert_ne!(emerald_lin_tint, ocean_lin_tint, "Emerald tint must update linear --nv-gauge-tint");

    click_test_id(&container, GaugeTint::Amber.test_id());
    handle.flush();
    let amber_circ_tint = get_prop(&circular, "--nv-gauge-tint");
    let amber_lin_tint = get_prop(&linear, "--nv-gauge-tint");
    assert!(!amber_circ_tint.is_empty(), "Amber tint must set circular --nv-gauge-tint");
    assert!(!amber_lin_tint.is_empty(), "Amber tint must set linear --nv-gauge-tint");
    assert_ne!(amber_circ_tint, ocean_circ_tint, "Amber tint must update circular --nv-gauge-tint");
    assert_ne!(amber_circ_tint, emerald_circ_tint, "Amber tint must differ from Emerald");
    assert_ne!(amber_lin_tint, ocean_lin_tint, "Amber tint must update linear --nv-gauge-tint");
    assert_ne!(amber_lin_tint, emerald_lin_tint, "Amber tint must differ from Emerald");

    click_test_id(&container, GaugeTint::Inherited.test_id());
    handle.flush();
    let inherited_circ_tint = get_prop(&circular, "--nv-gauge-tint");
    let inherited_lin_tint = get_prop(&linear, "--nv-gauge-tint");
    assert!(
        inherited_circ_tint.is_empty(),
        "Inherited tint must clear circular --nv-gauge-tint so currentColor applies, got {inherited_circ_tint:?}"
    );
    assert!(
        inherited_lin_tint.is_empty(),
        "Inherited tint must clear linear --nv-gauge-tint so currentColor applies, got {inherited_lin_tint:?}"
    );
    assert_eq!(
        get_prop(&circular, "color"),
        "rgb(250, 204, 21)",
        "circular gauge must inherit ancestor INHERITED_TEXT_COLOR"
    );
    let progress_circle: web_sys::Element = circular
        .query_selector_all("svg circle")
        .expect("circles in Inherited mode")
        .item(1)
        .expect("progress <circle> at 100%")
        .dyn_into()
        .expect("Element");
    assert_eq!(
        get_prop(&progress_circle, "stroke"),
        "rgb(250, 204, 21)",
        "progress <circle> stroke must resolve via currentColor to inherited gold"
    );

    // 7. Clean unmount on drop.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
