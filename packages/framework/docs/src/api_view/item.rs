//! Individual docs.rs-style Rust item view (`/api/<crate>/<kind>.<Item>`) with signature card,
//! `[source]` GitHub link, rendered rustdoc markdown, and anchored Fields/Variants/Methods sections.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiIndex, ApiItem, ApiMember, ApiMemberKind, compile_document};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{Link as UiLink, link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Node, Text, View, component};

use crate::api_view::code_links::repo_url;
use crate::api_view::{ApiKindBadge, ApiSignatureView, normalize_rustdoc_markdown};
use crate::render::{BlocksView, focusable_mod, html_data_attrs};
use crate::shell::Breadcrumbs;
use crate::state::{navigate_to_target, use_docs_state};
use crate::tokens::{row_radius, text};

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
            config
                .github_repo_url
                .as_deref()
                .map(|repo| repo_url(repo, &item.source_file, item.source_line))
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

    let item_route = item.route(&krate.name);
    let member_sections: Vec<AnyView> = MEMBER_KIND_ORDER
        .into_iter()
        .filter_map(|kind| member_section(kind, &item.members, &item_route))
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

/// One member kind section (`Fields`, `Variants`, `Methods`, …): an anchored heading over a
/// compact property list, or `None` when the item has no member of `kind`.
fn member_section(kind: ApiMemberKind, members: &[ApiMember], item_route: &str) -> Option<AnyView> {
    let rows: Vec<AnyView> = members
        .iter()
        .filter(|m| m.kind == kind)
        .enumerate()
        .map(|(n, m)| AnyView::new(ApiMemberRow::new(m.clone(), item_route.to_owned(), n > 0)))
        .collect();
    if rows.is_empty() {
        return None;
    }
    let section_id = format!("section-{}", kind.anchor_prefix());
    let count = rows.len();
    Some(AnyView::new(
        Node::new()
            .test_id(format!("docs-api-members-{}", kind.anchor_prefix()))
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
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
                            .padding_top(12.0),
                    )
                    .child(Text(kind.section_title()).style(move || {
                        let theme = use_theme();
                        text(theme.typography.heading.size, 700, theme.text.primary)
                    }))
                    .child(Text(count.to_string()).style(move || {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 500, theme.text.tertiary)
                    })),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .radius(row_radius(&theme) + 2.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    })
                    .children(rows),
            ),
    ))
}

/// Declaration of a member without its visibility (`take_photo(&self) -> …`, `position: T`).
fn member_declaration(member: &ApiMember) -> &str {
    let sig = member.signature.trim();
    sig.strip_prefix("pub ").unwrap_or(sig)
}

/// Property-list row: anchored declaration (name emphasized, types linked) with its docs tucked
/// directly below; `divided` draws the hairline separating it from the previous row.
#[component]
fn ApiMemberRow(member: ApiMember, item_route: String, divided: bool) -> impl View {
    let state = use_docs_state();
    let anchor_id = member.anchor_id();
    let anchor_for_press = anchor_id.clone();

    let docs = (!member.docs.trim().is_empty()).then(|| {
        let normalized = normalize_rustdoc_markdown(&member.docs);
        let compiled = compile_document(&item_route, "", &normalized);
        Node::new()
            .test_id("docs-api-member-docs")
            .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0))
            .child(BlocksView::new(
                compiled.blocks,
                format!("api-member-{anchor_id}"),
            ))
    });

    // Fields and variants: emphasized name, then the rest of the declaration (`: Type`,
    // `(u32)`) with linked types. Methods and associated items: the linked declaration.
    let declaration = member_declaration(&member).to_owned();
    let head: AnyView = match member.kind {
        ApiMemberKind::Field | ApiMemberKind::Variant
            if declaration.starts_with(member.name.as_str()) =>
        {
            let rest = declaration[member.name.len()..].to_owned();
            let name = member.name.clone();
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Baseline)
                            .min_width_px(0.0),
                    )
                    .child(Text(name).style(move || {
                        let theme = use_theme();
                        text(theme.typography.label.size, 600, theme.text.primary)
                            .font_family(theme.typography.code.family.css())
                    }))
                    .child((!rest.trim().is_empty()).then(|| {
                        Node::new()
                            .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                            .child(ApiSignatureView::new(rest).compact(true).boxed(false))
                    })),
            )
        }
        _ => AnyView::new(
            ApiSignatureView::new(declaration)
                .compact(true)
                .boxed(false),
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
                .bg(theme.border.subtle)
        })
    });

    Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col())
        .child(divider)
        .child(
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
                        .gap(3.0)
                        .padding_xy(14.0, 9.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::FlexStart)
                                .gap(8.0),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                                .child(head),
                        )
                        .child(permalink),
                )
                .child(docs),
        )
}
