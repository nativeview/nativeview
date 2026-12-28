use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_mdx::{compile_site_with_validation, CompileOptions, SiteSource};
use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{DebugId, Layout};
use nativeview_web_html_web::register_web_html_systems;

use nativeview_docs::{
    create_docs_surface_with_viewport, default_component_registry, DocsHostServices,
    DocsSiteConfig, DocsViewport, PlaygroundRegistry,
};

#[test]
fn table_view_aligns_header_and_body_columns_with_zero_base_and_min_width() {
    let mut src = SiteSource::new();
    src.insert("_meta.toml", "index = \"Benchmarks\"\n");
    src.insert(
        "index.mdx",
        r#"---
title: "Benchmarks"
description: "Table column alignment verification."
---

| Benchmark | Median | Mean | Notes |
| :--- | :---: | ---: | :--- |
| Encode 10k nodes with deeply nested flexbox children | 1.2ms | 1.3ms | X |
| A | 999.999ms | 1000.001ms | Very long explanatory benchmark note spanning multiple words |
"#,
    );
    let registry = default_component_registry();
    let (site, diags) = compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");

    for (vw, vh) in [(1280.0_f32, 800.0_f32), (390.0_f32, 844.0_f32)] {
        let services = DocsHostServices::new();
        let mut surface = create_docs_surface_with_viewport(
            SurfaceId::ROOT,
            "/",
            DocsViewport::new(vw, vh),
            DocsSiteConfig::new("Test Docs"),
            Arc::new(site.clone()),
            Arc::new(PlaygroundRegistry::new()),
            services,
        );
        // 1. Verify typed Layout word table + TaffyStoreLayout column rects in HeadlessBackend.
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: vw,
                height: vh,
                scale_factor: 1.0,
            },
        );
        surface
            .commit_to(FrameId(1), &mut headless)
            .expect("headless commit_to");

        let store = surface.store();
        let mut stack = vec![NodeId::ROOT];
        let mut table_id = None;
        while let Some(nid) = stack.pop() {
            if let Some(dbg) = store.try_row::<DebugId>(nid) {
                let tid = dbg.test_id();
                if tid.starts_with("docs-table-") && !tid.starts_with("docs-table-wrap-") {
                    table_id = Some(nid);
                    break;
                }
            }
            stack.extend_from_slice(store.children(nid));
        }
        let table_id = table_id.expect("rendered docs-table node");

        let sections = store.children(table_id);
        assert_eq!(sections.len(), 2, "expected thead + tbody sections");
        let rows: Vec<NodeId> = sections
            .iter()
            .flat_map(|&sec_id| store.children(sec_id).iter().copied())
            .collect();
        assert_eq!(rows.len(), 3, "expected 1 header row + 2 body rows");

        let header_cells = store.children(rows[0]);
        assert_eq!(header_cells.len(), 4);

        for &row_id in &rows {
            let cells = store.children(row_id);
            assert_eq!(cells.len(), 4);
            for (col_idx, &cell_id) in cells.iter().enumerate() {
                let layout = store.try_row::<Layout>(cell_id).expect("cell layout");
                assert_eq!(layout.flex_grow(), 1.0);
                assert_eq!(layout.flex_shrink(), 1.0);
                assert_eq!(layout.width(), Length::AUTO);
                assert_eq!(layout.flex_basis(), Length::points(0.0));
                assert_eq!(layout.min_width(), Length::points(0.0));

                let header_rect = headless
                    .layout_of(header_cells[col_idx])
                    .expect("header rect");
                let cell_rect = headless.layout_of(cell_id).expect("cell rect");
                assert!(
                    (header_rect.x - cell_rect.x).abs() < 0.01,
                    "viewport {vw}x{vh} col {col_idx} x mismatch: header={} body={}",
                    header_rect.x,
                    cell_rect.x
                );
                assert!(
                    (header_rect.width - cell_rect.width).abs() < 0.01,
                    "viewport {vw}x{vh} col {col_idx} width mismatch: header={} body={}",
                    header_rect.width,
                    cell_rect.width
                );
            }
        }

        // 2. Verify WebBackend + nativeview-web-html-web emits semantic table tags, overflow-x wrapper, and cell wrapping.
        let mut web = WebBackend::new();
        register_web_html_systems(web.table_registry_mut());
        nativeview_accessibility_web::install_accessibility_web(&mut web);
        web.commit(surface.store(), surface.last_changes())
            .expect("web commit");
        let ssr = web.render_ssr(surface.store());
        assert!(
            !ssr.style_css.contains("width:0px;"),
            "Web docs table CSS must never emit width:0px:\n{}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("overflow-wrap:break-word;"),
            "expected overflow-wrap:break-word in SSR CSS:\n{}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("overflow-x:auto;"),
            "expected overflow-x:auto wrapper in SSR CSS:\n{}",
            ssr.style_css
        );
        assert!(ssr.html.contains("<table "), "expected semantic <table>");
        assert!(ssr.html.contains("<thead "), "expected semantic <thead>");
        assert!(ssr.html.contains("<tbody "), "expected semantic <tbody>");
        assert!(ssr.html.contains("<tr "), "expected semantic <tr>");
        assert!(ssr.html.contains("<th "), "expected semantic <th>");
        assert!(ssr.html.contains("<td "), "expected semantic <td>");
        assert!(
            ssr.html.contains("scope=\"col\""),
            "expected scope=\"col\" on <th>"
        );
        assert!(
            ssr.html.contains("aria-rowcount=\"3\""),
            "expected aria-rowcount"
        );
        assert!(
            ssr.html.contains("aria-colcount=\"4\""),
            "expected aria-colcount"
        );
        let html = web.render_html(surface.store());
        assert!(html.contains("role=\"columnheader\""));
        assert!(html.contains("role=\"cell\""));
    }
}

