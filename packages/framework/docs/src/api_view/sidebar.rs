//! Left sidebar tree for `/api` routes (crate list on `/api`, and crate items grouped by
//! [`ApiItemKind`] with single-line ellipsis truncation, full-name tooltips, and a default-collapsed
//! `Host Internals` disclosure when viewing a crate or item page).

use std::num::NonZeroU16;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::{ApiItemKind, ApiRouteMatch};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, Overflow, Typography, WhiteSpace,
};
use nativeview_ui::positioning::PositionOptions;
use nativeview_ui::{
    Placement, Separator, Tooltip, accent_indicator, link_href_modifier, use_theme,
    with_subtle_nav_states,
};
use nativeview_view::{AnyModifier, AnyView, AriaProps, Match, Node, Text, View, component, table_fn};

use crate::api_view::api_kind_tone;
use crate::api_view::internals::{host_internals_disclosure, is_host_internal_item};
use crate::render::focusable_mod;
use crate::route::DocsRoute;
use crate::state::{DocsLanguage, navigate_to, use_docs_state};
use crate::tokens::row_radius;

/// Sidebar group ordering that puts primary types ahead of free functions and macros.
const SIDEBAR_KIND_ORDER: [ApiItemKind; 10] = [
    ApiItemKind::Class,
    ApiItemKind::Struct,
    ApiItemKind::Interface,
    ApiItemKind::Trait,
    ApiItemKind::Enum,
    ApiItemKind::Function,
    ApiItemKind::TypeAlias,
    ApiItemKind::Constant,
    ApiItemKind::Macro,
    ApiItemKind::Module,
];

/// Character length above which a monospace sidebar identifier can truncate inside the sidebar
/// rail and should expose its full name in a hover [`Tooltip`].
const SIDEBAR_TOOLTIP_MIN_CHARS: usize = 20;

/// Single-line ellipsis clamp modifier (`Typography::max_lines = 1`) for sidebar labels so long
/// Rust identifiers (`DirectCameraClient`) never break mid-word across two lines.
fn single_line_clamp_mod() -> AnyModifier {
    AnyModifier::new(table_fn(|tx, node| {
        tx.edit::<Typography>(node).max_lines(NonZeroU16::new(1));
    }))
}

fn maybe_sidebar_tooltip(label: String, enabled: bool, row: Node) -> AnyView {
    if enabled && label.chars().count() > SIDEBAR_TOOLTIP_MIN_CHARS {
        AnyView::new(
            Tooltip::new()
                .content(label)
                .nv_style(TypedStyle::new().width_pct(100.0))
                .position_options(PositionOptions::new(Placement::Right).with_offset(8.0))
                .children(AnyView::new(row)),
        )
    } else {
        AnyView::new(row)
    }
}

