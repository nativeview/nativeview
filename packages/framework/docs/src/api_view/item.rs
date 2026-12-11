//! Individual docs.rs-style Rust item view (`/api/<crate>/<kind>.<Item>`) with signature card,
//! `[source]` GitHub link, rendered rustdoc markdown, and anchored Fields/Variants/Methods sections.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiIndex, ApiItem, ApiMember, ApiMemberKind, compile_document};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{Link as UiLink, Separator, link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::api_view::{ApiKindBadge, ApiSignatureView, normalize_rustdoc_markdown};
use crate::render::{BlocksView, focusable_mod, html_data_attrs};
use crate::tokens::row_radius;
use crate::shell::Breadcrumbs;
use crate::state::{navigate_to_target, use_docs_state};

const MEMBER_KIND_ORDER: [ApiMemberKind; 5] = [
    ApiMemberKind::Field,
    ApiMemberKind::Variant,
    ApiMemberKind::Method,
    ApiMemberKind::AssocType,
    ApiMemberKind::AssocConst,
];

/// Full docs.rs-style page for a single public [`ApiItem`].
#[component]
pub fn ApiItemView(index: Arc<ApiIndex>, crate_idx: usize, item: ApiItem) -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let krate = index.crates[crate_idx].clone();

    let source_link = (!item.source_file.is_empty())
        .then(|| {
            config.github_repo_url.as_deref().map(|repo| {
                let base = repo.trim_end_matches('/');
                if item.source_line > 0 {
                    format!("{base}/blob/main/{}#L{}", item.source_file, item.source_line)
                } else {
                    format!("{base}/blob/main/{}", item.source_file)
                }
            })
        })
        .flatten()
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

    let docs_rs_link = krate.published.then(|| {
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
        let normalized = normalize_rustdoc_markdown(&item.docs);
        let compiled = compile_document(&item.route(&krate.name), "", &normalized);
        BlocksView::new(compiled.blocks, format!("api-item-{}", item.name))
    });

    let member_sections: Vec<AnyView> = MEMBER_KIND_ORDER
        .into_iter()
        .filter_map(|mkind| {
            let matching: Vec<ApiMember> = item
                .members
                .iter()
                .filter(|m| m.kind == mkind)
                .cloned()
                .collect();
            if matching.is_empty() {
                return None;
            }
            let section_id = format!("section-{}", mkind.anchor_prefix());
            let member_views: Vec<AnyView> = matching
                .into_iter()
                .map(|member| AnyView::new(ApiMemberRow::new(member, item.route(&krate.name))))
                .collect();

            Some(AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0))
                    .child(
                        Node::new()
                            .debug_id(section_id.clone())
                            .with(html_data_attrs(vec![(
                                "docs-heading-id".to_owned(),
                                section_id,
                            )]))
                            .aria(AriaProps::new().role(AriaRole::Heading).level(2))
                            .style(TypedStyle::new().width_pct(100.0).padding_top(10.0))
                            .child(Text(mkind.section_title()).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.heading.size)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            })),
                    )
                    .child(Separator::new())
                    .children(member_views),
            ))
        })
        .collect();

    let display_path = item.display_path(&krate.lib_name);
    let item_title = item.display_name();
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
                        .child(ApiKindBadge::new(item.kind))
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
                        ),
                )
                .child(Text(display_path).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .font_family(theme.typography.code.family.css())
                        .color(theme.text.secondary)
                })),
        )
        .child(ApiSignatureView::new(item.signature))
        .child(item_docs)
        .children(member_sections)
}

#[component]
fn ApiMemberRow(member: ApiMember, item_route: String) -> impl View {
    let state = use_docs_state();
    let anchor_id = member.anchor_id();
    let anchor_href = format!("#{anchor_id}");
    let anchor_for_press = anchor_id.clone();

    let member_docs = (!member.docs.trim().is_empty()).then(|| {
        let normalized = normalize_rustdoc_markdown(&member.docs);
        let compiled = compile_document(&item_route, "", &normalized);
        Node::new()
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .padding_left(14.0)
                    .padding_top(2.0),
            )
            .child(BlocksView::new(
                compiled.blocks,
                format!("api-member-{anchor_id}"),
            ))
    });

    Node::new()
        .test_id(format!("docs-api-member-{}", member.name))
        .debug_id(anchor_id.clone())
        .with(html_data_attrs(vec![(
            "docs-heading-id".to_owned(),
            anchor_id,
        )]))
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .gap(8.0)
                .padding_y(4.0),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::FlexStart)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                        .child(ApiSignatureView::new(member.signature).compact(true)),
                )
                .child(
                    Node::new()
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Link)
                                .label(format!("Link to {}", member.name)),
                        )
                        .with(focusable_mod())
                        .with(link_href_modifier(anchor_href))
                        .style(move || {
                            let theme = use_theme();
                            with_subtle_nav_states(
                                TypedStyle::new()
                                    .padding_xy(6.0, 5.0)
                                    .radius(4.0)
                                    .flex_shrink(0.0),
                                &theme,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            navigate_to_target(state, None, Some(anchor_for_press.clone()));
                        })
                        .child(Text("#").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(600)
                                .color(theme.text.secondary)
                        })),
                ),
        )
        .child(member_docs)
}
