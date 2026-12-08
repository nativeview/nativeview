//! Live headless-Chrome `wasm-bindgen-test` DOM, RTL mirroring, tint/size, and fuzzy search
//! verification for `packages/modules/icons/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/icons/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_icons_showcase::state::{CATALOG, ShowcaseSize, ShowcaseSwatch};
use nativeview_icons_showcase::web::start_icons_showcase;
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
fn web_icons_showcase_renders_nvip_svgs_mirrors_rtl_updates_color_size_and_suggests() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-icons-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_icons_showcase(mount_id).expect("start_icons_showcase");

    // 1. All 8 icons mount as real SVG-namespace `<svg viewBox="0 0 24 24">` elements with
    //    `<path>` children, and only directional icons carry `data-nv-mirror="directional"`.
    let svgs = container
        .query_selector_all("svg")
        .expect("query svg elements");
    assert_eq!(svgs.length() as usize, CATALOG.len());

    for item in CATALOG {
        let sel = format!("svg[data-testid='{}']", item.svg_test_id);
        let svg_el = container
            .query_selector(&sel)
            .expect("query icon svg")
            .expect("mounted icon svg");
        assert_eq!(
            svg_el.namespace_uri().as_deref(),
            Some("http://www.w3.org/2000/svg"),
            "icon {} must be in SVG namespace",
            item.name
        );
        assert_eq!(
            svg_el.get_attribute("viewBox").as_deref(),
            Some("0 0 24 24"),
            "icon {} must declare 24x24 viewBox",
            item.name
        );
        assert!(
            svg_el.query_selector("path").expect("query path").is_some(),
            "icon {} must render <path> geometry",
            item.name
        );
        if item.mirror_rtl() {
            assert_eq!(
                svg_el.get_attribute("data-nv-mirror").as_deref(),
                Some("directional"),
                "directional icon {} must set data-nv-mirror=\"directional\"",
                item.name
            );
        } else {
            assert_eq!(
                svg_el.get_attribute("data-nv-mirror"),
                None,
                "non-directional icon {} must NOT set data-nv-mirror",
                item.name
            );
        }
    }

    // 2. Switching LTR -> RTL updates `icon-grid` `dir="rtl"`, flips `arrow-right` computed
    //    `scale` to `-1 1` and its live rendered arrowhead bounding box across the SVG center,
    //    while `search` remains unmirrored (`scale: none`).
    let grid = container
        .query_selector("[data-testid='icon-grid']")
        .expect("query grid")
        .expect("icon-grid");
    assert_eq!(grid.get_attribute("dir").as_deref(), Some("ltr"));

    let arrow_svg = container
        .query_selector("svg[data-testid='icon-svg-arrow-right']")
        .expect("query arrow svg")
        .expect("arrow svg");
    let search_svg = container
        .query_selector("svg[data-testid='icon-svg-search']")
        .expect("query search svg")
        .expect("search svg");

    assert_eq!(computed_prop(&window, &arrow_svg, "scale"), "none");
    assert_eq!(computed_prop(&window, &search_svg, "scale"), "none");

    // Second path of `arrow-right` is the arrowhead (`M13 6 L19 12 L13 18`), right of center in LTR.
    let arrow_paths = arrow_svg
        .query_selector_all("path")
        .expect("query arrow paths");
    let arrowhead_el: web_sys::Element = arrow_paths
        .item(1)
        .expect("arrowhead path")
        .dyn_into()
        .expect("Element");
    let ltr_svg_rect = arrow_svg.get_bounding_client_rect();
    let ltr_head_rect = arrowhead_el.get_bounding_client_rect();
    let ltr_svg_cx = ltr_svg_rect.left() + ltr_svg_rect.width() * 0.5;
    let ltr_head_cx = ltr_head_rect.left() + ltr_head_rect.width() * 0.5;
    assert!(
        ltr_head_cx > ltr_svg_cx,
        "LTR arrow-right arrowhead should be right of center: head={ltr_head_cx} svg={ltr_svg_cx}"
    );

    click_test_id(&container, "dir-btn-rtl");
    handle.flush();
    assert_eq!(grid.get_attribute("dir").as_deref(), Some("rtl"));
    assert!(
        computed_prop(&window, &arrow_svg, "scale").contains("-1"),
        "RTL directional arrow-right must resolve scale:-1 1"
    );
    assert_eq!(
        computed_prop(&window, &search_svg, "scale"),
        "none",
        "RTL non-directional search icon must remain unmirrored"
    );
    assert!(text_of(&container, "telemetry-dir").contains("RTL"));

    let rtl_svg_rect = arrow_svg.get_bounding_client_rect();
    let rtl_head_rect = arrowhead_el.get_bounding_client_rect();
    let rtl_svg_cx = rtl_svg_rect.left() + rtl_svg_rect.width() * 0.5;
    let rtl_head_cx = rtl_head_rect.left() + rtl_head_rect.width() * 0.5;
    assert!(
        rtl_head_cx < rtl_svg_cx,
        "RTL mirrored arrow-right arrowhead should flip left of center: head={rtl_head_cx} svg={rtl_svg_cx}"
    );

    // 3. Clicking color swatch & size buttons updates `--nv-svg-tint` and rendered dimensions.
    let initial_tint = computed_prop(&window, &arrow_svg, "--nv-svg-tint");
    assert!(!initial_tint.is_empty(), "Cyan swatch must set --nv-svg-tint");

    click_test_id(&container, ShowcaseSwatch::Amber.test_id());
    handle.flush();
    let amber_tint = computed_prop(&window, &arrow_svg, "--nv-svg-tint");
    assert_ne!(
        initial_tint, amber_tint,
        "Amber swatch must update --nv-svg-tint ({initial_tint:?} -> {amber_tint:?})"
    );

    click_test_id(&container, ShowcaseSize::Px36.test_id());
    handle.flush();
    assert_eq!(
        computed_prop(&window, &arrow_svg, "width"),
        "36px",
        "36px preset must update rendered SVG width"
    );
    assert_eq!(
        computed_prop(&window, &arrow_svg, "height"),
        "36px",
        "36px preset must update rendered SVG height"
    );

    // 4. Typing a typo `"serch"` into the search TextInput filters the grid to 0 icons and
    //    surfaces `"search"` via `IconPack::suggest`, and clicking the suggestion restores it.
    let input_el: web_sys::HtmlInputElement = container
        .query_selector("[data-testid='icon-search-input']")
        .expect("query search input")
        .expect("search input")
        .dyn_into()
        .expect("HtmlInputElement");
    input_el.set_value("serch");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    let ev = web_sys::Event::new_with_event_init_dict("input", &init).expect("input event");
    let _ = input_el.dispatch_event(&ev);
    handle.flush();

    assert!(
        text_of(&container, "telemetry-resolved").contains("0 / 8"),
        "typo `serch` should match 0 icons, got {}",
        text_of(&container, "telemetry-resolved")
    );
    assert!(
        text_of(&container, "telemetry-suggestions").contains("search"),
        "typo `serch` should surface `search` suggestion, got {}",
        text_of(&container, "telemetry-suggestions")
    );
    assert_eq!(
        text_of(&container, "suggestion-btn-0").trim(),
        "search",
        "clickable suggestion chip must offer `search`"
    );

    click_test_id(&container, "suggestion-btn-0");
    handle.flush();
    assert!(
        text_of(&container, "telemetry-resolved").contains("1 / 8"),
        "clicking `search` suggestion should filter to 1 matching icon"
    );
    assert!(
        container
            .query_selector("svg[data-testid='icon-svg-search']")
            .expect("query restored search svg")
            .is_some(),
        "search icon should mount after clicking suggestion"
    );

    // 5. Clean unmount on drop.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
