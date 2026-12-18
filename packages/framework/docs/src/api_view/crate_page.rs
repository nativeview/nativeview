//! Single-crate Stripe-style hairline overview page (`/api/<crate>`): crate docs, a "Start here"
//! list, live filter over all items, primary item groups separated by 1px hairlines, and a
//! default-collapsed `Host Internals` disclosure for low-level wire/host plumbing.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiCrate, ApiIndex, ApiItemKind, ApiLanguage};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, WhiteSpace};
use nativeview_ui::{Link as UiLink, Separator, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::api_view::internals::{host_internals_disclosure, is_host_internal_item};
use crate::api_view::unavailable::{ApiLanguagePill, ApiUnavailableCard};
use crate::api_view::{ApiKindBadge, api_kind_tone};
use crate::primitives::CrateDocSource;
use crate::primitives::rustdoc::{
    CrateItemDoc, CrateItemGroup, compiled_crate_docs, crate_key_items,
};
use crate::primitives::platform_showcase::PlatformShowcase;
use crate::primitives::search_field::SearchField;
use crate::primitives::zoom::DocsLinkExt;
use crate::render::{BlocksView, html_data_attrs_with};
use crate::route::DocsRoute;
use crate::shell::Breadcrumbs;
use crate::state::{DocsLanguage, DocsState, use_docs_state};
use crate::tokens::{row_radius, text};

/// Docs.rs-style crate overview page displaying crate-level docs and grouped public items
/// in the reader's active [`DocsLanguage`], or a clear unavailable state when the crate has
/// no bindings in that language.
#[component]
pub fn ApiCrateView(
    index: Arc<ApiIndex>,
    crate_idx: usize,
    language: DocsLanguage,
) -> impl View {
    let state = use_docs_state();
    let krate: ApiCrate = index.crates[crate_idx].clone();
    let api_lang = language.to_api();
    let is_rust = api_lang == ApiLanguage::Rust;

    let all_groups = CrateDocSource::query_in(&index, &krate.name, api_lang)
        .map(|doc| doc.groups)
        .unwrap_or_default();
    let item_count: usize = all_groups.iter().map(|g| g.items.len()).sum();

    let version_text = format!("v{}", krate.version);
    let heading_title = if is_rust {
        format!("Crate {}", krate.lib_name)
    } else {
        krate.name.clone()
    };

    let docs_rs_link = (is_rust && krate.published).then(|| {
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

    let header = Node::new()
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
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0),
                )
                .child(
                    Text(heading_title)
                        .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.display_sm.size)
                                .font_weight(700)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.text.primary)
                        }),
                )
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
                )
                .child(ApiLanguagePill::new(language)),
        )
        .child(docs_rs_link);

    if item_count == 0 {
        let available = index.crate_languages(crate_idx);
        let lang_label = language.label();
        return AnyView::new(
            Node::new()
                .test_id(format!("docs-api-crate-page-{}", krate.name))
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
                .child(Breadcrumbs::new())
                .child(header)
                .child(Separator::new())
                .child(
                    ApiUnavailableCard::new(
                        "docs-api-crate-unavailable".to_owned(),
                        format!("{} is not available in {lang_label}", krate.name),
                        format!(
                            "`{}` has no {lang_label} API bindings in the current index.",
                            krate.name
                        ),
                        available,
                    )
                    .back_route(Some("/api".to_owned())),
                ),
        );
    }

    let key_items: Vec<CrateItemDoc> = if is_rust {
        crate_key_items(&index, crate_idx)
            .into_iter()
            .map(|idx| CrateItemDoc::new(&index.items[idx], &krate.name))
            .filter(|it| !is_host_internal_item(&it.name))
            .collect()
    } else {
        Vec::new()
    };
    let docs_blocks = if is_rust {
        compiled_crate_docs(&krate)
            .filter(|page| !page.blocks.is_empty())
            .map(|page| AnyView::new(BlocksView::new(page.blocks.clone(), format!("api-crate-{}", krate.name))))
    } else if !krate.summary.is_empty() {
        let summary = krate.summary.clone();
        Some(AnyView::new(Text(summary).style(move || {
            let theme = use_theme();
            text(theme.typography.docs_body.size, 400, theme.text.secondary).line_height_ratio(1.6)
        })))
    } else {
        None
    };

    let mut primary_groups: Vec<CrateItemGroup> = Vec::new();
    let mut internal_items: Vec<CrateItemDoc> = Vec::new();
    for g in &all_groups {
        let mut prim = Vec::new();
        for it in &g.items {
            if is_host_internal_item(&it.name) {
                internal_items.push(it.clone());
            } else {
                prim.push(it.clone());
            }
        }
        if !prim.is_empty() {
            primary_groups.push(CrateItemGroup {
                kind: g.kind,
                items: prim,
            });
        }
    }
    internal_items.sort_by(|a, b| a.name.cmp(&b.name));

    let query = LocalSignal::new(String::new());
    let sections = Match::new(
        move || query.get(),
        move |q: &String| -> AnyView {
            let needle = q.trim();
            if needle.is_empty() {
                let mut views: Vec<AnyView> = Vec::new();
                if !key_items.is_empty() {
                    views.push(hairline_items_section(
                        state,
                        None,
                        api_lang,
                        "Start here",
                        "start",
                        key_items.clone(),
                        false,
                    ));
                }
                views.extend(primary_groups.iter().cloned().map(|g| {
                    hairline_items_section(
                        state,
                        Some(g.kind),
                        api_lang,
                        g.kind.plural_label_in(api_lang),
                        g.kind.slug(),
                        g.items,
                        false,
                    )
                }));
                if !internal_items.is_empty() {
                    let internals = internal_items.clone();
                    let count = internals.len();
                    views.push(host_internals_disclosure(
                        "docs-api-crate-host-internals",
                        count,
                        Some("Low-level wire codecs, schema hashes, and host-ops registration"),
                        false,
                        move || hairline_rows(state, internals.clone(), api_lang, true),
                    ));
                }
                return AnyView::new(views);
            }
            let matches = |it: &CrateItemDoc| {
                nativeview_abi::contains_ignore_ascii_case(&it.name, needle)
                    || nativeview_abi::contains_ignore_ascii_case(&it.summary, needle)
            };
            let views: Vec<AnyView> = all_groups
                .iter()
                .filter_map(|g| {
                    let items: Vec<CrateItemDoc> =
                        g.items.iter().filter(|it| matches(it)).cloned().collect();
                    (!items.is_empty()).then(|| {
                        hairline_items_section(
                            state,
                            Some(g.kind),
                            api_lang,
                            g.kind.plural_label_in(api_lang),
                            g.kind.slug(),
                            items,
                            false,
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

    let filter = SearchField::new(
        "docs-api-crate-filter",
        format!("Filter {item_count} items"),
        34.0,
        move || query.get(),
        move |v| query.set(v),
    )
    .build()
    .style(
        TypedStyle::new()
            .position_relative()
            .flex_row()
            .width_pct(100.0)
            .max_width_px(360.0),
    );

    let showcase_view = krate
        .name
        .strip_prefix("nativeview-")
        .filter(|demo_id| state.demo_manifest().has_captures(demo_id))
        .map(|demo_id| {
            PlatformShowcase::new(demo_id.to_owned())
                .title(Some(format!("{} across platforms", krate.name)))
        });

    AnyView::new(
        Node::new()
            .test_id(format!("docs-api-crate-page-{}", krate.name))
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
            .child(Breadcrumbs::new())
            .child(header)
            .child(Separator::new())
            .child(docs_blocks)
            .child(showcase_view)
            .child(filter)
            .child(sections),
    )
}

/// Borderless Stripe-style hairline item section on a crate overview page.
fn hairline_items_section(
    state: DocsState,
    badge: Option<ApiItemKind>,
    language: ApiLanguage,
    title: &'static str,
    anchor: &str,
    items: Vec<CrateItemDoc>,
    show_item_badge: bool,
) -> AnyView {
    let count = items.len();
    let section_id = format!("section-{anchor}");
    let heading = Node::new()
        .debug_id(section_id.clone())
        .with(html_data_attrs_with(move || {
            vec![("docs-heading-id".to_owned(), section_id)]
        }))
        .aria(AriaProps::new().role(AriaRole::Heading).level(2))
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .padding_top(14.0)
                .padding_bottom(10.0),
        )
        .child(badge.map(|k| ApiKindBadge::new(k).language(language)))
        .child(Text(title).style(move || {
            let theme = use_theme();
            text(theme.typography.heading.size, 700, theme.text.primary)
        }))
        .child(Text(count.to_string()).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 500, theme.text.tertiary)
        }));

    let rule = Node::new().style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(1.0)
            .bg(theme.border.default)
    });

    AnyView::new(
        Node::new()
            .test_id(format!("docs-api-section-{anchor}"))
            .style(TypedStyle::new().width_pct(100.0).flex_col())
            .child(heading)
            .child(rule)
            .child(hairline_rows(state, items, language, show_item_badge)),
    )
}

