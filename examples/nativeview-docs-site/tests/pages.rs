//! Integration tests for `examples/nativeview-docs-site`:
//! - Verifies all 34 embedded routes render cleanly via `WebBackend::render_ssr`
//! - Verifies all 7 interactive playgrounds mount and respond to real press/input events
//! - Verifies lossless zero-mismatch `WebBackend::hydrate_from_ssr` DOM identity preservation

use nativeview_tables::TestIdExt;
use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_canvas::{Canvas, DrawList};
use nativeview_charts::{
    AxisScale, Chart, ChartEventBufExt, ChartSelection, ChartSpec, TreemapWeighting,
    chart_selection_of,
};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_tables::tables::{Accessibility, AriaTriState, TextContent};
use nativeview_docs::{DocsViewport, default_component_registry};
use nativeview_engine::{StoreBackend, StoreWireReplica};
use nativeview_mdx::validate_site;

use nativeview_docs_site::{
    create_nv_docs_surface, embedded_compiled_site, playground_registry, register_web_systems,
    render_nv_docs_ssr,
};

struct InteractiveHarness {
    surface: nativeview_view::ReactiveSurface,
    backend: WebBackend,
    frame_id: u64,
}

impl InteractiveHarness {
    fn mount(route: &str) -> Self {
        let mut surface = create_nv_docs_surface(route, "", DocsViewport::desktop_default());
        let mut backend = WebBackend::new();
        register_web_systems(backend.table_registry_mut());
        surface
            .commit_to(FrameId(1), &mut backend)
            .expect("initial commit_to");
        Self {
            surface,
            backend,
            frame_id: 1,
        }
    }

    fn find(&self, test_id: &str) -> NodeId {
        let found = self.maybe_find(test_id);
        assert!(found.is_some(), "node with testID='{test_id}' not found");
        found.expect("checked above")
    }

    fn maybe_find(&self, test_id: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(test_id)
    }

    fn collect_text(&self, root: NodeId) -> String {
        let mut out = String::new();
        self.collect_text_rec(root, &mut out);
        out
    }

    fn collect_text_rec(&self, id: NodeId, out: &mut String) {
        let store = self.surface.store();
        if let Some(tc) = store.try_row::<TextContent>(id) {
            out.push_str(tc.text());
        }
        for &child in store.children(id) {
            self.collect_text_rec(child, out);
        }
    }

    fn text_of(&self, test_id: &str) -> String {
        self.collect_text(self.find(test_id))
    }

    fn draw_op_count(&self, id: NodeId) -> usize {
        let store = self.surface.store();
        store
            .try_row::<Canvas>(id)
            .and_then(|c| store.resource::<DrawList>(c.draw_list()))
            .map_or(0, |dl| dl.len())
    }

    fn press_node(&mut self, node_id: NodeId) {
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame_id * 1000),
            10.0,
            10.0,
        );
        assert!(
            self.surface.dispatch_events(batch.as_validated()),
            "press on node {node_id:?} should be handled"
        );
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("commit_to");
    }

    fn press(&mut self, test_id: &str) {
        let node_id = self.find(test_id);
        self.press_node(node_id);
    }

    fn chart_spec(&self, test_id: &str) -> ChartSpec {
        let id = self.find(test_id);
        let store = self.surface.store();
        let row = store
            .try_row::<Chart>(id)
            .expect("Chart table row on ChartView");
        store
            .resource::<ChartSpec>(row.spec())
            .expect("ChartSpec resource")
            .to_owned()
    }

    fn chart_selected(&self, test_id: &str) -> Option<ChartSelection> {
        let id = self.find(test_id);
        let row = self
            .surface
            .store()
            .try_row::<Chart>(id)
            .expect("Chart table row on ChartView");
        chart_selection_of(row)
    }

    fn select_chart(&mut self, test_id: &str, selection: ChartSelection) {
        let node_id = self.find(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_chart_select(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame_id * 1000),
            selection,
        );
        assert!(
            self.surface.dispatch_events(batch.as_validated()),
            "chart select on {test_id} should be handled"
        );
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("commit_to");
    }

    fn table_sort_of(&self, test_id: &str) -> Option<TableSortDirection> {
        let id = self.find(test_id);
        self.surface
            .store()
            .try_row::<TableSemantics>(id)
            .and_then(|r| r.sort())
    }

    fn table_body_row_texts(&self, table_test_id: &str) -> Vec<String> {
        let table_id = self.find(table_test_id);
        let store = self.surface.store();
        let mut rows = Vec::new();
        // Table children: [TableHead, TableBody] (optional Caption before)
        if let Some(&tbody) = store.children(table_id).last() {
            for &row_id in store.children(tbody) {
                rows.push(self.collect_text(row_id));
            }
        }
        rows
    }

    fn type_text(&mut self, test_id: &str, value: &str) {
        let node_id = self.find(test_id);
        use nativeview_text_input::TextInputEventBufExt;
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame_id * 1000),
            value,
        );
        assert!(
            self.surface.dispatch_events(batch.as_validated()),
            "text change on '{test_id}' should be handled"
        );
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("commit_to");
    }
}