/// Sidebar content rendered inside `DocsSidebar` when viewing any `/api` or `/api/*` route.
#[component]
pub fn ApiSidebarView() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || {
            let content_route = state.active_unlocalized_content_route().unwrap_or_default();
            let rev = state.signals.api_index_rev().get();
            let language = state.language();
            let locale = state.locale();
            (content_route, rev, language, locale)
        },
        move |(content_route, _, language, locale): &(String, u64, DocsLanguage, String)| {
            let index = state.with_untracked(|s| Arc::clone(&s.api_index));
            let config = state.config();
            let api_lang = *language;
            let route_for = |content: &str| {
                if config.locales.is_empty() {
                    config.docs_route_for_content(content)
                } else {
                    config.localized_docs_route(locale, content)
                }
            };
            let api_root = route_for("/api");
            let api_root_href = config.resolve_href(api_root.as_str());

            let active_crate_idx = match index.lookup_route_in(content_route, api_lang) {
                Some(ApiRouteMatch::Crate { crate_idx, .. })
                | Some(ApiRouteMatch::Item { crate_idx, .. }) => Some(crate_idx),
                _ => index
                    .unavailable_route_context(content_route)
                    .map(|(crate_idx, _, _)| crate_idx),
            };

            match active_crate_idx {
                Some(crate_idx) => {
                    let krate = &index.crates[crate_idx];
                    let crate_route = route_for(&krate.route());
                    let crate_href = config.resolve_href(crate_route.as_str());
                    let crate_name = krate.name.clone();

                    let mut internal_entries: Vec<(String, DocsRoute, String, ApiItemKind)> =
                        Vec::new();
                    let mut active_is_internal = false;

                    let groups: Vec<AnyView> = SIDEBAR_KIND_ORDER
                        .into_iter()
                        .filter_map(|kind| {
                            let mut primary = Vec::new();
                            for it in index
                                .items_for_crate_in(crate_idx, api_lang)
                                .filter(|it| it.kind == kind)
                            {
                                let item_content_route = it.route(&krate.name);
                                let target = route_for(&item_content_route);
                                let href = config.resolve_href(target.as_str());
                                let label = if it.module_path.is_empty() {
                                    it.display_name()
                                } else {
                                    format!(
                                        "{}{}{}",
                                        it.module_path,
                                        api_lang.path_sep(),
                                        it.display_name()
                                    )
                                };
                                if is_host_internal_item(&label) {
                                    if item_content_route == *content_route {
                                        active_is_internal = true;
                                    }
                                    internal_entries.push((label, target, href, kind));
                                } else {
                                    primary.push((label, target, href));
                                }
                            }
                            if primary.is_empty() {
                                return None;
                            }
                            let links: Vec<AnyView> = primary
                                .into_iter()
                                .map(|(label, target, href)| {
                                    AnyView::new(ApiSidebarLink::new(
                                        label,
                                        target,
                                        href,
                                        Some(kind),
                                        true,
                                    ))
                                })
                                .collect();
                            Some(AnyView::new(
                                Node::new()
                                    .style(
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .flex_col()
                                            .gap(1.0)
                                            .padding_top(6.0),
                                    )
                                    .child(Text(kind.plural_label_in(api_lang)).style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .padding_x(8.0)
                                            .padding_bottom(2.0)
                                            .font_size(theme.typography.caption.size)
                                            .font_weight(700)
                                            .color(theme.text.secondary)
                                    }))
                                    .children(links),
                            ))
                        })
                        .collect();

                    internal_entries.sort_by(|a, b| a.0.cmp(&b.0));
                    let internals_view = (!internal_entries.is_empty()).then(|| {
                        let count = internal_entries.len();
                        host_internals_disclosure(
                            "docs-api-sidebar-host-internals",
                            count,
                            None,
                            active_is_internal,
                            move || {
                                let links: Vec<AnyView> = internal_entries
                                    .iter()
                                    .map(|(label, target, href, kind)| {
                                        AnyView::new(ApiSidebarLink::new(
                                            label.clone(),
                                            target.clone(),
                                            href.clone(),
                                            Some(*kind),
                                            true,
                                        ))
                                    })
                                    .collect();
                                AnyView::new(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .width_pct(100.0)
                                                .flex_col()
                                                .gap(1.0)
                                                .padding_top(4.0),
                                        )
                                        .children(links),
                                )
                            },
                        )
                    });

                    AnyView::new(
                        Node::new()
                            .test_id("docs-api-sidebar")
                            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0))
                            .child(ApiSidebarLink::new(
                                "← All Crates".to_owned(),
                                api_root,
                                api_root_href,
                                None,
                                false,
                            ))
                            .child(Separator::new())
                            .child(ApiSidebarLink::new(
                                crate_name,
                                crate_route,
                                crate_href,
                                None,
                                false,
                            ))
                            .children(groups)
                            .child(internals_view),
                    )
                }
                None => {
                    let crate_links: Vec<AnyView> = index
                        .crates
                        .iter()
                        .enumerate()
                        .map(|(idx, krate)| {
                            let target = route_for(&krate.route());
                            let href = config.resolve_href(target.as_str());
                            let count = index.items_for_crate_in(idx, api_lang).count();
                            AnyView::new(ApiCrateSidebarRow::new(
                                krate.name.clone(),
                                count,
                                target,
                                href,
                            ))
                        })
                        .collect();

                    AnyView::new(
                        Node::new()
                            .test_id("docs-api-sidebar")
                            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0))
                            .child(ApiSidebarLink::new(
                                "All Crates".to_owned(),
                                api_root,
                                api_root_href,
                                None,
                                false,
                            ))
                            .child(Separator::new())
                            .children(crate_links),
                    )
                }
            }
        },
    )
}

