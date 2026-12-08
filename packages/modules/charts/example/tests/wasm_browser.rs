//! Live headless-Chrome `wasm-bindgen-test` browser mount & inline `<svg>` DOM verification for
//! `packages/modules/charts/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/charts/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_charts::ChartKind;
use nativeview_charts_showcase::state::{
    ALL_CHART_KINDS, PalettePreset, kind_label, kind_test_id, kind_title,
};
use nativeview_charts_showcase::web_mount::start_charts_showcase;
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
fn web_charts_showcase_renders_all_kinds_log10_palettes_and_data_updates_in_chrome() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-charts-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_charts_showcase(mount_id).expect("start_charts_showcase");

    // 1. Real `<div data-testid='showcase-chart' data-nv-chart-kind='line'>` hosting inline `<svg>`.
    let host = container
        .query_selector("[data-testid='showcase-chart']")
        .expect("query host")
        .expect("mounted showcase-chart host");
    assert_eq!(
        host.get_attribute("data-nv-chart-kind").as_deref(),
        Some("line"),
        "initial chart kind should be line"
    );
    assert_eq!(
        host.get_attribute("aria-label").as_deref(),
        Some(kind_title(ChartKind::Line)),
        "host aria-label must reflect dynamic Chart::aria_label"
    );

    let svg = host
        .query_selector("svg")
        .expect("query svg")
        .expect("mounted inline <svg>");
    assert_eq!(
        svg.namespace_uri().as_deref(),
        Some("http://www.w3.org/2000/svg"),
        "chart must render in SVG namespace"
    );
    let svg_rect = svg.get_bounding_client_rect();
    assert!(
        svg_rect.width() >= 200.0 && svg_rect.height() >= 100.0,
        "rendered chart <svg> must have non-zero browser geometry, got {}x{}",
        svg_rect.width(),
        svg_rect.height()
    );
    let initial_polylines = svg
        .query_selector_all("polyline")
        .expect("query polylines")
        .length();
    assert!(
        initial_polylines >= 2,
        "initial Line chart must emit >= 2 <polyline> series, got {initial_polylines}"
    );
    let initial_line_html = svg.inner_html();
    assert!(
        initial_line_html.contains("var(--nv-chart-s0)"),
        "Web chart SVG must reference CSS variable tokens: {initial_line_html}"
    );

    // 2. Switch across all 7 real ChartKind variants and assert DOM kind attr + non-zero geometry.
    let mut previous_html = initial_line_html.clone();
    for kind in ALL_CHART_KINDS.into_iter().skip(1) {
        click_test_id(&container, kind_test_id(kind));
        handle.flush();
        assert_eq!(
            host.get_attribute("data-nv-chart-kind").as_deref(),
            Some(kind.as_str()),
            "expected data-nv-chart-kind={}",
            kind.as_str()
        );
        assert_eq!(
            host.get_attribute("aria-label").as_deref(),
            Some(kind_title(kind)),
            "host aria-label must track Chart::aria_label for `{}`",
            kind_label(kind)
        );
        let scale_badge_text = container
            .query_selector("[data-testid='badge-scale']")
            .expect("query badge-scale")
            .expect("badge-scale")
            .text_content()
            .unwrap_or_default();
        let toggle_scale_btn = container
            .query_selector("[data-testid='toggle-scale-btn']")
            .expect("query toggle-scale-btn")
            .expect("toggle-scale-btn");
        if kind.is_cartesian() {
            assert!(
                scale_badge_text.contains("Linear") || scale_badge_text.contains("Log10"),
                "Cartesian `{}` should show active scale, got `{scale_badge_text}`",
                kind_label(kind)
            );
            assert!(
                !toggle_scale_btn.has_attribute("disabled"),
                "toggle-scale-btn must be enabled for Cartesian `{}`",
                kind_label(kind)
            );
        } else {
            assert_eq!(
                scale_badge_text.trim(),
                "Scale: N/A",
                "non-Cartesian `{}` must display Scale: N/A",
                kind_label(kind)
            );
            assert!(
                toggle_scale_btn.has_attribute("disabled")
                    || toggle_scale_btn.get_attribute("aria-disabled").as_deref() == Some("true"),
                "toggle-scale-btn must be disabled for non-Cartesian `{}`",
                kind_label(kind)
            );
        }
        let cur_svg = host
            .query_selector("svg")
            .expect("query svg")
            .expect("svg after kind switch");
        let rect = cur_svg.get_bounding_client_rect();
        assert!(
            rect.width() >= 100.0 && rect.height() >= 20.0,
            "kind `{}` SVG must have non-zero rendered bounds, got {}x{}",
            kind_label(kind),
            rect.width(),
            rect.height()
        );
        let html = cur_svg.inner_html();
        assert_ne!(
            html, previous_html,
            "switching to kind `{}` must update inline <svg> markup",
            kind_label(kind)
        );
        let geom_count = cur_svg
            .query_selector_all("rect, polyline, polygon, path, line")
            .expect("query geometry")
            .length();
        assert!(
            geom_count >= 2,
            "kind `{}` must render SVG geometry primitives, got {geom_count}",
            kind_label(kind)
        );
        previous_html = html;
    }

    // 3. Switch back to Line and toggle Y-axis scale Linear -> Log10; assert SVG geometry & scale badge update.
    click_test_id(&container, kind_test_id(ChartKind::Line));
    handle.flush();
    let linear_svg_html = host
        .query_selector("svg")
        .expect("query svg")
        .expect("linear svg")
        .inner_html();

    click_test_id(&container, "toggle-scale-btn");
    handle.flush();
    let scale_badge = container
        .query_selector("[data-testid='badge-scale']")
        .expect("query badge-scale")
        .expect("badge-scale");
    assert!(
        scale_badge.text_content().unwrap_or_default().contains("Log10"),
        "badge-scale should display Log10 after toggle"
    );
    let log10_svg = host
        .query_selector("svg")
        .expect("query svg")
        .expect("log10 svg");
    let log10_svg_html = log10_svg.inner_html();
    assert_ne!(
        log10_svg_html, linear_svg_html,
        "toggling Linear -> Log10 must update SVG ticks and polyline points"
    );

    // 4. Palette switches update computed `--nv-chart-bg` / `--nv-chart-s0` WITHOUT rewriting `<svg>` DOM nodes.
    let probe = log10_svg
        .query_selector("polyline")
        .expect("query probe polyline")
        .expect("first polyline");
    probe
        .set_attribute("data-nv-palette-probe", "kept")
        .expect("tag palette probe");

    let get_css_var = |prop: &str| {
        window
            .get_computed_style(&host)
            .expect("getComputedStyle")
            .expect("computed style")
            .get_property_value(prop)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let dark_bg = get_css_var("--nv-chart-bg");
    let dark_s0 = get_css_var("--nv-chart-s0");
    assert!(!dark_bg.is_empty(), "Dark palette must populate --nv-chart-bg");

    click_test_id(&container, PalettePreset::Light.test_id());
    handle.flush();
    let light_bg = get_css_var("--nv-chart-bg");
    let light_s0 = get_css_var("--nv-chart-s0");
    assert_ne!(light_bg, dark_bg, "Light palette must update --nv-chart-bg");
    assert_ne!(light_s0, dark_s0, "Light palette must update --nv-chart-s0");

    click_test_id(&container, PalettePreset::Ocean.test_id());
    handle.flush();
    let ocean_bg = get_css_var("--nv-chart-bg");
    assert_ne!(ocean_bg, light_bg, "Ocean palette must update --nv-chart-bg");
    assert_ne!(ocean_bg, dark_bg, "Ocean palette must differ from Dark --nv-chart-bg");
    assert!(
        host.query_selector("polyline[data-nv-palette-probe='kept']")
            .expect("query surviving probe")
            .is_some(),
        "palette swaps must NOT rewrite inline <svg> DOM nodes"
    );

    // 5. Live dataset perturbation updates SVG polyline coordinates.
    let before_perturb_html = host
        .query_selector("svg")
        .expect("query svg")
        .expect("svg")
        .inner_html();
    click_test_id(&container, "perturb-data-btn");
    handle.flush();
    let after_perturb_html = host
        .query_selector("svg")
        .expect("query svg")
        .expect("svg")
        .inner_html();
    assert_ne!(
        after_perturb_html, before_perturb_html,
        "clicking Update Data must update live SVG geometry"
    );

    // 6. Clean unmount on drop.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