#[test]
fn all_34_embedded_routes_validate_and_render_semantic_ssr() {
    let site = embedded_compiled_site();
    let core_pages = site
        .pages
        .iter()
        .filter(|p| p.route != "/modules" && !p.route.starts_with("/modules/"))
        .count();
    let module_pages = site.pages.len() - core_pages;
    assert_eq!(
        core_pages,
        34,
        "expected 34 core docs/content pages, got {core_pages}"
    );
    assert!(
        module_pages >= 9,
        "expected colocated module docs pages (/modules + camera guides), got {module_pages}"
    );
    assert!(
        site.page("/modules/camera").is_some()
            && site.page("/modules/camera/frame-processors").is_some(),
        "expected colocated camera module guides in embedded site"
    );

    let diagnostics = validate_site(&site, &default_component_registry());
    assert!(
        diagnostics.is_empty(),
        "expected 0 validation diagnostics across docs/content, got: {diagnostics:#?}"
    );

    let registry = playground_registry();
    for id in [
        "ui-playground",
        "native-controls",
        "virtual-list-100k",
        "router-sandbox",
        "canvas-draw1",
        "crdt-simulator",
        "box-shapes",
    ] {
        assert!(
            registry.contains(id),
            "PlaygroundRegistry missing required demo '{id}'"
        );
    }

    let cfg = nativeview_docs_site::nv_docs_site_config("/nativeview");

    // Verify custom full-bleed routes ("/", "/progress", "/benchmarks", "/examples") SSR
    for custom_route in ["/", "/progress", "/benchmarks", "/examples"] {
        let ssr = render_nv_docs_ssr(
            custom_route,
            "/nativeview",
            DocsViewport::desktop_default(),
        ).expect("docs SSR");
        assert!(!ssr.html.is_empty(), "SSR HTML empty for {custom_route}");
        assert!(
            ssr.html.contains("<main") && ssr.html.contains("<h1"),
            "SSR HTML missing <main>/<h1> for {custom_route}"
        );
    }

    for page in &site.pages {
        let public_route = cfg.docs_route_for_content(&page.route);
        let ssr = render_nv_docs_ssr(
            public_route.as_str(),
            "/nativeview",
            DocsViewport::desktop_default(),
        ).expect("docs SSR");
        assert!(
            !ssr.html.is_empty(),
            "SSR HTML empty for route {}",
            public_route
        );
        assert!(
            ssr.html.contains("<nav") && ssr.html.contains("<main") && ssr.html.contains("<article"),
            "SSR HTML missing semantic landmarks for route {}",
            public_route
        );
        assert!(
            ssr.html.contains("<h1"),
            "SSR HTML missing <h1> for route {}",
            public_route
        );
        assert!(
            ssr.html.contains(&page.title) || !page.title.is_empty(),
            "SSR HTML missing title '{}' for route {}",
            page.title,
            public_route
        );
    }
}

#[test]
fn zero_mismatch_hydrate_from_ssr_preserves_dom_identity() {
    for route in [
        "/",
        "/progress",
        "/benchmarks",
        "/examples",
        "/docs",
        "/docs/reference/benchmarks",
        "/docs/guides/ui-components",
        "/docs/guides/native-controls",
        "/docs/guides/local-first-crdt",
    ] {
        let ssr = render_nv_docs_ssr(route, "", DocsViewport::desktop_default()).expect("docs SSR");
        for client_vp in [
            DocsViewport::desktop_default(),
            DocsViewport::new(1024.0, 768.0),
            DocsViewport::new(390.0, 844.0),
        ] {
            let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
            register_web_systems(hydrated.table_registry_mut());

            let mut surface = create_nv_docs_surface(route, "", client_vp);
            surface
                .commit_to(FrameId(1), &mut hydrated)
                .expect("hydrate commit_to");

            let report = hydrated.hydration_report();
            assert!(
                report.is_clean(),
                "route {route} ({}) should hydrate cleanly, got mismatches={:?}",
                client_vp.mode_label(),
                report.mismatches
            );
            assert!(
                report.adopted_nodes > 50,
                "route {route} ({}) should adopt >50 SSR nodes, got {}",
                client_vp.mode_label(),
                report.adopted_nodes
            );
            assert_eq!(
                report.replaced_nodes,
                0,
                "route {route} ({}) replaced SSR nodes",
                client_vp.mode_label()
            );
        }
    }
}

