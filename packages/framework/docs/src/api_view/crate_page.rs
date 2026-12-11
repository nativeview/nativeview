//! Single-crate overview page (`/api/<crate>`): crate docs, a "Start here" list of the items those
//! docs reference most, and a live filter over all items grouped by kind.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiCrate, ApiIndex, ApiScope, compile_document};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{Link as UiLink, Separator, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, Match, Node, Text, View, component};

use crate::api_view::normalize_rustdoc_markdown;
use crate::primitives::CrateDocSource;
use crate::primitives::crate_doc::{CrateItemDoc, CrateItemGroup, item_group_view, items_section};
use crate::primitives::tabs::filter_field;
use crate::render::BlocksView;
use crate::shell::Breadcrumbs;
use crate::state::use_docs_state;
use crate::tokens::{row_radius, text};

/// Most items the "Start here" section lists.
const KEY_ITEM_LIMIT: usize = 8;

/// Docs.rs-style crate overview page displaying crate-level rustdoc and grouped public items.
#[component]
pub fn ApiCrateView(index: Arc<ApiIndex>, crate_idx: usize) -> impl View {
    let state = use_docs_state();
    let krate: ApiCrate = index.crates[crate_idx].clone();

    let compiled = (!krate.docs.trim().is_empty())
        .then(|| compile_document(&krate.route(), "", &normalize_rustdoc_markdown(&krate.docs)));
    // The crate's own docs decide its entry points: the items they reference most.
    let key_items: Vec<CrateItemDoc> = compiled
        .as_ref()
        .map(|page| {
            index
                .referenced_items(&page.blocks, &ApiScope::for_crate(Some(&krate.name)))
                .into_iter()
                .map(|idx| &index.items[idx])
                .filter(|it| usize::from(it.crate_idx) == crate_idx)
                .take(KEY_ITEM_LIMIT)
                .map(|it| CrateItemDoc::new(it, &krate.name))
                .collect()
        })
        .unwrap_or_default();
    let docs_blocks = compiled
        .filter(|page| !page.blocks.is_empty())
        .map(|page| BlocksView::new(page.blocks, format!("api-crate-{}", krate.name)));
    let groups = CrateDocSource::query(&index, &krate.name)
        .map(|doc| doc.groups)
        .unwrap_or_default();
    let item_count: usize = groups.iter().map(|g| g.items.len()).sum();
    let query = LocalSignal::new(String::new());
    let sections = Match::new(
        move || query.get(),
        move |q: &String| -> AnyView {
            let needle = q.trim().to_ascii_lowercase();
            if needle.is_empty() {
                let key = (!key_items.is_empty()).then(|| {
                    items_section(state, None, "Start here", "start", key_items.clone(), 2)
                });
                let mut views: Vec<AnyView> = key.into_iter().collect();
                views.extend(groups.iter().cloned().map(|g| item_group_view(state, g, 2)));
                return AnyView::new(views);
            }
            let matches = |it: &CrateItemDoc| {
                it.name.to_ascii_lowercase().contains(&needle)
                    || it.summary.to_ascii_lowercase().contains(&needle)
            };
            let views: Vec<AnyView> = groups
                .iter()
                .filter_map(|g| {
                    let items: Vec<CrateItemDoc> =
                        g.items.iter().filter(|it| matches(it)).cloned().collect();
                    (!items.is_empty()).then(|| {
                        item_group_view(
                            state,
                            CrateItemGroup {
                                kind: g.kind,
                                items,
                            },
                            2,
                        )
                    })
                })
                .collect();
            if views.is_empty() {
                let msg = format!("No items match \u{201c}{}\u{201d}", q.trim());
                return AnyView::new(Text(msg).test_id("docs-api-filter-empty").style(move || {
                    let theme = use_theme();
                    text(theme.typography.ui.size, 400, theme.text.secondary).padding_xy(4.0, 8.0)
                }));
            }
            AnyView::new(views)
        },
    );
    let filter = filter_field(
        "docs-api-crate-filter".to_owned(),
        format!("Filter {item_count} items"),
        query,
    )
    .style(
        TypedStyle::new()
            .position_relative()
            .flex_row()
            .width_pct(100.0)
            .max_width_px(360.0),
    );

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
        .child(filter)
        .child(sections)
}
