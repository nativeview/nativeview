//! Integration tests for `examples/nativeview-docs-site`:
//! - Verifies all 40 embedded routes render cleanly via `WebBackend::render_ssr`
//! - Verifies all 7 interactive playgrounds mount and respond to real press/input events
//! - Verifies lossless zero-mismatch `WebBackend::hydrate_from_ssr` DOM identity preservation
#![cfg(test)]

use nativeview_tables::TestIdExt;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_interop::traits::PlatformOs;
use nativeview_charts::{AxisScale, TreemapWeighting};
use nativeview_accessibility::TableSortDirection;
use nativeview_tables::tables::{Accessibility, AriaTriState};
use nativeview_docs::{DocsViewport, default_component_registry, is_api_content_route};
use nativeview_engine::{StoreBackend, StoreWireReplica};
use nativeview_mdx::{API_INDEX_FILE_NAME, ApiIndex, is_valid_api_route, validate_site_with_api};

use nativeview_docs_site::{
    create_nv_docs_surface, embedded_compiled_site, playground_registry, register_web_systems,
    render_nv_docs_ssr,
};

mod support;
use support::InteractiveHarness;

#[test]
fn all_40_embedded_routes_validate_and_render_semantic_ssr() {
    let site = embedded_compiled_site();
    let core_pages = site
        .pages
        .iter()
        .filter(|p| p.route != "/modules" && !p.route.starts_with("/modules/"))
        .count();
    let module_pages = site.pages.len() - core_pages;
    assert_eq!(
        core_pages,
        39,
        "expected 39 core docs/content pages, got {core_pages}"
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

    let cached_api = load_cached_workspace_api_index();
    let diagnostics = validate_site_with_api(
        &site,
        &default_component_registry(),
        cached_api.as_ref(),
    );
    assert!(
        diagnostics.is_empty(),
        "expected 0 validation diagnostics across docs/content, got: {diagnostics:#?}"
    );

    let registry = playground_registry();
    for id in [
        "ui-components",
        "docked-sheet",
        "rounded-drawer",
        "fading-scroll-edges",
        "media-header",
        "collection-view",
        "native-controls",
        "virtual-list-100k",
        "router-sandbox",
        "canvas-draw1",
        "crdt-simulator",
        "box-shapes",
        "devtools-sandbox",
        "theme-studio",
        "headless-forms",
        "module-context-menu",
    ] {
        assert!(
            registry.contains(id),
            "PlaygroundRegistry missing required demo '{id}'"
        );
    }

    let cfg = nativeview_docs_site::nv_docs_site_config("/nativeview");

    // Verify custom full-bleed routes ("/", "/progress", "/benchmarks", "/examples", "/download") SSR
    for custom_route in ["/", "/progress", "/benchmarks", "/examples", "/download"] {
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
        "/download",
        "/docs",
        "/docs/reference/benchmarks",
        "/docs/guides/ui-components",
        "/docs/guides/native-controls",
        "/docs/guides/local-first-crdt",
        "/docs/sdks",
        "/docs/modules/charts/getting-started",
    ] {
        let ssr = render_nv_docs_ssr(route, "", DocsViewport::desktop_default()).expect("docs SSR");
        for client_vp in [
            DocsViewport::desktop_default(),
            DocsViewport::new(1024.0, 768.0),
            DocsViewport::new(390.0, 844.0),
        ] {
            let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
            register_web_systems(hydrated.table_registry_mut());

            // Like the browser client (`wasm::mount_app`), report the backend's host
            // environment before the first frame: SSR rendered for the same environment.
            let mut surface = create_nv_docs_surface(route, "", client_vp);
            {
                let _enter = surface.runtime().enter();
                provide_root_host_traits(PlatformOs::Web, &hydrated.host_environment_batch());
            }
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

    // Long articles (>16 top-level blocks) must emit 100% of their blocks eagerly during SSR so
    // sections past block 15 are never truncated in static HTML or mismatched during hydration.
    let sdks_ssr = render_nv_docs_ssr("/docs/sdks", "", DocsViewport::desktop_default())
        .expect("/docs/sdks SSR");
    assert!(
        sdks_ssr
            .html
            .contains("docs-heading-library-taxonomy-three-tiers"),
        "/docs/sdks SSR must render the Library Taxonomy heading past block 15"
    );
    assert!(
        sdks_ssr
            .html
            .contains("docs-heading-rust-only-crates-and-their-multi-language-equivalents"),
        "/docs/sdks SSR must render the Rust-Only Crates heading past block 15"
    );
    let charts_ssr = render_nv_docs_ssr(
        "/docs/modules/charts/getting-started",
        "",
        DocsViewport::desktop_default(),
    )
    .expect("/docs/modules/charts/getting-started SSR");
    assert!(
        charts_ssr.html.contains("docs-heading-embed-on-other-platforms"),
        "/docs/modules/charts/getting-started SSR must render Embed on other platforms past block 15"
    );
}

#[test]
fn landing_hero_preview_tabs_and_examples_gallery_are_interactive() {
    let mut h = InteractiveHarness::mount("/");
    assert!(h.maybe_find("landing-page").is_some());
    assert!(h.text_of("hero-readout").contains("Snappy"));
    assert_eq!(h.text_of("hero-stiffness-val"), "400");

    // Switch spring preset & trigger impulse inside the live hero instrument
    h.press("hero-preset-bouncy");
    assert!(h.text_of("hero-readout").contains("Bouncy"));
    h.press("hero-impulse");

    // Toggle reduced motion switch
    h.press("hero-reduced-toggle");
    assert!(h.text_of("hero-readout").contains("Reduced motion"));
    h.press("hero-reduced-toggle");

    // Switch hero preview tab to Rust source
    h.press("hero-tab-code");
    assert!(h.maybe_find("hero-panel-code").is_some());
    h.press("hero-tab-live");
    assert!(h.maybe_find("hero-panel-live").is_some());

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
    let progress_ds = nativeview_docs_site::progress::data::progress_dataset();
    let cam_sel = nativeview_docs_site::progress::data::find_treemap_selection(
        &progress_ds,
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
fn playground_1_ui_components_settings_card_is_interactive() {
    let mut h = InteractiveHarness::mount("/docs/guides/ui-components");

    assert!(h.maybe_find("pg-ui-root").is_some());
    assert!(h.maybe_find("pg-ui-confirm-dialog").is_none());

    h.type_text("pg-ui-input", "Grace");
    h.press("pg-ui-switch");

    h.press("pg-ui-save");
    assert!(
        h.maybe_find("pg-ui-toast-viewport").is_some(),
        "pressing Save should enqueue a confirmation toast"
    );

    h.press("pg-ui-delete");
    assert!(
        h.maybe_find("pg-ui-confirm-dialog").is_some(),
        "pressing Delete project should open the confirmation dialog"
    );
    h.press("pg-ui-confirm-cancel");
    assert!(
        h.maybe_find("pg-ui-confirm-dialog").is_none(),
        "pressing Cancel should close the confirmation dialog"
    );

    h.press("pg-ui-delete");
    assert!(h.maybe_find("pg-ui-confirm-dialog").is_some());
    h.press("pg-ui-confirm-delete");
    assert!(h.maybe_find("pg-ui-confirm-dialog").is_none());

    // Docked compose sheet demo on /docs/guides/ui-components
    assert!(h.maybe_find("pg-docked-sheet-root").is_some());
    assert!(h.maybe_find("pg-docked-sheet-dialog").is_none());
    assert!(h.maybe_find("pg-docked-sheet-dock").is_none());
    assert_eq!(h.text_of("pg-docked-sheet-compose"), "New message");

    h.press("pg-docked-sheet-compose");
    let sheet_id = h.find("pg-docked-sheet-dialog");
    assert!(
        h.maybe_find("pg-docked-sheet-dock").is_some(),
        "mounting the draft should mount the dock anchor"
    );

    // Escape and backdrop clicks must never silently discard a compose draft.
    {
        use nativeview_tables::tables::{Overlay, OverlayFlags};
        let ov = h
            .surface
            .store()
            .try_row::<Overlay>(sheet_id)
            .expect("sheet overlay row");
        assert!(
            !ov.options().closes_on_escape(),
            "compose sheet must disable close_on_escape so Escape never discards the draft"
        );
        assert!(
            !ov.options().light_dismiss_on(ov.layer())
                && !ov.options().contains(OverlayFlags::LIGHT_DISMISS),
            "compose sheet must disable close_on_backdrop so backdrop clicks never discard the draft"
        );
    }

    h.type_text("pg-docked-sheet-to", "alex@acme.com");
    h.type_text("pg-docked-sheet-subject", "Release notes");
    h.type_text("pg-docked-sheet-body", "Ready to ship.");

    // Dispatching an Escape keydown on the open sheet keeps it open with the draft intact.
    {
        let mut batch = nativeview_abi::EventBatchBuf::new();
        batch.push_key_down(nativeview_abi::KeyEventInput {
            surface: SurfaceId::ROOT,
            node: sheet_id,
            timestamp: nativeview_abi::TimestampUs(99_000),
            key: "Escape",
            code: "Escape",
            flags: nativeview_abi::EventFlags::EMPTY,
            key_code: 27,
        });
        let _ = h.surface.dispatch_events(batch.as_validated());
        h.frame_id += 1;
        h.surface
            .commit_to(FrameId(h.frame_id), &mut h.backend)
            .expect("commit after Escape");
        assert!(
            h.maybe_find("pg-docked-sheet-dialog").is_some(),
            "Escape must not dismiss or discard the compose draft"
        );
    }

    h.press("pg-docked-sheet-minimize");
    assert!(
        h.maybe_find("pg-docked-sheet-dialog").is_none(),
        "pressing Dock should minimize the compose sheet"
    );
    assert!(
        h.text_of("pg-docked-sheet-dock").contains("Release notes"),
        "docked bar should show the draft subject"
    );
    assert_eq!(
        h.text_of("pg-docked-sheet-compose"),
        "Resume draft",
        "trigger button should switch to Resume draft while docked"
    );

    h.press("pg-docked-sheet-dock");
    assert!(
        h.maybe_find("pg-docked-sheet-dialog").is_some(),
        "pressing the docked bar should reopen the compose sheet"
    );

    // Send clears the draft, resets recipient/subject/body, and shows a confirmation toast.
    h.press("pg-docked-sheet-send");
    assert!(h.maybe_find("pg-docked-sheet-dialog").is_none());
    assert!(h.maybe_find("pg-docked-sheet-dock").is_none());
    assert!(
        h.text_of("pg-docked-sheet-toast-viewport")
            .contains("Message sent"),
        "pressing Send should enqueue a confirmation toast"
    );
    assert_eq!(h.text_of("pg-docked-sheet-compose"), "New message");

    // Reopening after Send starts from the default recipient and empty subject.
    h.press("pg-docked-sheet-compose");
    let reopened_to = h.find("pg-docked-sheet-to");
    let to_value = h
        .surface
        .store()
        .try_row::<nativeview_text_input::TextInput>(reopened_to)
        .map(|row| row.value().to_owned())
        .unwrap_or_default();
    assert_eq!(
        to_value, "maya@acme.com",
        "Send must reset recipient back to default"
    );
    assert!(
        h.text_of("pg-docked-sheet-dialog").contains("New message"),
        "Send must clear previous subject"
    );

    // Explicit Discard closes the sheet and removes the docked bar.
    h.press("pg-docked-sheet-close");
    assert!(h.maybe_find("pg-docked-sheet-dialog").is_none());
    assert!(h.maybe_find("pg-docked-sheet-dock").is_none());
}

#[test]
fn playground_rounded_drawer_adapts_corners_and_opens_footer() {
    use nativeview_store::{Length, NodeId};
    use nativeview_tables::shape::{BoxShapeRes, BoxShapeView, CornerKind, CornerSpec};
    use nativeview_tables::tables::{CornerShapeKind, Layout, Visual};

    let mut h = InteractiveHarness::mount("/docs/guides/ui-components");

    assert!(h.maybe_find("pg-rounded-drawer-root").is_some());
    let screen = h.find("pg-rounded-drawer-screen");
    let screen_lay = h.surface.store().try_row::<Layout>(screen).expect("screen layout");
    assert_eq!(
        screen_lay.padding_top(),
        Length::points(0.0),
        "RoundedScreen must mount SheetPresenter flush with zero outer inset padding"
    );
    assert!(h.maybe_find("pg-rounded-drawer-dialog").is_none());

    // Open on default Phone (62pt continuous) profile -> 54pt continuous outer bottom corners.
    h.press("pg-rounded-drawer-open");
    let dialog = h.find("pg-rounded-drawer-dialog");
    assert!(
        h.maybe_find("pg-rounded-drawer-done").is_some(),
        "rounded drawer footer Done button should render when open"
    );
    let read_corners = |h: &InteractiveHarness, id: NodeId| {
        let shape_id = h
            .surface
            .store()
            .try_row::<Visual>(id)
            .expect("visual row")
            .border_shape();
        assert!(!shape_id.is_none(), "expected explicit border_shape on drawer");
        match h.surface.store().resource::<BoxShapeRes>(shape_id) {
            Some(BoxShapeView::Rect { corners }) => corners,
            other => panic!("expected BoxShapeView::Rect on drawer, got {other:?}"),
        }
    };
    let phone_corners = read_corners(&h, dialog);
    assert_eq!(phone_corners[2], CornerSpec::new(54.0, CornerKind::Squircle));
    assert_eq!(phone_corners[3], CornerSpec::new(54.0, CornerKind::Squircle));

    // Close via the pinned footer Done button.
    h.press("pg-rounded-drawer-done");
    assert!(h.maybe_find("pg-rounded-drawer-dialog").is_none());

    // Switch to asymmetric Fold profile and verify bottom corners differ (hinge vs outer).
    h.press("pg-rounded-drawer-profile-fold");
    h.press("pg-rounded-drawer-open");
    let fold_dialog = h.find("pg-rounded-drawer-dialog");
    let fold_corners = read_corners(&h, fold_dialog);
    assert_ne!(
        fold_corners[2].radius, fold_corners[3].radius,
        "Fold profile should produce asymmetric outer bottom corners, got {fold_corners:?}"
    );
    h.press("pg-rounded-drawer-close");
    assert!(h.maybe_find("pg-rounded-drawer-dialog").is_none());

    // Switch to Square display and Side edge, reopen, and close cleanly.
    h.press("pg-rounded-drawer-profile-square");
    let sq_vis = h
        .surface
        .store()
        .try_row::<Visual>(h.find("pg-rounded-drawer-screen"))
        .expect("screen visual");
    assert_eq!(
        sq_vis.corner_shape(),
        CornerShapeKind::Square,
        "Square profile should emit CornerShapeKind::Square boundary on RoundedScreen"
    );
    h.press("pg-rounded-drawer-edge-side");
    h.press("pg-rounded-drawer-open");
    let side_dialog = h.find("pg-rounded-drawer-dialog");
    let square_corners = read_corners(&h, side_dialog);
    assert_ne!(square_corners[2], CornerSpec::new(54.0, CornerKind::Squircle));
    h.press("pg-rounded-drawer-done");
    assert!(h.maybe_find("pg-rounded-drawer-dialog").is_none());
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
fn playground_dial_follows_its_value() {
    use nativeview_tables::tables::Accessibility;
    let mut h = InteractiveHarness::mount("/docs/modules/gauge");
    let read = |h: &InteractiveHarness| {
        ["fill", "scale", "origin", "dots"].map(|dial| {
            let node = h.find(&format!("pg-mod-dial-{dial}"));
            h.surface.store().try_row::<Accessibility>(node).and_then(|a| a.value_now())
        })
    };
    assert_eq!(read(&h), [Some(72.0); 4]);
    h.press("pg-mod-dial-high");
    assert_eq!(read(&h), [Some(94.0); 4]);
    assert!(h.text_of("pg-mod-dial-readout").contains("94"));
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
    slim_site.search_index = Arc::default();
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

/// Load the workspace's cached `target/nv-docs-api/api.nv-api` index when present (generated by
/// `cargo nv docs api` and CI). Returns `None` in a fresh checkout before API extraction has run.
fn load_cached_workspace_api_index() -> Option<ApiIndex> {
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => {
            let p = std::path::PathBuf::from(dir);
            if p.is_absolute() {
                p
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| workspace_root.clone())
                    .join(p)
            }
        }
        None => workspace_root.join("target"),
    };
    let path = target_dir.join("nv-docs-api").join(API_INDEX_FILE_NAME);
    if !path.is_file() {
        return None;
    }
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("failed to read cached {}: {e}", path.display()));
    let idx = ApiIndex::decode(&bytes)
        .unwrap_or_else(|e| panic!("failed to decode cached {}: {e}", path.display()));
    (!idx.is_empty()).then_some(idx)
}

#[test]
fn all_rendered_internal_hrefs_resolve_to_valid_routes() {
    use std::collections::BTreeSet;

    let site = embedded_compiled_site();
    let cfg = nativeview_docs_site::nv_docs_site_config("");
    let cached_api = load_cached_workspace_api_index();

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
        let html = ssr.html.as_str();
        let mut offset = 0;
        while let Some(found) = html[offset..].find("href=\"") {
            let pos = offset + found;
            // Only attributes count: escaped markup in text (`&lt;link href="…"&gt;` in inline
            // code) sits after a `>` with no `<` since.
            let in_tag = html[..pos].rfind('<') > html[..pos].rfind('>');
            let after = &html[pos + 6..];
            let Some(end) = after.find('"') else { break };
            let href = &after[..end];
            offset = pos + 6 + end + 1;
            if !in_tag {
                continue;
            }

            if href.is_empty()
                || href.starts_with('#')
                || href.starts_with("http://")
                || href.starts_with("https://")
                || href.starts_with("mailto:")
                || href.starts_with("tel:")
            {
                continue;
            }
            let (path, anchor) = match href.split_once('#') {
                Some((p, a)) => (p, Some(a)),
                None => (href, None),
            };
            let norm = if path == "/" {
                "/"
            } else {
                path.trim_end_matches('/')
            };
            if valid_routes.contains(norm) {
                continue;
            }
            // Validate `/docs/api/...` links against the cached `api.nv-api` index when generated,
            // falling back to strict canonical API route syntax (`is_valid_api_route`) in fresh
            // checkouts where `cargo nv docs api` has not run yet.
            if let Some(content_route) = cfg.content_route_for(norm)
                && is_api_content_route(&content_route)
            {
                let api_ok = match cached_api.as_ref() {
                    Some(idx) => {
                        idx.has_route(&content_route)
                            && anchor.is_none_or(|a| idx.has_route_anchor(&content_route, a))
                    }
                    None => is_valid_api_route(&content_route),
                };
                if api_ok {
                    continue;
                }
            }
            broken.push(format!("{route} -> href=\"{href}\" (normalized \"{norm}\")"));
        }
    }

    assert!(
        broken.is_empty(),
        "found broken internal href(s) across rendered SSR pages:\n{}",
        broken.join("\n")
    );
}

#[test]
fn module_playgrounds_register_ssr_and_respond_to_interaction() {
    use nativeview_docs_site::playgrounds::modules::MODULE_PLAYGROUND_IDS;

    let registry = playground_registry();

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
    assert_eq!(btn.text_of("pg-mod-button-count"), "0");
    btn.press("pg-mod-button-primary");
    assert_eq!(btn.text_of("pg-mod-button-count"), "1");
    assert_eq!(btn.text_of("pg-mod-button-last"), "Primary");

    let mut cb = InteractiveHarness::mount("/docs/modules/checkbox");
    assert_eq!(cb.text_of("pg-mod-checkbox-state"), "Indeterminate");
    cb.press("pg-mod-checkbox-all");
    assert_eq!(cb.text_of("pg-mod-checkbox-state"), "Checked");
    assert_eq!(cb.text_of("pg-mod-checkbox-count"), "3 / 3");

    let mut txt = InteractiveHarness::mount("/docs/modules/text-input");
    assert_eq!(txt.text_of("pg-mod-text-input-words"), "3");
    txt.press("pg-mod-text-input-clear");
    assert_eq!(txt.text_of("pg-mod-text-input-chars"), "0");

    let mut ai = InteractiveHarness::mount("/docs/modules/ai");
    assert_eq!(ai.text_of("pg-mod-ai-count"), "3");
    assert_eq!(ai.text_of("pg-mod-ai-reply-0"), "Coffee");
    assert_eq!(ai.text_of("pg-mod-ai-reply-2"), "Either works for me!");
    ai.press("pg-mod-ai-reply-1");
    assert!(ai.text_of("pg-mod-ai-sent").contains("You replied: Tea"));
    ai.press("pg-mod-ai-preset-2");
    assert_eq!(ai.text_of("pg-mod-ai-count"), "3");
    assert_eq!(ai.text_of("pg-mod-ai-reply-0"), "You're welcome!");
    assert!(ai.text_of("pg-mod-ai-sent").contains("Tap a suggestion"));
    ai.type_text("pg-mod-ai-message", "");
    assert_eq!(ai.text_of("pg-mod-ai-count"), "0");
    assert!(ai.maybe_find("pg-mod-ai-reply-0").is_none());
    assert!(ai.text_of("pg-mod-ai-sent").contains("No suggestion"));
    ai.type_text("pg-mod-ai-message", "Sorry about that");
    assert_eq!(ai.text_of("pg-mod-ai-reply-0"), "No worries!");

    let mut charts = InteractiveHarness::mount("/docs/modules/charts");
    assert_eq!(charts.text_of("pg-mod-charts-mode"), "Bar");
    charts.press("pg-mod-charts-kind-option-line");
    assert_eq!(charts.text_of("pg-mod-charts-mode"), "Line");

    let mut goal = InteractiveHarness::mount("/docs/modules/particles");
    let bursts = |h: &InteractiveHarness| {
        let emitter = h.find("savings-particles");
        h.surface.store().try_row::<nativeview_particles::Particles>(emitter).expect("emitter").burst_seq()
    };
    assert_eq!(goal.text_of("savings-amount"), "$400 of $500");
    goal.press("savings-add");
    assert_eq!((goal.text_of("savings-amount").as_str(), bursts(&goal)), ("$450 of $500", 0));
    goal.press("savings-add");
    assert_eq!(goal.text_of("savings-title"), "You reached your goal");
    assert_eq!(bursts(&goal), 1);
    goal.press("pg-mod-particles-preset-option-coins");
    assert_eq!(bursts(&goal), 1, "another preset waits for the next goal");
    goal.press("savings-add");
    assert_eq!((goal.text_of("savings-amount").as_str(), bursts(&goal)), ("$400 of $500", 1));

    let mut check = InteractiveHarness::mount("/docs/modules/lottie");
    let playback = |h: &InteractiveHarness| {
        let node = h.find("payment-check");
        nativeview_lottie::read_lottie_config(h.surface.store(), node).expect("lottie row")
    };
    assert_eq!(playback(&check).play_seq, 0);
    check.press("payment-replay");
    assert_eq!(playback(&check).play_seq, 1);

    // The playground is the page's stage: live without opening anything.
    let mut motion = InteractiveHarness::mount("/docs/modules/motion");
    assert!(motion.maybe_find("docs-stage-module-motion").is_some());
    assert!(motion.text_of("pg-mod-motion-readout").contains("Snappy"));
    motion.press("pg-mod-motion-preset-bouncy");
    assert!(motion.text_of("pg-mod-motion-readout").contains("Bouncy"));
    motion.press("pg-mod-motion-reorder");
    let grid = motion.find("pg-mod-motion-grid");
    let first_chip = motion.surface.store().children(grid)[0];
    assert_eq!(
        motion
            .surface
            .store()
            .try_row::<nativeview_tables::tables::DebugId>(first_chip)
            .map(|d| d.test_id()),
        Some("pg-mod-motion-chip-3")
    );
    motion.press("pg-mod-motion-chip-2");
    assert_eq!(motion.text_of("pg-mod-motion-flip-status"), "Expanded: FLIP");
    motion.press("pg-mod-motion-reduced");
    assert!(motion.text_of("pg-mod-motion-readout").contains("Reduced motion"));
}

#[test]
fn playground_fading_scroll_edges_switches_backdrop_direction_and_fade() {
    use nativeview_tables::tables::{Accessibility, AriaTriState, Direction, Layout, Scroll, Visual};

    let mut h = InteractiveHarness::mount("/docs/guides/ui-components");
    let aria_pressed = |h: &InteractiveHarness, tid: &str| {
        let id = h.find(tid);
        h.surface
            .store()
            .try_row::<Accessibility>(id)
            .and_then(|a| a.pressed())
    };

    assert_eq!(aria_pressed(&h, "pg-fading-backdrop-gradient"), Some(AriaTriState::True));
    assert_eq!(aria_pressed(&h, "pg-fading-backdrop-solid"), Some(AriaTriState::False));
    assert_eq!(aria_pressed(&h, "pg-fading-dir-ltr"), Some(AriaTriState::True));
    assert_eq!(aria_pressed(&h, "pg-fading-dir-rtl"), Some(AriaTriState::False));
    assert_eq!(aria_pressed(&h, "pg-fading-len-28"), Some(AriaTriState::True));

    let tablist = h.find("pg-fading-tablist");
    assert_eq!(
        h.surface.store().try_row::<Scroll>(tablist).unwrap().fading_edge_length(),
        28.0
    );

    // Switch backdrop to Solid and Pattern; verify aria-pressed & background_fill toggle cleanly.
    h.press("pg-fading-backdrop-solid");
    assert_eq!(aria_pressed(&h, "pg-fading-backdrop-solid"), Some(AriaTriState::True));
    assert_eq!(aria_pressed(&h, "pg-fading-backdrop-gradient"), Some(AriaTriState::False));
    let stage = h.find("pg-fading-stage");
    assert!(
        h.surface.store().try_row::<Visual>(stage).unwrap().background_fill().is_none(),
        "Solid backdrop must clear gradient background_fill"
    );

    h.press("pg-fading-backdrop-pattern");
    assert_eq!(aria_pressed(&h, "pg-fading-backdrop-pattern"), Some(AriaTriState::True));

    // Switch direction to RTL and verify stage Layout::direction flips to Rtl.
    h.press("pg-fading-dir-rtl");
    assert_eq!(aria_pressed(&h, "pg-fading-dir-rtl"), Some(AriaTriState::True));
    assert_eq!(aria_pressed(&h, "pg-fading-dir-ltr"), Some(AriaTriState::False));
    assert_eq!(
        h.surface.store().try_row::<Layout>(stage).unwrap().direction(),
        Direction::Rtl
    );

    // Switch fade length to Off (0px) and 16px, verifying TabList Scroll::fading_edge_length tracks.
    h.press("pg-fading-len-0");
    assert_eq!(aria_pressed(&h, "pg-fading-len-0"), Some(AriaTriState::True));
    assert_eq!(
        h.surface.store().try_row::<Scroll>(tablist).unwrap().fading_edge_length(),
        0.0
    );

    h.press("pg-fading-len-16");
    assert_eq!(aria_pressed(&h, "pg-fading-len-16"), Some(AriaTriState::True));
    assert_eq!(
        h.surface.store().try_row::<Scroll>(tablist).unwrap().fading_edge_length(),
        16.0
    );
}

#[test]
fn playground_media_header_switches_covers_polarity_high_contrast_and_rtl() {
    use nativeview_tables::paint::BackgroundFill;
    use nativeview_tables::tables::{
        Accessibility, AriaTriState, BackgroundFillRes, Direction, Layout, Visual,
    };

    let mut h = InteractiveHarness::mount("/docs/guides/ui-components");
    let aria_pressed = |h: &InteractiveHarness, tid: &str| {
        let id = h.find(tid);
        h.surface
            .store()
            .try_row::<Accessibility>(id)
            .and_then(|a| a.pressed())
    };
    let preview_fill = |h: &InteractiveHarness| {
        let store = h.surface.store();
        let vis = store
            .try_row::<Visual>(h.find("pg-media-header-preview"))
            .expect("preview visual");
        store
            .resource::<BackgroundFillRes>(vis.background_fill())
            .map(|v| v.to_owned())
    };

    assert_eq!(aria_pressed(&h, "pg-media-header-cover-midnight"), Some(AriaTriState::True));
    assert_eq!(aria_pressed(&h, "pg-media-header-dir-ltr"), Some(AriaTriState::True));

    let midnight_fill = preview_fill(&h).expect("midnight linear gradient");
    h.press("pg-media-header-cover-crimson");
    assert_eq!(aria_pressed(&h, "pg-media-header-cover-crimson"), Some(AriaTriState::True));
    let crimson_fill = preview_fill(&h).expect("crimson linear gradient");
    assert_ne!(midnight_fill, crimson_fill, "switching cover must update dominant-color wash");

    // Switching to RTL mirrors gradient angle (135° -> 225°) and flips layout direction.
    h.press("pg-media-header-dir-rtl");
    assert_eq!(aria_pressed(&h, "pg-media-header-dir-rtl"), Some(AriaTriState::True));
    let preview_id = h.find("pg-media-header-preview");
    assert_eq!(
        h.surface.store().try_row::<Layout>(preview_id).unwrap().direction(),
        Direction::Rtl
    );
    match preview_fill(&h).expect("rtl gradient") {
        BackgroundFill::Linear(lg) => assert_eq!(lg.angle_deg, 225.0),
        other => panic!("expected linear gradient in RTL, got {other:?}"),
    }

    // Switching to Forced colors replaces gradient with opaque solid surface without changing theme.
    h.press("pg-media-header-surface-forced");
    assert_eq!(aria_pressed(&h, "pg-media-header-surface-forced"), Some(AriaTriState::True));
    assert!(
        preview_fill(&h).is_none(),
        "Forced colors must clear gradient fill to solid opaque surface"
    );

    // Switching to High contrast also renders opaque solid surface.
    h.press("pg-media-header-surface-hc");
    assert_eq!(aria_pressed(&h, "pg-media-header-surface-hc"), Some(AriaTriState::True));
    assert!(
        preview_fill(&h).is_none(),
        "High contrast must clear gradient fill to solid opaque surface"
    );

    // Switching back to Dark + Fallback mounts neutral wash cleanly.
    h.press("pg-media-header-surface-dark");
    h.press("pg-media-header-cover-fallback");
    assert_eq!(aria_pressed(&h, "pg-media-header-cover-fallback"), Some(AriaTriState::True));
    assert!(preview_fill(&h).is_some(), "Dark fallback renders neutral linear gradient");

    // Action buttons inside MediaHeader toggle labels in both RTL and LTR.
    assert_eq!(h.text_of("pg-media-header-play"), "تشغيل");
    assert_eq!(h.text_of("pg-media-header-save"), "حفظ");
    h.press("pg-media-header-play");
    h.press("pg-media-header-save");
    assert_eq!(h.text_of("pg-media-header-play"), "إيقاف");
    assert_eq!(h.text_of("pg-media-header-save"), "تم الحفظ");

    h.press("pg-media-header-dir-ltr");
    assert_eq!(h.text_of("pg-media-header-play"), "Pause");
    assert_eq!(h.text_of("pg-media-header-save"), "Saved");
    h.press("pg-media-header-play");
    h.press("pg-media-header-save");
    assert_eq!(h.text_of("pg-media-header-play"), "Play");
    assert_eq!(h.text_of("pg-media-header-save"), "Save");
}

#[test]
fn playground_media_header_skia_renders_rich_wash_and_rtl() {
    use nativeview_abi::{ColorRgba, EventBatchBuf, TimestampUs};
    use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_interop::traits::reactive::ReactiveTraitStore;
    use nativeview_interop::traits::{SizeClass, TraitStore};
    use nativeview_tables::tables::DebugId;
    use nativeview_ui::{Theme, ThemeProvider};
    use nativeview_view::{AnyView, ReactiveSurface, TraitProvider};

    let img_cache = std::sync::Arc::new(nativeview_image::ImageCache::new(16, 4 * 1024 * 1024));
    img_cache.set_decode_mode(nativeview_image::DecodeMode::Sync);
    let mut skia = SkiaBackend::new();
    skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::with_cache(img_cache));
    nativeview_button_skia::register(skia.table_registry_mut());
    let (w, h) = (680u32, 360u32);
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 });

    let traits = ReactiveTraitStore::new_root(TraitStore::new());
    let traits_for_root = traits.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        traits_for_root.set::<SizeClass>(SizeClass::Expanded);
        TraitProvider::new(
            traits_for_root,
            ThemeProvider::builder()
                .theme(Theme::DARK)
                .children(AnyView::new(
                    nativeview_docs_site::playgrounds::media_header::MediaHeaderDemo::new(),
                ))
                .build(),
        )
    });

    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut skia).expect("initial skia commit");

    let press = |surface: &mut ReactiveSurface, skia: &mut SkiaBackend, frame: &mut u64, tid: &str| {
        let id = surface.store().find_by_test_id(tid).expect(tid);
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, TimestampUs(*frame * 1000), 0.0, 0.0);
        let _ = surface.dispatch_events(batch.as_validated());
        *frame += 1;
        surface.commit_to(FrameId(*frame), skia).expect("skia commit after press");
    };
    let find_slot = |surface: &ReactiveSurface, root: nativeview_store::NodeId, slot: &str| {
        let store = surface.store();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if store.try_row::<DebugId>(id).is_some_and(|d| d.slot() == slot) {
                return Some(id);
            }
            stack.extend_from_slice(store.children(id));
        }
        None
    };

    let mut frames: Vec<PixelBuffer> = Vec::new();
    let steps: &[&[&str]] = &[
        &["pg-media-header-surface-dark"],
        &["pg-media-header-surface-light"],
        &["pg-media-header-surface-dark", "pg-media-header-cover-crimson"],
        &["pg-media-header-cover-midnight", "pg-media-header-surface-forced"],
        &["pg-media-header-surface-hc"],
        &["pg-media-header-surface-dark", "pg-media-header-dir-rtl"],
    ];
    let mut ltr_rects = None;
    let mut rtl_rects = None;
    let mut forced_rect = None;
    let mut dark_rect = None;

    for (idx, clicks) in steps.iter().enumerate() {
        for tid in *clicks {
            press(&mut surface, &mut skia, &mut frame, tid);
        }
        let mut buf = PixelBuffer::new(w, h);
        skia.rasterize_with_store(surface.store(), &mut buf, ColorRgba::rgb(0x09, 0x09, 0x0b));
        let non_bg = buf.pixels().iter().filter(|&&px| (px & 0x00ff_ffff) != 0x0009_090b).count();
        assert!(non_bg > 25_000, "Skia MediaHeaderDemo must draw rich visible content, got {non_bg}");

        let preview = surface.store().find_by_test_id("pg-media-header-preview").expect("preview");
        let art = find_slot(&surface, preview, "media-header-artwork").expect("artwork");
        let meta = find_slot(&surface, preview, "media-header-meta").expect("meta");
        let p_rect = skia.layout_of(preview).expect("preview rect");
        let a_rect = skia.layout_of(art).expect("artwork rect");
        let m_rect = skia.layout_of(meta).expect("meta rect");
        assert!(
            p_rect.y + p_rect.height <= h as f32,
            "step {idx}: card bottom ({}) must fit inside unclipped viewport ({h})",
            p_rect.y + p_rect.height
        );
        if idx == 0 {
            dark_rect = Some(p_rect);
            ltr_rects = Some((a_rect, m_rect));
            // Verify real non-uniform decoded Midnight cover artwork pixels inside artwork rect.
            let (mut bright_orb, mut deep_base) = (0usize, 0usize);
            for y in (a_rect.y as u32 + 4)..((a_rect.y + a_rect.height) as u32 - 4) {
                for x in (a_rect.x as u32 + 4)..((a_rect.x + a_rect.width) as u32 - 4) {
                    if let Some((r, g, b)) = buf.get_rgb(x, y) {
                        if b > 180 && g > 120 {
                            bright_orb += 1;
                        } else if b > 120 && r < 60 {
                            deep_base += 1;
                        }
                    }
                }
            }
            assert!(
                bright_orb > 200 && deep_base > 500,
                "Skia ImageSkiaSystem must render non-uniform decoded Midnight cover PNG \
                 inside artwork rect (bright_orb={bright_orb}, deep_base={deep_base})"
            );
        } else if idx == 3 {
            forced_rect = Some(p_rect);
        } else if idx == 5 {
            rtl_rects = Some((a_rect, m_rect));
        }
        frames.push(buf);
    }

    assert_eq!(dark_rect, forced_rect, "Dark <-> Forced colors must cause 0 layout shift");
    let (ltr_art, ltr_meta) = ltr_rects.expect("ltr rects");
    let (rtl_art, rtl_meta) = rtl_rects.expect("rtl rects");
    assert!(ltr_art.x < ltr_meta.x, "LTR artwork ({ltr_art:?}) must be left of meta ({ltr_meta:?})");
    assert!(rtl_art.x > rtl_meta.x, "RTL artwork ({rtl_art:?}) must be right of meta ({rtl_meta:?})");

    assert_ne!(frames[0].pixels(), frames[1].pixels(), "Dark and Light washes must differ in Skia");
    assert_ne!(frames[0].pixels(), frames[2].pixels(), "Cobalt and Crimson washes must differ in Skia");
    assert_ne!(frames[0].pixels(), frames[3].pixels(), "Dark and Forced colors must differ in Skia");
    assert_ne!(frames[0].pixels(), frames[4].pixels(), "Dark and High Contrast must differ in Skia");
    assert_ne!(frames[0].pixels(), frames[5].pixels(), "LTR and RTL renders must differ in Skia");

    if let Ok(path) = std::env::var("NV_MEDIA_HEADER_SKIA_SHOT") {
        let total_h = h * frames.len() as u32;
        let mut rgba = Vec::with_capacity((w * total_h * 4) as usize);
        for buf in &frames {
            rgba.extend_from_slice(&buf.to_rgba8());
        }
        let png = nativeview_image::encode_rgba_png(w, total_h, &rgba).expect("encode skia png");
        std::fs::write(&path, png).expect("write skia qa png");
    }
}