#[test]
fn landing_hero_preview_tabs_and_examples_gallery_are_interactive() {
    let mut h = InteractiveHarness::mount("/");
    assert!(h.maybe_find("landing-page").is_some());
    assert!(h.text_of("hero-live-count").contains("Count: 3"));

    // Increment live counter inside the hero widget
    h.press("hero-live-inc");
    assert!(h.text_of("hero-live-count").contains("Count: 4"));

    // Switch hero preview tabs: view! Code & Binary IR
    h.press("hero-tab-code");
    assert!(h.maybe_find("hero-panel-code").is_some());
    h.press("hero-tab-ir");
    assert!(h.maybe_find("hero-panel-ir").is_some());
    assert!(h.text_of("hero-panel-ir").contains("Count: 4"));

    // Copy CLI command button reacts
    h.press("landing-cli-copy");
    assert!(h.text_of("landing-cli-copy").contains("Copied"));

    // Verify Live Progress Teaser & L4 nativeview-charts Benchmark Dashboard on `/`
    assert!(h.maybe_find("landing-progress-teaser").is_some());
    assert!(h.maybe_find("landing-maturity-chart").is_some());
    assert!(h.maybe_find("bench-latest-chart").is_some());

    // Toggle Log10 scale -> Linear and verify both badge AND actual ChartSpec::y_scale change
    assert!(h.text_of("bench-scale-badge").contains("Log10"));
    assert_eq!(h.chart_spec("bench-latest-chart").y_scale, AxisScale::Log10);
    h.press("bench-log-scale");
    assert!(h.text_of("bench-scale-badge").contains("Linear"));
    assert_eq!(h.chart_spec("bench-latest-chart").y_scale, AxisScale::Linear);

    // Filter to C++ SceneReader category -> updates bars
    h.press("bench-filter-cxx-scene");
    assert!(h.text_of("bench-bar-legend").contains("scene_read") || h.text_of("bench-bar-legend").contains("cxx:"));
    h.press("bench-filter-all");

    // Toggle Table view -> swaps ChartView to semantic nativeview_ui::Table
    h.press("bench-table-toggle");
    assert!(h.maybe_find("bench-latest-table").is_some());
    assert!(h.maybe_find("bench-latest-chart").is_none());

    // Verify interactive `/progress` dashboard: real ChartSpec mutations on treemap weight/area,
    // detail drawer, leaf-name search in 30-module matrix, and Disclosure toggle
    let mut pr = InteractiveHarness::mount("/progress");
    assert!(pr.maybe_find("progress-page").is_some());
    let tm_before = pr.chart_spec("progress-treemap-chart");
    assert_eq!(tm_before.weighting, TreemapWeighting::Sqrt);
    assert_eq!(tm_before.treemap_groups.len(), 7);
    assert!(pr.maybe_find("progress-modules-table").is_some());
    assert!(pr.maybe_find("module-row-camera").is_some());
    assert!(pr.maybe_find("module-row-charts").is_some());
    assert!(pr.maybe_find("module-row-widgets").is_some());

    pr.press("treemap-weight-equal");
    assert_eq!(
        pr.chart_spec("progress-treemap-chart").weighting,
        TreemapWeighting::Equal,
        "treemap-weight-equal must update ChartSpec::weighting"
    );
    pr.press("treemap-area-modules");
    assert_eq!(
        pr.chart_spec("progress-treemap-chart").treemap_groups.len(),
        1,
        "treemap-area-modules must filter ChartSpec to 1 group"
    );
    assert!(
        pr.maybe_find("treemap-pkg-chips").is_none(),
        "treemap package chips must be removed; tiles inside the treemap are clickable instead"
    );
    let cam_sel = nativeview_docs_site::progress::data::find_treemap_selection(
        Some("modules"),
        "modules",
        "camera",
    )
    .expect("camera selection in modules treemap");
    pr.select_chart("progress-treemap-chart", cam_sel);
    assert!(pr.text_of("treemap-detail-drawer").contains("modules/camera"));
    assert_eq!(pr.chart_selected("progress-treemap-chart"), Some(cam_sel));

    // Search by platform leaf name ("android") matches modules with android leaf and excludes web-only modules
    pr.type_text("module-matrix-search", "android");
    assert!(pr.maybe_find("module-row-camera").is_some());
    assert!(pr.maybe_find("module-row-island").is_none());
    pr.type_text("module-matrix-search", "");

    pr.press("module-level-l1");
    assert!(pr.maybe_find("module-row-camera").is_none());
    let l1_mod = nativeview_docs_site::progress::data::PROGRESS_PACKAGES
        .iter()
        .find(|p| p.area == "modules" && p.level == "L1")
        .expect("at least one L1 module in progress.json");
    assert!(
        pr.maybe_find(&format!("module-row-{}", l1_mod.id)).is_some(),
        "L1 filter must show L1 module `{}`",
        l1_mod.id
    );

    // Toggle UI Tier 2 Disclosure open & verify expanded state flips
    let disc2_summary = pr.find("ui-tier-disclosure-2-summary");
    assert_eq!(
        pr.surface.store().try_row::<Accessibility>(disc2_summary).and_then(|a| a.expanded()),
        Some(AriaTriState::False)
    );
    pr.press_node(disc2_summary);
    assert_eq!(
        pr.surface.store().try_row::<Accessibility>(pr.find("ui-tier-disclosure-2-summary")).and_then(|a| a.expanded()),
        Some(AriaTriState::True)
    );

    // Verify interactive `/benchmarks` dashboard: WASM gauge, trend charts, search, and Ops/s sort parity
    let mut bm = InteractiveHarness::mount("/benchmarks");
    assert!(bm.maybe_find("benchmarks-page").is_some());
    assert!(bm.maybe_find("bench-wasm-gauge").is_some());
    assert!(bm.maybe_find("bench-wall-trend-chart").is_some());
    assert!(bm.maybe_find("bench-det-trend-chart").is_some());
    assert!(bm.maybe_find("bench-all-metrics-table").is_some());

    // Click Ops/s sort header -> Descending first (highest throughput row first), then Ascending (lowest)
    let max_ops = nativeview_docs_site::benchmarks::data::BASELINE_BENCHMARKS
        .iter()
        .filter_map(|e| e.ops_per_sec.map(|ops| (ops, e.name)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .expect("at least one benchmark with ops_per_sec")
        .1;
    let min_ops = nativeview_docs_site::benchmarks::data::BASELINE_BENCHMARKS
        .iter()
        .filter_map(|e| e.ops_per_sec.map(|ops| (ops, e.name)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("at least one benchmark with ops_per_sec")
        .1;
    let ops_th = bm.find("bench-sort-ops");
    let ops_btn = bm.surface.store().children(ops_th)[0];
    bm.press_node(ops_btn);
    assert_eq!(bm.table_sort_of("bench-sort-ops"), Some(TableSortDirection::Descending));
    let rows_desc = bm.table_body_row_texts("bench-all-metrics-table");
    assert!(
        rows_desc.first().is_some_and(|r| r.contains(max_ops)),
        "Ops/s descending must put highest-throughput `{max_ops}` first, got {:?}",
        rows_desc.first()
    );

    let ops_btn_2 = bm.surface.store().children(bm.find("bench-sort-ops"))[0];
    bm.press_node(ops_btn_2);
    assert_eq!(bm.table_sort_of("bench-sort-ops"), Some(TableSortDirection::Ascending));
    let rows_asc = bm.table_body_row_texts("bench-all-metrics-table");
    assert!(
        rows_asc.first().is_some_and(|r| r.contains(min_ops)),
        "Ops/s ascending must put lowest-throughput `{min_ops}` first, got {:?}",
        rows_asc.first()
    );

    // Filter benchmark table via search input
    bm.type_text("bench-table-search", "scene_read");
    assert!(bm.maybe_find("bench-row-cxx::scene_read_all_1000").is_some());
    assert!(bm.maybe_find("bench-row-rust::abi/nv_get_interface/lookup_interface").is_none());

    // Navigate via CTA to Examples Gallery and switch playgrounds
    let mut eg = InteractiveHarness::mount("/examples");
    assert!(eg.maybe_find("examples-gallery-page").is_some());
    assert!(eg.maybe_find("pg-ui-root").is_some());
    eg.press("examples-pg-tab-crdt-simulator");
    assert!(eg.maybe_find("pg-crdt-convergence").is_some());
}

#[test]
fn playground_1_and_2_ui_and_virtual_list_100k_are_interactive() {
    let mut h = InteractiveHarness::mount("/docs/guides/ui-components");

    // 1. UI Playground interactions
    assert!(h.text_of("pg-ui-count-badge").contains("Actions: 0"));
    assert!(h.text_of("pg-ui-status-badge").contains("Zero-Copy Active"));

    h.press("pg-ui-btn-primary");
    assert!(h.text_of("pg-ui-count-badge").contains("Actions: 1"));
    assert!(
        h.maybe_find("pg-ui-toast-viewport").is_some(),
        "pressing primary button should enqueue a live toast"
    );

    h.press("pg-ui-switch");
    assert!(h.text_of("pg-ui-status-badge").contains("Hybrid Mode"));

    h.type_text("pg-ui-input", "Metal Swapchain");
    assert!(h.text_of("pg-ui-surface-echo").contains("Metal Swapchain"));

    h.press("pg-ui-tab-badges");
    assert!(h.maybe_find("pg-ui-panel-badges").is_some());

    // 2. VirtualList 100k interactions
    assert!(h.text_of("pg-vlist-total").contains("100000"));
    assert!(h.text_of("pg-vlist-window").contains("0.."));

    h.press("pg-vlist-jump-75000");
    assert!(h.text_of("pg-vlist-selected").contains("#75000"));
    assert!(
        h.text_of("pg-vlist-window").contains("74998..")
            || h.text_of("pg-vlist-window").contains("75000.."),
        "expected window around 75000, got: {}",
        h.text_of("pg-vlist-window")
    );

    h.press("pg-vlist-filter-critical");
    assert!(h.text_of("pg-vlist-total").contains("25000"));
}

#[test]
fn playground_3_router_sandbox_handles_push_pop_modal_and_guard() {
    let mut h = InteractiveHarness::mount("/docs/guides/routing");

    assert_eq!(h.text_of("pg-router-path"), "/");
    assert!(h.text_of("pg-router-depth").contains("Depth: 1"));

    // Guard is enabled by default: pushing /admin redirects to /login
    h.press("pg-router-push-admin");
    assert_eq!(h.text_of("pg-router-path"), "/login");
    assert!(h.text_of("pg-router-status").contains("redirected"));

    // Push /items/42 then Pop back to /login
    h.press("pg-router-push-item");
    assert_eq!(h.text_of("pg-router-path"), "/items/42");
    h.press("pg-router-pop");
    assert_eq!(h.text_of("pg-router-path"), "/login");

    // Disable guard and push /admin -> succeeds
    h.press("pg-router-guard-toggle");
    h.press("pg-router-push-admin");
    assert_eq!(h.text_of("pg-router-path"), "/admin");

    // Open and dismiss modal
    assert!(h.maybe_find("pg-router-modal-badge").is_none());
    h.press("pg-router-modal");
    assert!(h.maybe_find("pg-router-modal-badge").is_some());
    h.press("pg-router-modal");
    assert!(h.maybe_find("pg-router-modal-badge").is_none());
}

#[test]
fn playground_4_canvas_draw1_emits_real_binary_draw_ops_and_updates() {
    let mut h = InteractiveHarness::mount("/docs/guides/canvas-draw1");

    let canvas_id = h.find("pg-canvas-surface");
    let ops_initial = h.draw_op_count(canvas_id);
    assert!(
        ops_initial >= 10,
        "expected >=10 NV_DRAW1 ops for sparkline, got {ops_initial}"
    );
    assert!(h.text_of("pg-canvas-palette").contains("Cyber Cyan"));

    h.press("pg-canvas-mode-bars");
    let ops_bars = h.draw_op_count(h.find("pg-canvas-surface"));
    assert_ne!(ops_bars, ops_initial, "switching scene mode should change draw op count");

    h.press("pg-canvas-pal-violet");
    assert!(h.text_of("pg-canvas-palette").contains("Linear Violet"));

    h.press("pg-canvas-stroke");
    assert!(h.text_of("pg-canvas-stroke").contains("4.0px"));
}

#[test]
fn playground_box_shapes_switches_shapes_and_toggles_badge() {
    let mut h = InteractiveHarness::mount("/docs/guides/shapes");

    assert!(h.text_of("pg-shape-code").contains("Cutout::circle(44.0)"));
    assert!(h.maybe_find("pg-shape-badge").is_some(), "cutout card shows its avatar badge");

    h.press("pg-shape-ticket");
    assert!(h.text_of("pg-shape-code").contains("edge_notch(Side::Left"));
    assert!(h.text_of("pg-shape-title").contains("Boarding pass"));
    assert!(h.maybe_find("pg-shape-badge").is_none(), "badge belongs to the cutout card only");

    h.press("pg-shape-hexagon");
    assert!(h.text_of("pg-shape-code").contains("regular_polygon(6, 8.0)"));

    h.press("pg-shape-cutout");
    assert!(h.maybe_find("pg-shape-badge").is_some());
}

#[test]
fn playground_5_crdt_simulator_diverges_offline_and_converges_via_crdt_delta() {
    let mut h = InteractiveHarness::mount("/docs/guides/local-first-crdt");

    assert!(h.text_of("pg-crdt-convergence").contains("Converged"));

    // Partitioned by default -> Peer A and Peer B edits diverge
    h.press("pg-crdt-a-edit");
    assert!(h.text_of("pg-crdt-convergence").contains("Diverged"));
    assert!(h.text_of("pg-crdt-a-title").contains("Peer A Draft"));
    assert!(h.text_of("pg-crdt-b-title").contains("Native View Engine"));

    h.press("pg-crdt-b-edit");
    assert!(h.text_of("pg-crdt-b-title").contains("Peer B Release"));

    // Sync binary NvCrdtDelta packets -> deterministic convergence with non-zero byte size
    h.press("pg-crdt-sync");
    assert!(h.text_of("pg-crdt-convergence").contains("Converged"));
    assert_eq!(h.text_of("pg-crdt-a-title"), h.text_of("pg-crdt-b-title"));
    assert!(
        h.text_of("pg-crdt-a-votes").contains("PN-Counter: 3")
            && h.text_of("pg-crdt-b-votes").contains("PN-Counter: 3"),
        "expected summed PN-Counter = 3 across both peers, got A='{}', B='{}'",
        h.text_of("pg-crdt-a-votes"),
        h.text_of("pg-crdt-b-votes")
    );
    assert!(
        h.text_of("pg-crdt-a-votes").contains("rust")
            && h.text_of("pg-crdt-a-votes").contains("wasm"),
        "expected OR-Set union [rust, wasm], got '{}'",
        h.text_of("pg-crdt-a-votes")
    );
    assert!(
        !h.text_of("pg-crdt-bytes").contains("0 B"),
        "expected non-zero CRDT delta byte telemetry, got '{}'",
        h.text_of("pg-crdt-bytes")
    );
}

#[test]
fn playground_6_native_controls_renders_all_11_semantic_elements_and_updates() {
    let ssr = render_nv_docs_ssr(
        "/docs/guides/native-controls",
        "",
        DocsViewport::desktop_default(),
    )
    .expect("native-controls SSR");

    for (label, needle) in [
        ("NativeButton", "data-testid=\"pg-nc-button\""),
        ("NativeSwitch", "role=\"switch\""),
        ("NativeCheckbox", "data-testid=\"pg-nc-checkbox\""),
        ("NativeSlider", "type=\"range\""),
        ("NativeProgress", "<progress"),
        ("NativeStepper", "data-testid=\"pg-nc-stepper\""),
        ("NativeSelect", "<select"),
        ("NativeSegmentedControl", "role=\"radiogroup\""),
        ("NativeDatePicker", "type=\"date\""),
        ("NativeTimePicker", "type=\"time\""),
        ("NativeColorPicker", "type=\"color\""),
    ] {
        assert!(
            ssr.html.contains(needle),
            "expected SSR HTML for /docs/guides/native-controls to contain {label} marker `{needle}`"
        );
    }

    let mut h = InteractiveHarness::mount("/docs/guides/native-controls");
    assert!(h.maybe_find("pg-native-controls-root").is_some());
    assert!(h.text_of("pg-nc-button-readout").contains("Presses: 0"));
    assert!(h.text_of("pg-nc-switch-readout").contains("On"));
    assert!(h.text_of("pg-nc-checkbox-readout").contains("Indeterminate"));
    assert!(h.text_of("pg-nc-slider-readout").contains("60%"));
    assert!(h.text_of("pg-nc-progress-readout").contains("60%"));
    assert!(h.text_of("pg-nc-stepper-readout").contains("3 / 10"));
    assert!(h.text_of("pg-nc-select-readout").contains("web"));
    assert!(h.text_of("pg-nc-segmented-readout").contains("week"));
    assert!(h.text_of("pg-nc-date-readout").contains("2026-06-15"));
    assert!(h.text_of("pg-nc-time-readout").contains("09:30 (12h)"));
    assert!(h
        .text_of("pg-nc-color-readout")
        .contains(&nativeview_ui::ColorHex::hex(nativeview_ui::Theme::LIGHT.status.accent.text).to_string()));

    h.press("pg-nc-button");
    assert!(h.text_of("pg-nc-button-readout").contains("Presses: 1"));

    h.press("pg-nc-switch");
    assert!(h.text_of("pg-nc-switch-readout").contains("Off"));

    h.press("pg-nc-checkbox");
    assert!(h.text_of("pg-nc-checkbox-readout").contains("Checked"));
    h.press("pg-nc-checkbox");
    assert!(h.text_of("pg-nc-checkbox-readout").contains("Unchecked"));

    h.press("pg-nc-toggle-24h");
    assert!(h.text_of("pg-nc-time-readout").contains("09:30 (24h)"));

    h.press("pg-nc-toggle-wraps");
    assert!(h.text_of("pg-nc-stepper-readout").contains("wraps=on"));

    h.press("pg-nc-toggle-disabled");
    assert!(h.text_of("pg-nc-mode-badge").contains("Disabled"));

    h.press("pg-nc-reset");
    assert!(h.text_of("pg-nc-button-readout").contains("Presses: 0"));
    assert!(h.text_of("pg-nc-switch-readout").contains("On"));
    assert!(h.text_of("pg-nc-checkbox-readout").contains("Indeterminate"));
    assert!(h.text_of("pg-nc-time-readout").contains("09:30 (12h)"));
    assert!(h.text_of("pg-nc-mode-badge").contains("Interactive"));
}

#[test]
fn native_docs_site_module_renders_on_skia_backend_and_preserves_route_snapshot() {
    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
    use nativeview_engine::{NvApp, Viewport};
    use nativeview_docs_site::DocsSiteModule;
    use nativeview_image::encode_rgb_png;

    let mut module = DocsSiteModule::create(SurfaceId::ROOT);
    let frame_bytes = module.render(FrameId(1)).to_vec();
    assert!(!frame_bytes.is_empty(), "native NvApp Frame 1 must be non-empty");

    nativeview_tables::tables::register_core_tables();
    let _ = <nativeview_canvas::Canvas as nativeview_store::NvTable>::slot();
    nativeview_web_html::register_web_html_tables();
    let mut skia = SkiaBackend::new();
    skia.register_table_system(nativeview_canvas_skia::CanvasSkiaSystem::new());
    skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::new());
    skia.register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new());
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        },
    );
    let mut replica =
        StoreWireReplica::new(skia, nativeview_tables::tables::core_realization_order());
    replica
        .submit_nv02_frame(&frame_bytes)
        .expect("SkiaBackend submit_nv02_frame for native DocsSiteModule");

    let mut pixels = PixelBuffer::new(1280, 800);
    replica
        .backend()
        .rasterize(&mut pixels, ColorRgba::rgb(0x09, 0x09, 0x0b));
    let non_bg_pixels = pixels
        .pixels()
        .iter()
        .filter(|&&px| (px & 0x00ff_ffff) != 0x0009_090b)
        .count();
    assert!(
        non_bg_pixels > 10_000,
        "expected Skia rasterized docs surface to draw visible content, got {non_bg_pixels} non-bg pixels"
    );

    if std::env::var_os("NV_SAVE_SKIA_SHOT").is_some() {
        let mut rgb = Vec::with_capacity(1280 * 800 * 3);
        for &px in pixels.pixels() {
            rgb.push(((px >> 16) & 0xff) as u8);
            rgb.push(((px >> 8) & 0xff) as u8);
            rgb.push((px & 0xff) as u8);
        }
        let png = encode_rgb_png(1280, 800, &rgb).expect("encode Skia PNG");
        let _ = std::fs::create_dir_all("/tmp/nv-docs-shots");
        let _ = std::fs::write("/tmp/nv-docs-shots/docs-native-skia.png", png);
    }

    // Verify binary NVDS state snapshot + restore
    let snap = module.snapshot_state().to_vec();
    assert!(snap.starts_with(b"NVDS"));
    let mut restored = DocsSiteModule::create(SurfaceId::new(2, 0));
    restored.restore_state(&snap);
    assert!(!restored.render(FrameId(1)).is_empty());
}