#[component]
fn ApiCrateSidebarRow(name: String, count: usize, target: DocsRoute, href: String) -> impl View {
    let state = use_docs_state();
    let t_sel = target.clone();
    let t_style = target.clone();
    let t_fg = target.clone();
    let tooltip_name = name.clone();
    let aria_label = format!(
        "{name} ({count} {})",
        if count == 1 { "item" } else { "items" }
    );

    let row = Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(aria_label)
                .current(move || (state.active_route() == t_sel).then_some(AriaCurrent::Page)),
        )
        .with(focusable_mod())
        .with(link_href_modifier(href))
        .style(move || {
            let theme = use_theme();
            let is_active = state.active_route() == t_style;
            let bg = if is_active {
                theme.status.accent.subtle
            } else {
                ColorRgba::TRANSPARENT
            };
            with_subtle_nav_states(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(8.0, 5.0)
                    .gap(6.0)
                    .radius(row_radius(&theme))
                    .bg(bg),
                &theme,
                is_active,
            )
        })
        .on_press(move |_| navigate_to(state, target.clone()))
        .child(
            Text(name)
                .with(single_line_clamp_mod())
                .style(move || {
                    let theme = use_theme();
                    let is_active = state.active_route() == t_fg;
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .white_space(WhiteSpace::NoWrap)
                        .overflow(Overflow::Hidden)
                        .font_size(theme.typography.ui.size)
                        .font_weight(if is_active { 600 } else { 500 })
                        .font_family(theme.typography.code.family.css())
                        .color(if is_active {
                            theme.text.link
                        } else {
                            theme.text.primary
                        })
                }),
        )
        .child(Text(if count == 0 { "—".to_owned() } else { count.to_string() }).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_shrink(0.0)
                .font_size(theme.typography.caption.size)
                .color(theme.text.secondary)
        }));

    maybe_sidebar_tooltip(tooltip_name, true, row)
}

#[component]
fn ApiSidebarLink(
    label: String,
    target: DocsRoute,
    href: String,
    kind: Option<ApiItemKind>,
    show_rail: bool,
) -> impl View {
    let state = use_docs_state();
    let t_sel = target.clone();
    let t_style = target.clone();
    let t_rail = target.clone();
    let t_fg = target.clone();
    let full_name = label.clone();
    let tooltip_name = label.clone();

    let row = Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::Link)
                .label(full_name)
                .current(move || (state.active_route() == t_sel).then_some(AriaCurrent::Page)),
        )
        .with(focusable_mod())
        .with(link_href_modifier(href))
        .style(move || {
            let theme = use_theme();
            let is_active = state.active_route() == t_style;
            let bg = if is_active {
                theme.status.accent.subtle
            } else {
                ColorRgba::TRANSPARENT
            };
            with_subtle_nav_states(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(8.0, 4.0)
                    .gap(6.0)
                    .radius(row_radius(&theme))
                    .bg(bg),
                &theme,
                is_active,
            )
        })
        .on_press(move |_| navigate_to(state, target.clone()))
        .child(show_rail.then(move || {
            Node::new().style(move || {
                let theme = use_theme();
                let is_active = state.active_route() == t_rail;
                TypedStyle::new()
                    .width_px(2.0)
                    .height_px(13.0)
                    .flex_shrink(0.0)
                    .radius(2.0)
                    .bg(if is_active {
                        accent_indicator(&theme)
                    } else {
                        ColorRgba::TRANSPARENT
                    })
            })
        }))
        .child(
            Text(label)
                .with(single_line_clamp_mod())
                .style(move || {
                    let theme = use_theme();
                    let is_active = state.active_route() == t_fg;
                    let fg = if is_active {
                        theme.text.link
                    } else if let Some(k) = kind {
                        api_kind_tone(k, &theme).2
                    } else {
                        theme.text.primary
                    };
                    let mut st = TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .white_space(WhiteSpace::NoWrap)
                        .overflow(Overflow::Hidden)
                        .font_size(if kind.is_some() {
                            theme.typography.label.size
                        } else {
                            theme.typography.ui.size
                        })
                        .font_weight(if is_active { 600 } else { 400 })
                        .color(fg);
                    if kind.is_some() {
                        st = st.font_family(theme.typography.code.family.css());
                    }
                    st
                }),
        );

    maybe_sidebar_tooltip(tooltip_name, kind.is_some(), row)
}
