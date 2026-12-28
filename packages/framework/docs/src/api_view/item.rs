//! Individual Stripe-style hairline Rust item view (`/api/<crate>/<kind>.<Item>`) with signature
//! block, `[source]` GitHub link, rendered rustdoc markdown, borderless hairline Fields/Variants/
//! Methods sections, and a default-collapsed `Host Internals` section for low-level client ops.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{
    ApiIndex, ApiItem, ApiLanguage, ApiMember, ApiMemberExample, ApiMemberKind,
    member_prose_for_display,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{Link as UiLink, link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::api_view::code_links::repo_url;
use crate::api_view::internals::{host_internals_disclosure, is_host_internal_method};
use crate::api_view::unavailable::ApiLanguagePill;
use crate::api_view::{
    ApiKindBadge, ApiSignatureView,
};
use crate::render::{BlocksView, focusable_mod, html_data_attrs_with};
use crate::shell::Breadcrumbs;
use crate::state::{DocsLanguage, navigate_to_target, use_docs_state};
use crate::tokens::{row_radius, text};

const MEMBER_KIND_ORDER: [ApiMemberKind; 5] = [
    ApiMemberKind::Field,
    ApiMemberKind::Variant,
    ApiMemberKind::Method,
    ApiMemberKind::AssocType,
    ApiMemberKind::AssocConst,
];

/// Full API page for a single public [`ApiItem`].
#[component]
pub fn ApiItemView(
    index: Arc<ApiIndex>,
    crate_idx: usize,
    item: ApiItem,
    language: DocsLanguage,
) -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let krate = index.crates[crate_idx].clone();
    let api_lang = language;
    let is_rust = api_lang == ApiLanguage::Rust;

    let source_link = config
        .github_repo_url
        .as_deref()
        .and_then(|repo| repo_url(repo, &item.source_file, item.source_line))
        .map(|url| {
            UiLink::new(url)
                .test_id("docs-api-source-link")
                .nv_style(move || {
                    let theme = use_theme();
                    Some(with_subtle_nav_states(
                        TypedStyle::new()
                            .padding_xy(8.0, 4.0)
                            .radius(row_radius(&theme))
                            .bg(theme.surface.subtle)
                            .border(1.0, theme.border.default),
                        &theme,
                        false,
                    ))
                })
                .children(Text("[source] ↗").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .font_weight(600)
                        .font_family(theme.typography.code.family.css())
                        .color(theme.text.secondary)
                }))
        });

    let docs_rs_link = (is_rust && krate.published).then(|| {
        let url = format!(
            "https://docs.rs/{}/{}/{}/{}.{}.html",
            krate.name,
            krate.version,
            krate.lib_name,
            item.kind.slug(),
            item.name
        );
        UiLink::new(url)
            .test_id("docs-api-item-docsrs-link")
            .nv_style(move || {
                let theme = use_theme();
                Some(with_subtle_nav_states(
                    TypedStyle::new()
                        .padding_xy(8.0, 4.0)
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

    let item_docs = (!item.docs.trim().is_empty()).then(|| {
        let route = item.route(&krate.name);
        let compiled = index.compile_docs(&route, &item.docs);
        BlocksView::new(compiled.blocks, format!("api-item-{}", item.name))
    });

    let item_route = item.route(&krate.name);
    let member_sections: Vec<AnyView> = MEMBER_KIND_ORDER
        .into_iter()
        .filter_map(|kind| member_section(&item.name, kind, &item.members, &item_route, api_lang))
        .collect();

    let display_path = item.display_path(&krate.lib_name);
    let item_title = item.display_name();
    let show_subtitle = display_path != item_title;
    let subtitle = show_subtitle.then(|| {
        Text(display_path).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.label.size)
                .font_family(theme.typography.code.family.css())
                .color(theme.text.secondary)
        })
    });
    let tid = format!("docs-api-item-{}-{}", item.kind.slug(), item.name);

    Node::new()
        .test_id(tid)
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(16.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(Breadcrumbs::new())
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(source_link)
                        .child(docs_rs_link),
                ),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(10.0),
                        )
                        .child(ApiKindBadge::new(item.kind).language(api_lang))
                        .child(
                            Text(item_title)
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
                        .child(ApiLanguagePill::new(language)),
                )
                .child(subtitle),
        )
        .child(ApiSignatureView::new(item.signature).language(api_lang))
        .child(item_docs)
        .children(member_sections)
}