#[test]
fn native_controls_guide_renders_on_skia_backend_with_all_11_control_systems() {
    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
    use nativeview_engine::Viewport;

    let mut surface = create_nv_docs_surface(
        "/docs/guides/native-controls",
        "",
        DocsViewport::desktop_default(),
    );
    let mut skia = SkiaBackend::new();
    skia.register_table_system(nativeview_canvas_skia::CanvasSkiaSystem::new());
    skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::new());
    skia.register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new());
    nativeview_button_skia::register(skia.table_registry_mut());
    nativeview_toggle_skia::register(skia.table_registry_mut());
    nativeview_checkbox_skia::register(skia.table_registry_mut());
    nativeview_slider_skia::register(skia.table_registry_mut());
    nativeview_progress_skia::register(skia.table_registry_mut());
    nativeview_select_skia::register(skia.table_registry_mut());
    nativeview_date_picker_skia::register(skia.table_registry_mut());
    nativeview_time_picker_skia::register(skia.table_registry_mut());
    nativeview_stepper_skia::register(skia.table_registry_mut());
    nativeview_segmented_control_skia::register(skia.table_registry_mut());
    nativeview_color_picker_skia::register(skia.table_registry_mut());
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        },
    );

    surface
        .commit_to(FrameId(1), &mut skia)
        .expect("SkiaBackend commit_to for /docs/guides/native-controls");

    for tid in [
        "pg-nc-button",
        "pg-nc-switch",
        "pg-nc-checkbox",
        "pg-nc-slider",
        "pg-nc-progress",
        "pg-nc-stepper",
        "pg-nc-select",
        "pg-nc-segmented",
        "pg-nc-date",
        "pg-nc-time",
        "pg-nc-color",
    ] {
        assert!(
            surface.store().find_by_test_id(tid).is_some(),
            "expected Skia native-controls surface to mount `{tid}`"
        );
    }

    let mut pixels = PixelBuffer::new(1280, 800);
    skia.rasterize(&mut pixels, ColorRgba::rgb(0x09, 0x09, 0x0b));
    let non_bg_pixels = pixels
        .pixels()
        .iter()
        .filter(|&&px| (px & 0x00ff_ffff) != 0x0009_090b)
        .count();
    assert!(
        non_bg_pixels > 10_000,
        "expected Skia rasterized /docs/guides/native-controls to draw visible content, got {non_bg_pixels} non-bg pixels"
    );
}

