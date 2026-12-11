//! Single-crate overview page (`/api/<crate>`) with crate docs and items grouped by
//! [`ApiItemKind`].

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiCrate, ApiIndex, compile_document};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{Link as UiLink, Separator, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, Node, Text, View, component};

use crate::api_view::normalize_rustdoc_markdown;
use crate::primitives::crate_doc::item_group_view;
use crate::primitives::CrateDocSource;
use crate::render::BlocksView;
use crate::shell::Breadcrumbs;
use crate::tokens::row_radius;
use crate::state::use_docs_state;

/// Docs.rs-style crate overview page displaying crate-level rustdoc and grouped public items.
#[component]
pub fn ApiCrateView(index: Arc<ApiIndex>, crate_idx: usize) -> impl View {
    let state = use_docs_state();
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
                        .radius(row_radius(&theme))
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

    let sections: Vec<AnyView> = CrateDocSource::query(&index, &krate.name)
        .map(|doc| doc.groups)
        .unwrap_or_default()
        .into_iter()
        .map(|group| item_group_view(state, group, 2))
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
