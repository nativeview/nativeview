//! Left sidebar tree for `/api` routes (crate list on `/api`, and crate items grouped by
//! [`ApiItemKind`] when viewing a crate or item page).

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::{ApiItemKind, ApiRouteMatch};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, OverflowWrap};
use nativeview_ui::{
    Separator, accent_indicator, link_href_modifier, use_theme, with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::api_view::api_kind_tone;
use crate::render::focusable_mod;
use crate::tokens::row_radius;
use crate::route::DocsRoute;
use crate::state::{navigate_to, use_docs_state};

/// Sidebar content rendered inside `DocsSidebar` when viewing any `/api` or `/api/*` route.
#[component]
pub fn ApiSidebarView() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || {
            let content_route = state.active_content_route().unwrap_or_default();
            let rev = state.signals.api_index_rev().get();
            (content_route, rev)
        },
        move |(content_route, _): &(String, u64)| {
            let index = state.with_untracked(|s| Arc::clone(&s.api_index));
            let config = state.config();
            let api_root = config.docs_route_for_content("/api");
            let api_root_href = config.resolve_href(api_root.as_str());

            match index.lookup_route(content_route) {
                Some(ApiRouteMatch::Crate { crate_idx, .. })
                | Some(ApiRouteMatch::Item { crate_idx, .. }) => {
                    let krate = &index.crates[crate_idx];
                    let crate_route = config.docs_route_for_content(&krate.route());
                    let crate_href = config.resolve_href(crate_route.as_str());
                    let crate_name = krate.name.clone();

                    let groups: Vec<AnyView> = ApiItemKind::ALL
                        .into_iter()
                        .filter_map(|kind| {
                            let items: Vec<_> = index
                                .items_for_crate(crate_idx)
                                .filter(|it| it.kind == kind)
                                .collect();
                            if items.is_empty() {
                                return None;
                            }
                            let links: Vec<AnyView> = items
                                .into_iter()
                                .map(|it| {
                                    let target = config.docs_route_for_content(&it.route(&krate.name));
                                    let href = config.resolve_href(target.as_str());
                                    let label = if it.module_path.is_empty() {
                                        it.display_name()
                                    } else {
                                        format!("{}::{}", it.module_path, it.display_name())
                                    };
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
                                            .gap(2.0)
                                            .padding_top(6.0),
                                    )
                                    .child(Text(kind.plural_label()).style(move || {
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
                            .children(groups),
                    )
                }
                _ => {
                    let crate_links: Vec<AnyView> = index
                        .crates
                        .iter()
                        .enumerate()
                        .map(|(idx, krate)| {
                            let target = config.docs_route_for_content(&krate.route());
                            let href = config.resolve_href(target.as_str());
                            let count = index.items_for_crate(idx).count();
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

    Node::new()
        .aria(AriaProps::new().role(AriaRole::Link).current(move || {
            (state.active_route() == t_sel).then_some(AriaCurrent::Page)
        }))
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
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(10.0, 6.0)
                    .gap(6.0)
                    .radius(row_radius(&theme))
                    .bg(bg),
                &theme,
                is_active,
            )
        })
        .on_press(move |_| navigate_to(state, target.clone()))
        .child(Text(name).style(move || {
            let theme = use_theme();
            let is_active = state.active_route() == t_fg;
            TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .font_weight(if is_active { 600 } else { 500 })
                .font_family(theme.typography.code.family.css())
                .color(if is_active {
                    theme.text.link
                } else {
                    theme.text.primary
                })
        }))
        .child(Text(count.to_string()).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.secondary)
        }))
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

    Node::new()
        .aria(AriaProps::new().role(AriaRole::Link).current(move || {
            (state.active_route() == t_sel).then_some(AriaCurrent::Page)
        }))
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
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(10.0, 5.0)
                    .gap(8.0)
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
                    .height_px(14.0)
                    .flex_shrink(0.0)
                    .radius(2.0)
                    .bg(if is_active {
                        accent_indicator(&theme)
                    } else {
                        ColorRgba::TRANSPARENT
                    })
            })
        }))
        .child(Text(label).style(move || {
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
                .overflow_wrap(OverflowWrap::Anywhere)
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
        }))
}