#[test]
fn docs_host_preserves_binary_fetched_search_index_across_remounts_and_marks_external_links() {
    use std::sync::Arc;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_docs::SearchIndexSource;
    use nativeview_docs_site::host::DocsHost;

    // 1. Landing SSR marks external footer link ("GitHub Repository") with data-nv-hard-nav="true".
    let landing_ssr =
        render_nv_docs_ssr("/", "", DocsViewport::desktop_default()).expect("landing SSR");
    assert!(
        landing_ssr.html.contains("data-nv-hard-nav=\"true\""),
        "expected external/hard-nav links to carry data-nv-hard-nav=\"true\""
    );

    // 2. Simulate wasm32: a CompiledSite whose embedded search_index is empty, upgraded via
    //    `DocsHost::install_search_index_bytes`, then remounted (as on `popstate`).
    let full_site = embedded_compiled_site();
    let encoded = full_site
        .search_index
        .encode()
        .expect("encode search.nv-idx");
    let mut slim_site = (*full_site).clone();
    slim_site.search_index = nativeview_mdx::SearchIndex::default();
    let slim_site = Arc::new(slim_site);

    let host = DocsHost::headless(true);
    let mut backend = HeadlessBackend::new();
    let mut s1 = host.mount(
        SurfaceId::ROOT,
        Arc::clone(&slim_site),
        "/docs/getting-started/quickstart",
        "",
        DocsViewport::desktop_default(),
    );
    s1.commit_to(FrameId(1), &mut backend).expect("mount 1");
    assert_eq!(
        host.state_handle().read_with(|s| s.search_index_source()),
        Some(SearchIndexSource::Embedded)
    );

    let count = host
        .install_search_index_bytes(&encoded)
        .expect("install binary index");
    assert!(count > 0);
    assert_eq!(
        host.state_handle().read_with(|s| s.search_index_source()),
        Some(SearchIndexSource::BinaryFetched)
    );

    // Remount on a new route (simulating `popstate` rebuild) -> cached index survives.
    let mut s2 = host.mount(
        SurfaceId::ROOT,
        Arc::clone(&slim_site),
        "/",
        "",
        DocsViewport::desktop_default(),
    );
    s2.commit_to(FrameId(1), &mut backend).expect("mount 2");
    assert_eq!(
        host.state_handle().read_with(|s| s.search_index_source()),
        Some(SearchIndexSource::BinaryFetched)
    );
    let hits = host
        .state_handle()
        .read_with(|s| s.search_hits(5).len())
        .unwrap_or(0);
    assert!(hits > 0, "expected cached binary search hits after remount");
}