/// One borderless Stripe-style hairline member section (`Fields`, `Variants`, `Methods`, …);
/// low-level `Direct*Client` host-ops methods are tucked into a default-collapsed `Host Internals`
/// disclosure below the primary methods.
fn member_section(
    owner_name: &str,
    kind: ApiMemberKind,
    members: &[ApiMember],
    item_route: &str,
    language: ApiLanguage,
) -> Option<AnyView> {
    let mut primary = Vec::new();
    let mut internal = Vec::new();
    for m in members.iter().filter(|m| m.kind == kind) {
        if kind == ApiMemberKind::Method && is_host_internal_method(owner_name, &m.name) {
            internal.push(m.clone());
        } else {
            primary.push(m.clone());
        }
    }
    if primary.is_empty() && internal.is_empty() {
        return None;
    }

    let section_id = format!("section-{}", kind.anchor_prefix());
    let primary_count = primary.len();
    let primary_rows: Vec<AnyView> = primary
        .into_iter()
        .enumerate()
        .map(|(n, m)| AnyView::new(ApiMemberRow::new(m, item_route.to_owned(), n > 0, language)))
        .collect();

    let internals_disclosure = (!internal.is_empty()).then(|| {
        let count = internal.len();
        let route_owned = item_route.to_owned();
        host_internals_disclosure(
            "docs-api-item-host-internals",
            count,
            Some("Low-level host ops bindings for custom host embedders"),
            false,
            move || {
                let rows: Vec<AnyView> = internal
                    .iter()
                    .enumerate()
                    .map(|(n, m)| {
                        AnyView::new(ApiMemberRow::new(
                            m.clone(),
                            route_owned.clone(),
                            n > 0,
                            language,
                        ))
                    })
                    .collect();
                AnyView::new(
                    Node::new()
                        .style(TypedStyle::new().width_pct(100.0).flex_col())
                        .children(rows),
                )
            },
        )
    });

    Some(AnyView::new(
        Node::new()
            .test_id(format!("docs-api-members-{}", kind.anchor_prefix()))
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0))
            .child(
                Node::new()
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
                            .padding_top(16.0)
                            .padding_bottom(10.0),
                    )
                    .child(Text(kind.section_title()).style(move || {
                        let theme = use_theme();
                        text(theme.typography.heading.size, 700, theme.text.primary)
                    }))
                    .child(Text(primary_count.to_string()).style(move || {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 500, theme.text.tertiary)
                    })),
            )
            .child(Node::new().style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(1.0)
                    .bg(theme.border.default)
            }))
            .child(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col())
                    .children(primary_rows),
            )
            .child(internals_disclosure),
    ))
}