fn hairline_rows(
    state: DocsState,
    items: Vec<CrateItemDoc>,
    language: ApiLanguage,
    show_item_badge: bool,
) -> AnyView {
    let rows: Vec<AnyView> = items
        .into_iter()
        .enumerate()
        .map(|(n, it)| hairline_item_row(state, it, language, n > 0, show_item_badge))
        .collect();
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col())
            .children(rows),
    )
}

fn hairline_item_row(
    state: DocsState,
    item: CrateItemDoc,
    language: ApiLanguage,
    divided: bool,
    show_item_badge: bool,
) -> AnyView {
    let target: DocsRoute = state.with_untracked(|s| s.config.docs_route_for_content(&item.route));
    let kind = item.kind;
    let divider = divided.then(|| {
        Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(1.0)
                .bg(theme.border.default)
        })
    });
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col())
            .child(divider)
            .child(
                Node::new()
                    .docs_link(target, &item.name)
                    .style(move || {
                        let theme = use_theme();
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::FlexStart)
                                .flex_wrap(FlexWrap::Wrap)
                                .padding_xy(6.0, 12.0)
                                .gap(12.0)
                                .radius(row_radius(&theme)),
                            &theme,
                            false,
                        )
                    })
                    .child(show_item_badge.then(|| ApiKindBadge::new(kind).language(language)))
                    .child(Text(item.name).style(move || {
                        let theme = use_theme();
                        let (_, _, fg) = api_kind_tone(kind, &theme);
                        text(theme.typography.ui.size, 600, fg)
                            .min_width_px(210.0)
                            .white_space(WhiteSpace::NoWrap)
                            .font_family(theme.typography.code.family.css())
                    }))
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                            .child(Text(item.summary).style(move || {
                                let theme = use_theme();
                                text(theme.typography.ui.size, 400, theme.text.secondary)
                                    .line_height_ratio(1.5)
                            })),
                    ),
            ),
    )
}