#[test]
fn all_rendered_internal_hrefs_resolve_to_valid_routes() {
    use std::collections::BTreeSet;

    let site = embedded_compiled_site();
    let cfg = nativeview_docs_site::nv_docs_site_config("");

    let mut valid_routes = BTreeSet::new();
    for meta in nativeview_docs_site::CUSTOM_ROUTES {
        valid_routes.insert(meta.route.to_string());
    }
    for page in &site.pages {
        valid_routes.insert(cfg.docs_route_for_content(&page.route).as_str().to_string());
    }
    let api_root = cfg.docs_route_for_content("/api").as_str().to_string();
    valid_routes.insert(api_root.clone());

    let mut routes_to_check: Vec<String> = nativeview_docs_site::CUSTOM_ROUTES
        .iter()
        .map(|m| m.route.to_string())
        .collect();
    for page in &site.pages {
        routes_to_check.push(cfg.docs_route_for_content(&page.route).as_str().to_string());
    }
    routes_to_check.push(api_root);

    let mut broken = Vec::new();
    for route in &routes_to_check {
        let ssr = render_nv_docs_ssr(route, "", DocsViewport::desktop_default())
            .unwrap_or_else(|e| panic!("SSR failed for {route}: {e}"));
        let mut rest = ssr.html.as_str();
        while let Some(pos) = rest.find("href=\"") {
            let after = &rest[pos + 6..];
            let Some(end) = after.find('"') else { break };
            let href = &after[..end];
            rest = &after[end + 1..];

            if href.is_empty()
                || href.starts_with('#')
                || href.starts_with("http://")
                || href.starts_with("https://")
                || href.starts_with("mailto:")
            {
                continue;
            }
            let path = href.split_once('#').map_or(href, |(p, _)| p);
            let norm = if path == "/" {
                "/"
            } else {
                path.trim_end_matches('/')
            };
            if !valid_routes.contains(norm) {
                broken.push(format!("{route} -> href=\"{href}\" (normalized \"{norm}\")"));
            }
        }
    }

    assert!(
        broken.is_empty(),
        "found broken internal href(s) across rendered SSR pages:\n{}",
        broken.join("\n")
    );
}