/// Stripe-style borderless hairline member row: bold monospace name + muted clickable signature +
/// quiet `#` permalink, with generous developer prose tucked directly underneath.
#[component]
fn ApiMemberRow(
    member: ApiMember,
    item_route: String,
    divided: bool,
    language: ApiLanguage,
) -> impl View {
    let state = use_docs_state();
    let anchor_id = member.anchor_id();
    let anchor_for_press = anchor_id.clone();

    let prose_source = member_prose_for_display(&member.docs, !member.examples.is_empty());
    let docs = (!prose_source.trim().is_empty()).then(|| {
        let compiled =
            state.with_untracked(|s| s.api_index.compile_docs(&item_route, prose_source.as_ref()));
        Node::new()
            .test_id("docs-api-member-docs")
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .padding_top(2.0),
            )
            .child(BlocksView::new(
                compiled.blocks,
                format!("api-member-{anchor_id}"),
            ))
    });
    let examples_view = (!member.examples.is_empty()).then(|| {
        member_examples_view(&member.name, &member.examples, language)
    });

    let head: AnyView = match member.declaration_after_name(language) {
        Some(rest) => member_head_view(member.name.clone(), rest.to_owned(), language),
        None => AnyView::new(
            ApiSignatureView::new(member.declaration(language).to_owned())
                .language(language)
                .compact(true)
                .boxed(false)
                .muted(true),
        ),
    };

    let permalink = Node::new()
        .test_id("docs-api-member-permalink")
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(format!("Link to {}", member.name)),
        )
        .with(focusable_mod())
        .with(link_href_modifier(format!("#{anchor_id}")))
        .style(move || {
            let theme = use_theme();
            with_subtle_nav_states(
                TypedStyle::new()
                    .padding_xy(5.0, 1.0)
                    .radius(4.0)
                    .flex_shrink(0.0),
                &theme,
                false,
            )
        })
        .on_press(move |_| navigate_to_target(state, None, Some(anchor_for_press.clone())))
        .child(Text("#").style(move || {
            let theme = use_theme();
            text(theme.typography.label.size, 600, theme.text.tertiary)
        }));

    let divider = divided.then(|| {
        Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(1.0)
                .bg(theme.border.default)
        })
    });

    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col())
        .child(divider)
        .child(
            Node::new()
                .test_id(format!("docs-api-member-{}", member.name))
                .debug_id(anchor_id.clone())
                .with(html_data_attrs_with(move || {
                    vec![("docs-heading-id".to_owned(), anchor_id)]
                }))
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(8.0)
                        .padding_y(16.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::FlexStart)
                                .gap(10.0),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                .child(head),
                        )
                        .child(permalink),
                )
                .child(docs)
                .child(examples_view),
        )
}

fn member_examples_view(
    member_name: &str,
    examples: &[ApiMemberExample],
    default_lang: ApiLanguage,
) -> Node {
    let cards: Vec<AnyView> = examples
        .iter()
        .enumerate()
        .map(|(idx, ex)| {
            let ex_lang = ex
                .language
                .as_deref()
                .and_then(ApiLanguage::parse)
                .unwrap_or(default_lang);
            let caption = ex.label.clone().map(|label| {
                Text(label).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.secondary)
                })
            });
            let body: AnyView = if ex.language.is_some() || ex.code.contains('\n') {
                AnyView::new(
                    ApiSignatureView::new(ex.code.clone())
                        .language(ex_lang)
                        .compact(true)
                        .boxed(true),
                )
            } else {
                AnyView::new(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(8.0, 4.0)
                                .radius(row_radius(&theme))
                                .bg(theme.surface.sunken)
                                .border(1.0, theme.border.subtle)
                        })
                        .child(Text(ex.code.clone()).style(move || {
                            let theme = use_theme();
                            text(theme.typography.label.size, 500, theme.text.primary)
                                .font_family(theme.typography.code.family.css())
                        })),
                )
            };
            AnyView::new(
                Node::new()
                    .test_id(format!("docs-api-member-example-{member_name}-{idx}"))
                    .style(TypedStyle::new().flex_col().gap(4.0).min_width_px(0.0))
                    .child(caption)
                    .child(body),
            )
        })
        .collect();

    Node::new()
        .test_id(format!("docs-api-member-examples-{member_name}"))
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0).padding_top(4.0))
        .child(Text("Examples").style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 600, theme.text.tertiary)
        }))
        .children(cards)
}

fn member_head_view(name: String, rest: String, language: ApiLanguage) -> AnyView {
    AnyView::new(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Baseline)
                    .gap(4.0)
                    .min_width_px(0.0),
            )
            .child(Text(name).style(move || {
                let theme = use_theme();
                text(theme.typography.ui.size, 700, theme.text.primary)
                    .font_family(theme.typography.code.family.css())
            }))
            .child((!rest.trim().is_empty()).then(|| {
                Node::new()
                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                    .child(
                        ApiSignatureView::new(rest)
                            .language(language)
                            .compact(true)
                            .boxed(false)
                            .muted(true),
                    )
            })),
    )
}
