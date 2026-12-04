//! Block-level `nativeview-mdx` AST renderer (headings, paragraphs, lists/checklists, GFM tables, blockquotes, rules).

use dioxus_core_macro::Props;
use nativeview_dioxus::prelude::*;
use nativeview_mdx::{Block, ListItem, MdxTableAlign};

use crate::render::code_block::CodeBlockView;
use crate::render::components::ComponentBlockView;
use crate::render::directives::DirectiveBlockView;
use nativeview_ui::{
    with_subtle_nav_states, Separator, Table, TableAlign as UiTableAlign, TableBody, TableCell,
    TableHead, TableHeaderCell, TableHeaderScope, TableRow,
};

use crate::render::html_data_attrs;
use crate::render::inlines::InlinesView;
use crate::state::{navigate_to_target, use_docs_state};

/// Renders an ordered list of [`Block`] AST nodes with stable scope keys.
#[component]
pub fn BlocksView(blocks: Vec<Block>, scope_prefix: String) -> Element {
    rsx! {
        view {
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(14.0),
            for (idx, block) in blocks.into_iter().enumerate() {
                BlockView {
                    key: "{scope_prefix}-blk-{idx}",
                    block: block,
                    scope_key: format!("{scope_prefix}-{idx}"),
                }
            }
        }
    }
}

#[component]
fn BlockView(block: Block, scope_key: String) -> Element {
    let state = use_docs_state();
    let theme = nativeview_ui::use_theme();

    match block {
        Block::Heading {
            level,
            id,
            content,
            text: heading_text,
            ..
        } => {
            let clamped = level.clamp(1, 6);
            let font_size: u32 = match clamped {
                1 => theme.typography.display_sm.size.round() as u32,
                2 => theme.typography.heading.size.round() as u32,
                3 => theme.typography.title.size.round() as u32,
                4 => theme.typography.docs_body.size.round() as u32,
                5 => theme.typography.body.size.round() as u32,
                _ => theme.typography.ui.size.round() as u32,
            };
            let level_str = clamped.to_string();
            let tid = format!("docs-heading-{id}");
            let top_pad = if clamped <= 2 { 10.0 } else { 4.0 };
            let is_toc_heading = clamped == 2 || clamped == 3;
            let anchor_href = format!("#{id}");
            let anchor_id = id.clone();
            let anchor_tid = format!("docs-heading-anchor-{id}");
            let heading_attrs = if is_toc_heading {
                Some(html_data_attrs(vec![(
                    "docs-heading-id".to_owned(),
                    id.clone(),
                )]))
            } else {
                None
            };
            let anchor_style = with_subtle_nav_states(
                TypedStyle::new()
                    .padding_xy(5.0, 2.0)
                    .radius(4.0)
                    .flex_shrink(0.0),
                &theme,
                false,
            );

            rsx! {
                view {
                    test_id: "{tid}",
                    accessibility_role: "heading",
                    accessibility_label: "{heading_text}",
                    "aria-level": "{level_str}",
                    "id": "{id}",
                    nv_table: heading_attrs,
                    nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(6.0).padding_y(top_pad),
                    view {
                        nv_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                        view {
                            nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0),
                            InlinesView {
                                inlines: content,
                                font_size: font_size,
                                bold: true,
                            }
                        }
                        if is_toc_heading {
                            pressable {
                                test_id: "{anchor_tid}",
                                accessibility_role: "link",
                                accessibility_label: "Link to {heading_text}",
                                nv_table: nativeview_ui::link_href_attr(anchor_href),
                                nv_style: anchor_style,
                                onpress: move |_| {
                                    navigate_to_target(state, None, Some(anchor_id.clone()));
                                },
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.body.size).font_weight(600).color(theme.text.secondary),
                                    "#"
                                }
                            }
                        }
                    }
                    if clamped == 2 {
                        Separator {}
                    }
                }
            }
        }
        Block::Paragraph { content, .. } => rsx! {
            view {
                nv_style: TypedStyle::new().width_pct(100.0).min_width_px(0.0),
                InlinesView {
                    inlines: content,
                    font_size: theme.typography.docs_body.size as u32,
                    line_height: Some(theme.typography.docs_body.line_height),
                }
            }
        },
        Block::CodeBlock(cb) => rsx! {
            CodeBlockView {
                block: cb,
                block_key: scope_key,
            }
        },
        Block::List {
            ordered,
            start,
            items,
            ..
        } => rsx! {
            ListView {
                ordered: ordered,
                start: start,
                items: items,
                scope_prefix: scope_key,
            }
        },
        Block::Table {
            alignments,
            headers,
            rows,
            ..
        } => rsx! {
            TableView {
                alignments: alignments,
                headers: headers,
                rows: rows,
                scope_key: scope_key,
            }
        },
        Block::Blockquote { blocks, .. } => rsx! {
            view {
                accessibility_role: "blockquote",
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_row()
                    .gap(12.0)
                    .padding_xy(14.0, 10.0)
                    .radius(6.0)
                    .bg(theme.surface.base)
                    .border(1.0, theme.border.default),
                view {
                    nv_style: TypedStyle::new()
                        .width_px(3.0)
                        .flex_shrink(0.0)
                        .radius(2.0)
                        .bg(theme.status.info.text),
                }
                view {
                    nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(8.0),
                    BlocksView {
                        blocks: blocks,
                        scope_prefix: format!("{scope_key}-bq"),
                    }
                }
            }
        },
        Block::ThematicBreak { .. } => rsx! {
            Separator { margin: Some(6.0) }
        },
        Block::Directive(dir) => rsx! {
            DirectiveBlockView {
                directive: dir,
                scope_key: scope_key,
            }
        },
        Block::Component(comp) => rsx! {
            ComponentBlockView {
                comp: comp,
                scope_key: scope_key,
            }
        },
    }
}