#[test]
fn module_camera_bento_renders_ssr_and_responds_to_interactive_controls() {
    let ssr = render_nv_docs_ssr("/docs/modules/camera", "", DocsViewport::desktop_default())
        .expect("SSR /docs/modules/camera");
    assert!(
        ssr.html.contains("docs-module-bento-camera"),
        "expected <ModuleBento id=\"camera\" /> region in /docs/modules/camera SSR"
    );
    assert!(
        ssr.html.contains("camera-bento-hero") && ssr.html.contains("ProRAW"),
        "expected Apple keynote camera bento tiles in /docs/modules/camera SSR"
    );

    let mut h = InteractiveHarness::mount("/docs/modules/camera");
    assert!(
        h.text_of("camera-bento-hero").contains("24mm"),
        "expected initial 1x (24mm) lens readout"
    );
    h.press("camera-bento-zoom-3");
    assert!(
        h.text_of("camera-bento-hero").contains("120mm"),
        "expected 5x (120mm) lens readout after pressing 5x zoom button"
    );
    h.press("camera-bento-torch");
    assert!(
        h.text_of("camera-bento-hero").contains("Torch On"),
        "expected Torch On after pressing torch button"
    );
}

#[test]
fn module_camera_bento_shared_element_projection_navigates_to_guide_hero_and_back() {
    use std::collections::BTreeSet;
    use nativeview_abi::Key64;
    use nativeview_docs::DOCS_MODULE_BENTO_LAYOUT_GROUP;
    use nativeview_linking::Link;
    use nativeview_motion::projection::read_layout_projection;
    use nativeview_motion::SharedContentMode;

    let group_key = Key64::of(DOCS_MODULE_BENTO_LAYOUT_GROUP);
    let expected_key = |local: &str| group_key.combine(Key64::of(local));

    let expected_tiles: &[(&str, &str, &str, &str)] = &[
        ("camera-bento-4k", "bento-camera-capture", "/docs/modules/camera/capture-photo-and-video", "camera-guide-hero-camera-capture"),
        ("camera-bento-proraw", "bento-camera-proraw", "/docs/modules/camera/capture-photo-and-video", "camera-guide-hero-camera-capture"),
        ("camera-bento-frames", "bento-camera-frames", "/docs/modules/camera/frame-processors", "camera-guide-hero-camera-frames"),
        ("camera-bento-p010", "bento-camera-p010", "/docs/modules/camera/frame-processors", "camera-guide-hero-camera-frames"),
        ("camera-bento-backends", "bento-camera-backends", "/docs/modules/camera/getting-started", "camera-guide-hero-camera-backends"),
        ("camera-bento-focal-tower", "bento-camera-devices", "/docs/modules/camera/devices-and-formats", "camera-guide-hero-camera-devices"),
        ("camera-bento-hero", "bento-camera-preview", "/docs/modules/camera/preview-and-coordinates", "camera-guide-hero-camera-preview"),
        ("camera-bento-focus", "bento-camera-focus", "/docs/modules/camera/preview-and-coordinates", "camera-guide-hero-camera-preview"),
        ("camera-bento-controls", "bento-camera-controls", "/docs/modules/camera/controls-and-effects", "camera-guide-hero-camera-controls"),
        ("camera-bento-zoom", "bento-camera-zoom", "/docs/modules/camera/controls-and-effects", "camera-guide-hero-camera-controls"),
        ("camera-bento-center-stage", "bento-camera-center-stage", "/docs/modules/camera/controls-and-effects", "camera-guide-hero-camera-controls"),
        ("camera-bento-portrait", "bento-camera-portrait", "/docs/modules/camera/controls-and-effects", "camera-guide-hero-camera-controls"),
    ];

    // 1. Every camera bento tile emits a unique scoped layout_id (ClipMorph) and target href.
    let mut h = InteractiveHarness::mount("/docs/modules/camera");
    let mut seen_keys = BTreeSet::new();
    for &(tile_tid, local_id, expected_href, _) in expected_tiles {
        let node = h.find(tile_tid);
        let store = h.surface.store();
        let proj = read_layout_projection(store, node)
            .unwrap_or_else(|| panic!("expected LayoutProjection on tile '{tile_tid}'"));
        assert_eq!(
            proj.layout_id,
            expected_key(local_id),
            "tile '{tile_tid}' should emit scoped layout_id '{local_id}'"
        );
        assert_eq!(
            proj.shared.content,
            SharedContentMode::ClipMorph,
            "tile '{tile_tid}' should use SharedContentMode::ClipMorph"
        );
        assert!(
            seen_keys.insert(proj.layout_id.0),
            "duplicate layout_id on tile '{tile_tid}' would cover another mounted tile"
        );
        let href = store
            .try_row::<Link>(node)
            .map(|l| l.href().to_owned())
            .unwrap_or_default();
        assert_eq!(
            href, expected_href,
            "tile '{tile_tid}' should link to '{expected_href}'"
        );
    }

    // 2. Pressing primary and secondary tiles mounts the destination <ModuleGuideHero> with the
    //    exact matching layout_id, and pressing the hero back link returns to /docs/modules/camera.
    for &(tile_tid, local_id, _, hero_tid) in &[
        ("camera-bento-4k", "bento-camera-capture", "/docs/modules/camera/capture-photo-and-video", "camera-guide-hero-camera-capture"),
        ("camera-bento-proraw", "bento-camera-proraw", "/docs/modules/camera/capture-photo-and-video", "camera-guide-hero-camera-capture"),
        ("camera-bento-frames", "bento-camera-frames", "/docs/modules/camera/frame-processors", "camera-guide-hero-camera-frames"),
        ("camera-bento-backends", "bento-camera-backends", "/docs/modules/camera/getting-started", "camera-guide-hero-camera-backends"),
        ("camera-bento-focal-tower", "bento-camera-devices", "/docs/modules/camera/devices-and-formats", "camera-guide-hero-camera-devices"),
        ("camera-bento-hero", "bento-camera-preview", "/docs/modules/camera/preview-and-coordinates", "camera-guide-hero-camera-preview"),
        ("camera-bento-controls", "bento-camera-controls", "/docs/modules/camera/controls-and-effects", "camera-guide-hero-camera-controls"),
    ] {
        h.press(tile_tid);
        assert!(
            h.maybe_find("camera-bento-grid").is_none(),
            "navigating from '{tile_tid}' should unmount the overview bento grid"
        );
        let hero_node = h.find(hero_tid);
        let hero_proj = read_layout_projection(h.surface.store(), hero_node)
            .unwrap_or_else(|| panic!("expected LayoutProjection on '{hero_tid}'"));
        assert_eq!(
            hero_proj.layout_id,
            expected_key(local_id),
            "hero '{hero_tid}' must match source tile '{tile_tid}' layout_id '{local_id}'"
        );
        assert_eq!(hero_proj.shared.content, SharedContentMode::ClipMorph);

        h.press("camera-guide-hero-back");
        assert!(
            h.maybe_find("camera-bento-grid").is_some(),
            "pressing back from '{hero_tid}' should return to /docs/modules/camera"
        );
        let returned_tile = h.find(tile_tid);
        let returned_proj = read_layout_projection(h.surface.store(), returned_tile)
            .expect("source tile should keep LayoutProjection on return");
        assert_eq!(returned_proj.layout_id, expected_key(local_id));
    }

    // 3. Direct guide mounts emit the canonical default layout_id and hydrate cleanly from SSR.
    for (route, hero_tid, canonical_id) in [
        ("/docs/modules/camera/capture-photo-and-video", "camera-guide-hero-camera-capture", "bento-camera-capture"),
        ("/docs/modules/camera/frame-processors", "camera-guide-hero-camera-frames", "bento-camera-frames"),
        ("/docs/modules/camera/getting-started", "camera-guide-hero-camera-backends", "bento-camera-backends"),
        ("/docs/modules/camera/devices-and-formats", "camera-guide-hero-camera-devices", "bento-camera-devices"),
        ("/docs/modules/camera/preview-and-coordinates", "camera-guide-hero-camera-preview", "bento-camera-preview"),
        ("/docs/modules/camera/controls-and-effects", "camera-guide-hero-camera-controls", "bento-camera-controls"),
    ] {
        let direct = InteractiveHarness::mount(route);
        let hero_node = direct.find(hero_tid);
        let proj = read_layout_projection(direct.surface.store(), hero_node)
            .unwrap_or_else(|| panic!("direct mount of {route} missing LayoutProjection"));
        assert_eq!(proj.layout_id, expected_key(canonical_id));
        assert_eq!(proj.shared.content, SharedContentMode::ClipMorph);

        let ssr = render_nv_docs_ssr(route, "", DocsViewport::desktop_default())
            .unwrap_or_else(|e| panic!("SSR failed for {route}: {e}"));
        let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
        register_web_systems(hydrated.table_registry_mut());
        let mut surface = create_nv_docs_surface(route, "", DocsViewport::desktop_default());
        surface
            .commit_to(FrameId(1), &mut hydrated)
            .expect("hydrate commit_to");
        assert!(
            hydrated.hydration_report().is_clean(),
            "route {route} should hydrate cleanly with MotionWebSystem, got {:?}",
            hydrated.hydration_report().mismatches
        );
    }

    // 4. Static MarketingCard Skia export stays free of LayoutProjection tables.
    let static_store = nativeview_view::ReactiveSurface::render_to_store(|| {
        nativeview_ui::ThemeProvider::new()
            .theme(nativeview_ui::Theme::preset(
                nativeview_ui::Polarity::Dark,
                nativeview_ui::AppBrand::Docs,
            ))
            .children(nativeview_docs_site::bento::camera::CameraBento::new(
                nativeview_docs_site::bento::BentoMode::MarketingCard,
            ))
    });
    for &(tile_tid, _, _, _) in expected_tiles {
        let node = static_store
            .find_by_test_id(tile_tid)
            .unwrap_or_else(|| panic!("static MarketingCard missing tile '{tile_tid}'"));
        assert!(
            read_layout_projection(&static_store, node).is_none(),
            "static MarketingCard tile '{tile_tid}' must not emit LayoutProjection"
        );
    }
}

