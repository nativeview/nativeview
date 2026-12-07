//! Single-crate overview page (`/api/<crate>`) with crate docs and items grouped by
//! [`ApiItemKind`].

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiCrate, ApiIndex, ApiItem, ApiItemKind, compile_document};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{
    Link as UiLink, Separator, link_href_modifier, use_theme, with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::api_view::{ApiKindBadge, api_kind_tone, normalize_rustdoc_markdown};
use crate::render::{BlocksView, focusable_mod, html_data_attrs};
use crate::shell::Breadcrumbs;
use crate::state::{navigate_to, use_docs_state};

/// Docs.rs-style crate overview page displaying crate-level rustdoc and grouped public items.
#[component]
pub fn ApiCrateView(index: Arc<ApiIndex>, crate_idx: usize) -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let krate: ApiCrate = index.crates[crate_idx].clone();

    let docs_blocks = if krate.docs.trim().is_empty() {
        None
    } else {
        let normalized = normalize_rustdoc_markdown(&krate.docs);
        let compiled = compile_document(&krate.route(), "", &normalized);
        (!compiled.blocks.is_empty()).then(|| {
            BlocksView::new(compiled.blocks, format!("api-crate-{}", krate.name))
        })
    };

    let docs_rs_link = krate.published.then(|| {
        let url = format!("https://docs.rs/{}", krate.name);
        UiLink::new(url)
            .test_id("docs-api-docsrs-link")
            .nv_style(move || {
                let theme = use_theme();
                Some(with_subtle_nav_states(
                    TypedStyle::new()
                        .padding_xy(9.0, 4.0)
                        .radius(6.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default),
                    &theme,
                    false,
                ))
            })
            .children(Text("docs.rs ↗").style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .font_weight(600)
                    .color(theme.text.link)
            }))
    });

    let sections: Vec<AnyView> = ApiItemKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let matching: Vec<ApiItem> = index
                .items_for_crate(crate_idx)
                .filter(|it| it.kind == kind)
                .cloned()
                .collect();
            if matching.is_empty() {
                return None;
            }
            let section_id = format!("section-{}", kind.slug());
            let rows: Vec<AnyView> = matching
                .into_iter()
                .map(|it| {
                    let target = config.docs_route_for_content(&it.route(&krate.name));
                    let href = config.resolve_href(target.as_str());
                    let display = if it.module_path.is_empty() {
                        it.display_name()
                    } else {
                        format!("{}::{}", it.module_path, it.display_name())
                    };
                    let summary = it.summary.clone();
                    AnyView::new(
                        Node::new()
                            .aria(AriaProps::new().role(AriaRole::Link).label(display.clone()))
                            .with(focusable_mod())
                            .with(link_href_modifier(href))
                            .style(move || {
                                let theme = use_theme();
                                with_subtle_nav_states(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::FlexStart)
                                        .flex_wrap(FlexWrap::Wrap)
                                        .padding_xy(10.0, 8.0)
                                        .gap(12.0)
                                        .radius(6.0),
                                    &theme,
                                    false,
                                )
                            })
                            .on_press(move |_| {
                                navigate_to(state, target.clone());
                            })
                            .child(Text(display).style(move || {
                                let theme = use_theme();
                                let (_, _, fg) = api_kind_tone(kind, &theme);
                                TypedStyle::new()
                                    .min_width_px(210.0)
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(600)
                                    .font_family(theme.typography.code.family.css())
                                    .color(fg)
                            }))
                            .child(
                                Node::new()
                                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                    .child(Text(summary).style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.ui.size)
                                            .color(theme.text.secondary)
                                            .line_height_ratio(1.45)
                                    })),
                            ),
                    )
                })
                .collect();

            Some(AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
                    .child(
                        Node::new()
                            .debug_id(section_id.clone())
                            .with(html_data_attrs(vec![(
                                "docs-heading-id".to_owned(),
                                section_id,
                            )]))
                            .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0)
                                    .padding_top(8.0),
                            )
                            .child(ApiKindBadge::new(kind))
                            .child(Text(kind.plural_label()).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.heading.size)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            })),
                    )
                    .child(Separator::new())
                    .child(
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
                            .children(rows),
                    ),
            ))
        })
        .collect();

    let version_text = format!("v{}", krate.version);
    Node::new()
        .test_id(format!("docs-api-crate-page-{}", krate.name))
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
        .child(Breadcrumbs::new())
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(10.0),
                        )
                        .child(Text(format!("Crate {}", krate.lib_name)).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.display_sm.size)
                                .font_weight(700)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.text.primary)
                        }))
                        .child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .padding_xy(7.0, 2.0)
                                        .radius(5.0)
                                        .bg(theme.surface.subtle)
                                        .border(1.0, theme.border.default)
                                })
                                .child(Text(version_text).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_family(theme.typography.code.family.css())
                                        .color(theme.text.secondary)
                                })),
                        ),
                )
                .child(docs_rs_link),
        )
        .child(Separator::new())
        .child(docs_blocks)
        .children(sections)
}