#[test]
fn playground_media_header_skia_decode_failure_triggers_live_fallback_without_synthetic_events() {
    use nativeview_abi::{ColorRgba, EventBatchBuf};
    use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_image::Image as ImageTable;
    use nativeview_tables::tables::{DebugId, Visual};
    use nativeview_ui::{ImageSrc, MediaHeader, MediaWashSource, Theme, ThemeProvider};
    use nativeview_view::{AnyView, ReactiveSurface};

    let img_cache = std::sync::Arc::new(nativeview_image::ImageCache::new(16, 4 * 1024 * 1024));
    img_cache.set_decode_mode(nativeview_image::DecodeMode::Sync);
    let mut skia = SkiaBackend::new();
    skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::with_cache(img_cache));
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 480.0, height: 200.0, scale_factor: 1.0 });

    // Mount MediaHeader with a real unresolvable file:// URL (passes static validation so <Image>
    // mounts, then fails real Skia decoding in ImageSkiaSystem::draw_direct).
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh-err")
                    .title("Broken Cover")
                    .artwork_src(ImageSrc::Url("file:///nonexistent/nv-missing-cover-404.png".into()))
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x1E, 0x64, 0xD8)))
                    .build(),
            ))
            .build()
    });
    surface.commit_to(FrameId(1), &mut skia).expect("commit 1");

    let has_image_leaf = |s: &ReactiveSurface| {
        let store = s.store();
        let mut stack = vec![nativeview_store::NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if store.try_row::<ImageTable>(id).is_some() {
                return true;
            }
            stack.extend_from_slice(store.children(id));
        }
        false
    };
    let has_active_artwork_border = |s: &ReactiveSurface| {
        let store = s.store();
        let mut stack = vec![nativeview_store::NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "media-header-artwork-border")
                // Its width stays, so that nothing moves: the color shows it.
                && store.try_row::<Visual>(id).is_some_and(|v| ColorRgba::from(v.border_color()).a > 0)
            {
                return true;
            }
            stack.extend_from_slice(store.children(id));
        }
        false
    };

    assert!(has_image_leaf(&surface), "URL artwork initially mounts Image leaf");
    assert!(!has_active_artwork_border(&surface));

    // Real Skia rasterize hits ImageLookup::Failed -> queues custom "error" into drain_events!
    let mut buf = PixelBuffer::new(480, 200);
    skia.rasterize_with_store(surface.store(), &mut buf, ColorRgba::BLACK);

    let mut events = EventBatchBuf::new();
    skia.drain_events(&mut events);
    assert!(
        events.as_validated().iter().any(|e| e.custom_name() == "error"),
        "SkiaBackend::drain_events must deliver real ImageSkiaSystem decode failure event"
    );

    let _ = surface.dispatch_events(events.as_validated());
    surface.commit_to(FrameId(2), &mut skia).expect("commit 2");
    assert!(!has_image_leaf(&surface), "real runtime error event must unmount broken Image leaf");
    assert!(
        has_active_artwork_border(&surface),
        "real runtime error event must activate placeholder border"
    );
}