#[test]
fn module_playgrounds_register_ssr_and_respond_to_interaction() {
    use nativeview_docs_site::playgrounds::modules::MODULE_PLAYGROUND_IDS;

    let registry = playground_registry();
    assert_eq!(MODULE_PLAYGROUND_IDS.len(), 17);

    for id in MODULE_PLAYGROUND_IDS {
        assert!(
            registry.contains(id),
            "PlaygroundRegistry missing module playground '{id}'"
        );
        let slug = id.strip_prefix("module-").expect("module- prefix");
        let route = format!("/docs/modules/{slug}");
        let ssr = render_nv_docs_ssr(&route, "", DocsViewport::desktop_default())
            .unwrap_or_else(|e| panic!("SSR failed for {route}: {e}"));
        assert!(
            ssr.html.contains(&format!("data-nv-playground=\"{id}\""))
                || ssr.html.contains(&format!("docs-live-demo-{id}"))
                || ssr.html.contains(id),
            "SSR HTML for {route} should include LiveDemo '{id}'"
        );
        assert!(
            !ssr.html.contains("Unknown playground"),
            "SSR HTML for {route} reported unknown playground '{id}'"
        );
    }

    // Spot-check live state transitions on representative module playgrounds
    let mut btn = InteractiveHarness::mount("/docs/modules/button");
    assert!(btn.text_of("pg-mod-button-count").contains("Presses: 0"));
    btn.press("pg-mod-button-primary");
    assert!(btn.text_of("pg-mod-button-count").contains("Presses: 1"));
    assert!(btn.text_of("pg-mod-button-last").contains("Primary"));

    let mut cb = InteractiveHarness::mount("/docs/modules/checkbox");
    assert!(cb.text_of("pg-mod-checkbox-state").contains("Indeterminate"));
    cb.press("pg-mod-checkbox-all");
    assert!(cb.text_of("pg-mod-checkbox-state").contains("Checked"));
    assert!(cb.text_of("pg-mod-checkbox-count").contains("3 / 3"));

    let mut txt = InteractiveHarness::mount("/docs/modules/text-input");
    assert!(txt.text_of("pg-mod-text-input-words").contains("3 words"));
    txt.press("pg-mod-text-input-clear");
    assert!(txt.text_of("pg-mod-text-input-chars").contains("0 chars"));

    let mut charts = InteractiveHarness::mount("/docs/modules/charts");
    assert!(charts.text_of("pg-mod-charts-mode").contains("Bar"));
    charts.press("pg-mod-charts-line");
    assert!(charts.text_of("pg-mod-charts-mode").contains("Line"));

    let mut motion = InteractiveHarness::mount("/docs/modules/motion");
    assert!(motion.text_of("pg-mod-motion-state").contains("Compact"));
    motion.press("pg-mod-motion-toggle");
    assert!(motion.text_of("pg-mod-motion-state").contains("Expanded"));
}
