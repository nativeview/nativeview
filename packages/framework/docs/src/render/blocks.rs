//! Block-level `nativeview-mdx` AST renderer (headings, paragraphs, lists/checklists, GFM tables,
//! blockquotes, rules).

use nativeview_abi::FlexAlign;
use nativeview_mdx::{Block, ListItem, MdxTableAlign};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_ui::{
    link_href_modifier, use_theme, with_subtle_nav_states, Separator, Table,
    TableAlign as UiTableAlign, TableBody, TableCell, TableHead, TableHeaderCell, TableHeaderScope,
    TableRow,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::render::code_block::CodeBlockView;
use crate::render::components::ComponentBlockView;
use crate::render::directives::DirectiveBlockView;
use crate::render::inlines::InlinesView;
use crate::render::{focusable_mod, html_data_attrs};
use crate::hooks::try_use_docs_state;
use crate::render::markdown::{dispatch_anchor_link, try_use_markdown_callbacks};

/// Renders an ordered list of [`Block`] AST nodes with stable scope keys.
#[component]
pub fn BlocksView(blocks: Vec<Block>, scope_prefix: String) -> impl View {
    let children: Vec<AnyView> = blocks
        .into_iter()
        .enumerate()
        .map(|(idx, block)| {
            AnyView::new(BlockView::new(block, format!("{scope_prefix}-{idx}")))
        })
        .collect();
    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(14.0))
        .children(children)
}

#[component]
fn BlockView(block: Block, scope_key: String) -> impl View {
    let state = try_use_docs_state();
    if let Some(custom) = try_use_markdown_callbacks().and_then(|c| c.render_custom_block(&block)) {
        return custom;
    }

    match block {
        Block::Heading {
            level,
            id,
            content,
            text: heading_text,
            ..
        } => {
            let clamped = level.clamp(1, 6);
            let tid = format!("docs-heading-{id}");
            let top_pad = if clamped <= 2 { 10.0 } else { 4.0 };
            let is_toc_heading = clamped == 2 || clamped == 3;
            let anchor_href = format!("#{id}");
            let anchor_id = id.clone();
            let anchor_tid = format!("docs-heading-anchor-{id}");
            let heading_attrs = is_toc_heading.then(|| {
                html_data_attrs(vec![("docs-heading-id".to_owned(), id.clone())])
            });
            let anchor_view = is_toc_heading.then(|| {
                Node::new()
                    .test_id(anchor_tid)
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Link)
                            .label(format!("Link to {heading_text}")),
                    )
                    .with(focusable_mod())
                    .with(link_href_modifier(anchor_href))
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .padding_xy(5.0, 2.0)
                                .radius(4.0)
                                .flex_shrink(0.0),
                            &theme,
                            false,
                        )
                    })
                    .on_press(move |_| {
                        dispatch_anchor_link(state, anchor_id.clone());
                    })
                    .child(Text("#").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.body.size)
                            .font_weight(600)
                            .color(theme.text.secondary)
                    }))
            });
            let sep_view = (clamped == 2).then(Separator::new);

            let layout_heading_id = is_toc_heading.then(|| id.clone());
            let mut container = Node::new()
                .test_id(tid)
                .debug_id(id)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Heading)
                        .label(heading_text)
                        .level(clamped),
                )
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(6.0)
                        .padding_y(top_pad),
                );
            if let Some(attrs) = heading_attrs {
                container = container.with(attrs);
            }
            if let Some(hid) = layout_heading_id {
                container = container.on_layout(move |cx| {
                if let Some(s) = state {
                    s.record_heading_layout(&hid, cx.event().y());
                }
                });
            }
            AnyView::new(
                container
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(6.0),
                            )
                            .child(
                                Node::new()
                                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                    .child(
                                        InlinesView::new(content)
                                            .font_size(move || {
                                                let theme = use_theme();
                                                let sz = match clamped {
                                                    1 => theme.typography.display_sm.size,
                                                    2 => theme.typography.heading.size,
                                                    3 => theme.typography.title.size,
                                                    4 => theme.typography.docs_body.size,
                                                    5 => theme.typography.body.size,
                                                    _ => theme.typography.ui.size,
                                                };
                                                sz.round() as u32
                                            })
                                            .bold(true),
                                    ),
                            )
                            .child(anchor_view),
                    )
                    .child(sep_view),
            )
        }
        Block::Paragraph { content, .. } => AnyView::new(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0))
                .child(
                    InlinesView::new(content)
                        .font_size(move || use_theme().typography.docs_body.size as u32)
                        .line_height(move || Some(use_theme().typography.docs_body.line_height)),
                ),
        ),
        Block::CodeBlock(cb) => AnyView::new(CodeBlockView::new(cb, scope_key)),
        Block::List {
            ordered,
            start,
            items,
            ..
        } => AnyView::new(ListView::new(ordered, start, items, scope_key)),
        Block::Table {
            alignments,
            headers,
            rows,
            ..
        } => AnyView::new(TableView::new(alignments, headers, rows, scope_key)),
        Block::Blockquote { blocks, .. } => AnyView::new(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Region))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_row()
                        .gap(12.0)
                        .padding_xy(14.0, 10.0)
                        .radius(6.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default)
                })
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(3.0)
                        .flex_shrink(0.0)
                        .radius(2.0)
                        .bg(theme.status.info.text)
                }))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .min_width_px(0.0)
                                .flex_col()
                                .gap(8.0),
                        )
                        .child(BlocksView::new(blocks, format!("{scope_key}-bq"))),
                ),
        ),
        Block::ThematicBreak { .. } => AnyView::new(Separator::new().margin(6.0)),
        Block::Directive(dir) => AnyView::new(DirectiveBlockView::new(dir, scope_key)),
        Block::Component(comp) => AnyView::new(ComponentBlockView::new(comp, scope_key)),
    }
}

