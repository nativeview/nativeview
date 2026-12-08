//! Live headless-Chrome `wasm-bindgen-test` browser mount & inline `<svg>` verification for
//! `packages/modules/graph-layout/example`.
//!
//! Run via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" cargo test --manifest-path packages/modules/graph-layout/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_graph_layout_showcase::web::start_graph_layout_showcase;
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

#[wasm_bindgen_test]
fn web_graph_layout_showcase_renders_svg_switches_modes_presets_hops_and_shortest_path() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-graph-layout-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_graph_layout_showcase(mount_id).expect("start_graph_layout_showcase");

    // 1. Verify mounted inline `<svg data-testid='showcase-svg'>` with real geometry & telemetry.
    let svg_el = container
        .query_selector("svg[data-testid='showcase-svg']")
        .expect("querySelector")
        .expect("mounted svg[data-testid='showcase-svg']");
    assert_eq!(
        svg_el.namespace_uri().as_deref(),
        Some("http://www.w3.org/2000/svg"),
        "showcase-svg must live in SVG namespace"
    );
    assert_eq!(
        svg_el.get_attribute("viewBox").as_deref(),
        Some("0 0 720 340"),
        "expected 720x340 SVG viewBox"
    );
    let initial_paths = svg_el
        .query_selector_all("path")
        .expect("query paths")
        .length();
    assert!(
        initial_paths >= 25,
        "Engine DAG Overview must render clusters, bundles, and leaf nodes (>= 25 paths), got {initial_paths}"
    );
    let overview_html = svg_el.inner_html();

    let counts_dag = text_by_test_id(&container, "badge-counts");
    let digest_dag = text_by_test_id(&container, "badge-digest");
    let cache_dag = text_by_test_id(&container, "badge-cache");
    assert!(
        counts_dag.contains("Nodes: 24") && counts_dag.contains("Clusters: 4"),
        "unexpected Engine DAG counts badge: {counts_dag}"
    );
    assert!(
        digest_dag.starts_with("Digest: ") && digest_dag.len() == "Digest: ".len() + 16,
        "unexpected layout_digest badge: {digest_dag}"
    );
    assert!(
        cache_dag.contains("XXH64 OK"),
        "cache badge must report verified XXH64 round-trip: {cache_dag}"
    );

    // 2. Switch Overview -> Focus (Sugiyama) and verify SVG geometry + mode summary update.
    click_test_id(&container, "mode-btn-focus");
    handle.flush();
    let focus_k2_html = svg_el.inner_html();
    let focus_paths = svg_el
        .query_selector_all("path")
        .expect("query focus paths")
        .length();
    assert!(focus_paths >= 10, "Focus mode must render >= 10 SVG paths, got {focus_paths}");
    assert_ne!(
        focus_k2_html, overview_html,
        "switching Overview -> Focus (Sugiyama) must update <svg> geometry"
    );
    let focus_summary = text_by_test_id(&container, "mode-summary");
    assert!(
        focus_summary.contains("Sugiyama") && focus_summary.contains("layers"),
        "mode summary must reflect Sugiyama Focus layout: {focus_summary}"
    );

    // 3. Change hop depth k=2 -> k=1 -> k=3 and verify geometry changes.
    click_test_id(&container, "hops-btn-1");
    handle.flush();
    let focus_k1_html = svg_el.inner_html();
    assert_ne!(
        focus_k1_html, focus_k2_html,
        "changing k=2 -> k=1 must update Focus Sugiyama <svg> geometry"
    );

    click_test_id(&container, "hops-btn-3");
    handle.flush();
    let focus_k3_html = svg_el.inner_html();
    assert_ne!(
        focus_k3_html, focus_k1_html,
        "changing k=1 -> k=3 must update Focus Sugiyama <svg> geometry"
    );

    // 4. Switch back to Overview and toggle Shortest Path Off -> On.
    click_test_id(&container, "mode-btn-overview");
    handle.flush();
    assert_eq!(
        svg_el.inner_html(),
        overview_html,
        "returning to Overview must deterministically restore Overview <svg> markup"
    );

    click_test_id(&container, "toggle-path-btn");
    handle.flush();
    let path_off_html = svg_el.inner_html();
    assert_ne!(
        path_off_html, overview_html,
        "toggling Shortest Path Off must update <svg> geometry"
    );
    assert!(
        text_by_test_id(&container, "path-summary").contains("hidden"),
        "path summary should report hidden when toggled off"
    );
    click_test_id(&container, "toggle-path-btn");
    handle.flush();

    // 5. Switch presets (`Microservices Mesh` and `Org Tree`) and verify live telemetry & geometry.
    click_test_id(&container, "preset-btn-microservices");
    handle.flush();
    let counts_mesh = text_by_test_id(&container, "badge-counts");
    let digest_mesh = text_by_test_id(&container, "badge-digest");
    let cache_mesh = text_by_test_id(&container, "badge-cache");
    let mesh_html = svg_el.inner_html();
    assert!(
        counts_mesh.contains("Nodes: 32") && counts_mesh.contains("Clusters: 5"),
        "unexpected Microservices Mesh counts badge: {counts_mesh}"
    );
    assert_ne!(digest_mesh, digest_dag, "preset switch must update layout_digest");
    assert_ne!(cache_mesh, cache_dag, "preset switch must update binary cache size");
    assert!(cache_mesh.contains("XXH64 OK"));
    assert_ne!(mesh_html, overview_html, "preset switch must update <svg> geometry");

    click_test_id(&container, "preset-btn-org-tree");
    handle.flush();
    let counts_org = text_by_test_id(&container, "badge-counts");
    let digest_org = text_by_test_id(&container, "badge-digest");
    let cache_org = text_by_test_id(&container, "badge-cache");
    let org_html = svg_el.inner_html();
    assert!(
        counts_org.contains("Nodes: 20") && counts_org.contains("Clusters: 4"),
        "unexpected Org Tree counts badge: {counts_org}"
    );
    assert_ne!(digest_org, digest_mesh);
    assert_ne!(digest_org, digest_dag);
    assert!(cache_org.contains("XXH64 OK"));
    assert_ne!(org_html, mesh_html);

    // 6. Dropping handle detaches DOM cleanly.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    container.remove();
}