#[test]
fn table_view_handles_headerless_and_jagged_rows_without_placeholders() {
    use nativeview_accessibility::TableSemantics;
    use nativeview_mdx::{Block, Inline};

    let mut src = SiteSource::new();
    src.insert("_meta.toml", "index = \"Headerless\"\n");
    src.insert("index.mdx", "---\ntitle: \"Headerless\"\n---\n");
    let registry = default_component_registry();
    let (mut site, diags) = compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
    site.pages[0].blocks.push(Block::Table {
        alignments: vec![],
        headers: vec![],
        rows: vec![
            vec![vec![Inline::Text("A".into())]],
            vec![
                vec![Inline::Text("B1".into())],
                vec![Inline::Text("B2".into())],
                vec![Inline::Text("B3".into())],
            ],
        ],
        line: 1,
    });

    let mut surface = create_docs_surface_with_viewport(
        SurfaceId::ROOT,
        "/",
        DocsViewport::new(800.0, 600.0),
        DocsSiteConfig::new("Test Docs"),
        Arc::new(site),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
    );
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let store = surface.store();
    let mut stack = vec![NodeId::ROOT];
    let mut table_id = None;
    while let Some(nid) = stack.pop() {
        if let Some(dbg) = store.try_row::<DebugId>(nid) {
            let tid = dbg.test_id();
            if tid.starts_with("docs-table-") && !tid.starts_with("docs-table-wrap-") {
                table_id = Some(nid);
                break;
            }
        }
        stack.extend_from_slice(store.children(nid));
    }
    let table_id = table_id.expect("rendered docs-table node");
    assert_eq!(
        store.children(table_id).len(),
        1,
        "headerless table must contain only tbody with zero placeholder nodes"
    );
    let ts = store
        .try_row::<TableSemantics>(table_id)
        .expect("table semantics");
    assert_eq!(ts.row_count(), 2);
    assert_eq!(ts.col_count(), 3, "col_count must scan max across all rows");
    let tbody = store.children(table_id)[0];
    let body_rows = store.children(tbody);
    assert_eq!(body_rows.len(), 2);
    assert_eq!(
        store
            .try_row::<TableSemantics>(body_rows[0])
            .unwrap()
            .row_index(),
        nativeview_accessibility::AriaTableIndex(1)
    );
    assert_eq!(
        store
            .try_row::<TableSemantics>(body_rows[1])
            .unwrap()
            .row_index(),
        nativeview_accessibility::AriaTableIndex(2)
    );
}