#[component]
fn ListView(ordered: bool, start: usize, items: Vec<ListItem>, scope_prefix: String) -> impl View {
    let item_views: Vec<AnyView> = items
        .into_iter()
        .enumerate()
        .map(|(idx, item)| {
            let marker = match item.checked {
                Some(true) => "☑".to_string(),
                Some(false) => "☐".to_string(),
                None if ordered => format!("{}.", start + idx),
                None => "•".to_string(),
            };
            let checked = item.checked;
            let checked_aria = checked.map(|c| {
                if c {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }
            });
            AnyView::new(
                Node::new()
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::ListItem)
                            .checked(checked_aria),
                    )
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::FlexStart)
                            .gap(10.0),
                    )
                    .child(Text(marker).style(move || {
                        let theme = use_theme();
                        let marker_color = match checked {
                            Some(true) => theme.status.success.text,
                            Some(false) => theme.text.secondary,
                            None => theme.status.accent.text,
                        };
                        TypedStyle::new()
                            .font_size(theme.typography.body.size)
                            .font_weight(600)
                            .line_height_ratio(theme.typography.docs_body.line_height)
                            .color(marker_color)
                            .min_width_px(theme.scaled_control_px(18.0))
                    }))
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_grow(1.0)
                                    .min_width_px(0.0)
                                    .flex_col()
                                    .gap(6.0),
                            )
                            .child(BlocksView::new(
                                item.blocks,
                                format!("{scope_prefix}-li-{idx}"),
                            )),
                    ),
            )
        })
        .collect();

    Node::new()
        .aria(AriaProps::new().role(AriaRole::List))
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(8.0)
                .padding_x(4.0),
        )
        .children(item_views)
}

#[component]
fn TableView(
    alignments: Vec<MdxTableAlign>,
    headers: Vec<Vec<nativeview_mdx::Inline>>,
    rows: Vec<Vec<Vec<nativeview_mdx::Inline>>>,
    scope_key: String,
) -> impl View {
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

    let head_el = (!headers.is_empty()).then(|| {
        let th_cells: Vec<AnyView> = headers
            .into_iter()
            .enumerate()
            .map(|(col_idx, cell)| {
                AnyView::new(
                    TableHeaderCell::new()
                        .scope(TableHeaderScope::Col)
                        .align(cell_align(col_idx))
                        .col_index((col_idx + 1) as u32)
                        .children(
                            InlinesView::new(cell)
                                .font_size(move || use_theme().typography.ui.size.round() as u32)
                                .bold(true),
                        ),
                )
            })
            .collect();
        AnyView::new(
            TableHead::new().children(TableRow::new().row_index(1u32).children(th_cells)),
        )
    });

    let body_el = (!rows.is_empty()).then(|| {
        let tr_views: Vec<AnyView> = rows
            .into_iter()
            .enumerate()
            .map(|(row_idx, row)| {
                let td_cells: Vec<AnyView> = row
                    .into_iter()
                    .enumerate()
                    .map(|(col_idx, cell)| {
                        AnyView::new(
                            TableCell::new()
                                .align(cell_align(col_idx))
                                .col_index((col_idx + 1) as u32)
                                .children(InlinesView::new(cell).font_size(move || {
                                    use_theme().typography.ui.size.round() as u32
                                })),
                        )
                    })
                    .collect();
                AnyView::new(
                    TableRow::new()
                        .row_index((row_idx + body_row_base) as u32)
                        .even(row_idx % 2 == 1)
                        .children(td_cells),
                )
            })
            .collect();
        AnyView::new(TableBody::new().children(tr_views))
    });

    let sections: Vec<AnyView> = [head_el, body_el].into_iter().flatten().collect();

    Table::new()
        .wrapper_test_id(format!("docs-table-wrap-{scope_key}"))
        .test_id(format!("docs-table-{scope_key}"))
        .striped(true)
        .row_count((total_rows > 0).then_some(total_rows as u32))
        .col_count((col_count > 0).then_some(col_count as u32))
        .nv_style(table_style)
        .children(sections)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_mdx::{compile_site_with_validation, CompileOptions, SiteSource};
    use nativeview_store::{Length, NodeId};
    use nativeview_tables::tables::{DebugId, Layout};
    use nativeview_web_html_web::register_web_html_systems;

    use crate::{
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
            1
        );
        assert_eq!(
            store
                .try_row::<TableSemantics>(body_rows[1])
                .unwrap()
                .row_index(),
            2
        );
    }
}