#[component]
fn ListView(ordered: bool, start: usize, items: Vec<ListItem>, scope_prefix: String) -> Element {
    let _state = use_docs_state();
    let theme = nativeview_ui::use_theme();

    rsx! {
        view {
            accessibility_role: "list",
            nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0).padding_x(4.0),
            for (idx, item) in items.into_iter().enumerate() {
                {
                    let marker = match item.checked {
                        Some(true) => "☑".to_string(),
                        Some(false) => "☐".to_string(),
                        None if ordered => format!("{}.", start + idx),
                        None => "•".to_string(),
                    };
                    let marker_color = match item.checked {
                        Some(true) => theme.status.success.text,
                        Some(false) => theme.text.secondary,
                        None => theme.status.accent.text,
                    };
                    let checked_attr = item.checked.map(|c| if c { "true" } else { "false" }.to_string());

                    rsx! {
                        view {
                            key: "{scope_prefix}-li-{idx}",
                            accessibility_role: "listitem",
                            aria_checked: checked_attr,
                            nv_style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::FlexStart)
                                .gap(10.0),
                            text {
                                nv_style: TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(600)
                                    .line_height_ratio(theme.typography.docs_body.line_height)
                                    .color(marker_color)
                                    .min_width_px(theme.scaled_control_px(18.0)),
                                "{marker}"
                            }
                            view {
                                nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(6.0),
                                BlocksView {
                                    blocks: item.blocks,
                                    scope_prefix: format!("{scope_prefix}-li-{idx}"),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TableView(
    alignments: Vec<MdxTableAlign>,
    headers: Vec<Vec<nativeview_mdx::Inline>>,
    rows: Vec<Vec<Vec<nativeview_mdx::Inline>>>,
    scope_key: String,
) -> Element {
    let _state = use_docs_state();
    let theme = nativeview_ui::use_theme();

    let cell_align = |col: usize| -> UiTableAlign {
        match alignments.get(col).copied().unwrap_or(MdxTableAlign::None) {
            MdxTableAlign::Center => UiTableAlign::Center,
            MdxTableAlign::Right => UiTableAlign::Right,
            MdxTableAlign::Left | MdxTableAlign::None => UiTableAlign::Left,
        }
    };

    let col_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let total_rows = rows.len() + usize::from(!headers.is_empty());
    let body_row_base = if headers.is_empty() { 1 } else { 2 };
    let min_table_w = if col_count >= 3 {
        (col_count as u32).saturating_mul(135).min(680)
    } else {
        0
    };
    let table_style = (min_table_w > 0).then(|| TypedStyle::new().min_width_px(min_table_w as f32));
    let font_size = theme.typography.ui.size.round() as u32;

    let head_el = (!headers.is_empty()).then(|| {
        rsx! {
            TableHead {
                TableRow {
                    row_index: Some(1),
                    for (col_idx, cell) in headers.into_iter().enumerate() {
                        TableHeaderCell {
                            key: "{scope_key}-th-{col_idx}",
                            scope: TableHeaderScope::Col,
                            align: cell_align(col_idx),
                            col_index: Some((col_idx + 1) as u32),
                            InlinesView {
                                inlines: cell,
                                font_size: font_size,
                                bold: true,
                            }
                        }
                    }
                }
            }
        }
    });
    let body_el = (!rows.is_empty()).then(|| {
        rsx! {
            TableBody {
                for (row_idx, row) in rows.into_iter().enumerate() {
                    TableRow {
                        key: "{scope_key}-tr-{row_idx}",
                        row_index: Some((row_idx + body_row_base) as u32),
                        even: Some(row_idx % 2 == 1),
                        for (col_idx, cell) in row.into_iter().enumerate() {
                            TableCell {
                                key: "{scope_key}-td-{row_idx}-{col_idx}",
                                align: Some(cell_align(col_idx)),
                                col_index: Some((col_idx + 1) as u32),
                                InlinesView {
                                    inlines: cell,
                                    font_size: font_size,
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    let sections = match (head_el, body_el) {
        (Some(h), Some(b)) => rsx! { {h} {b} },
        (Some(h), None) => h,
        (None, Some(b)) => b,
        (None, None) => rsx! {},
    };

    rsx! {
        Table {
            wrapper_test_id: Some(format!("docs-table-wrap-{scope_key}")),
            test_id: Some(format!("docs-table-{scope_key}")),
            striped: true,
            row_count: (total_rows > 0).then_some(total_rows as u32),
            col_count: (col_count > 0).then_some(col_count as u32),
            nv_style: table_style,
            {sections}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_backend_web::WebBackend;
    use nativeview_tables::tables::{DebugId, Layout};
    use nativeview_dioxus::dioxus_elements::backend::{StoreBackend, Viewport};
    use nativeview_store::{Length, NodeId};
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_web_html_web::register_web_html_systems;
    use nativeview_mdx::{CompileOptions, SiteSource, compile_site_with_validation};

    use crate::{
        DocsHostServices, DocsSiteConfig, DocsViewport, PlaygroundRegistry,
        create_docs_surface_with_viewport, default_component_registry,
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
        let (site, diags) =
            compile_site_with_validation(&src, &CompileOptions::default(), &registry);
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
            assert!(ssr.html.contains("scope=\"col\""), "expected scope=\"col\" on <th>");
            assert!(ssr.html.contains("aria-rowcount=\"3\""), "expected aria-rowcount");
            assert!(ssr.html.contains("aria-colcount=\"4\""), "expected aria-colcount");
            let html = web.render_html(surface.store());
            assert!(html.contains("role=\"columnheader\""));
            assert!(html.contains("role=\"cell\""));
        }
    }

    #[test]
    fn table_view_handles_headerless_and_jagged_rows_without_placeholders() {
        use nativeview_mdx::{Block, Inline};
        use nativeview_accessibility::TableSemantics;

        let mut src = SiteSource::new();
        src.insert("_meta.toml", "index = \"Headerless\"\n");
        src.insert("index.mdx", "---\ntitle: \"Headerless\"\n---\n");
        let registry = default_component_registry();
        let (mut site, diags) =
            compile_site_with_validation(&src, &CompileOptions::default(), &registry);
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
            Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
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
            "headerless table must contain only tbody with zero Dioxus placeholders"
        );
        let ts = store.try_row::<TableSemantics>(table_id).expect("table semantics");
        assert_eq!(ts.row_count(), 2);
        assert_eq!(ts.col_count(), 3, "col_count must scan max across all rows");
        let tbody = store.children(table_id)[0];
        let body_rows = store.children(tbody);
        assert_eq!(body_rows.len(), 2);
        assert_eq!(store.try_row::<TableSemantics>(body_rows[0]).unwrap().row_index(), 1);
        assert_eq!(store.try_row::<TableSemantics>(body_rows[1]).unwrap().row_index(), 2);
    }
}
