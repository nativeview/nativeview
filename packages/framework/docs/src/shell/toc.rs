//! Sticky right "On This Page" table of contents (`AriaRole::Complementary`, `220px`, hidden
//! `< 1200pt`) and responsive mobile/tablet [`DocsTocMobile`] disclosure (`< 1200pt`).

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_mdx::TocHeading;
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, OverflowWrap};
use nativeview_ui::{
    accent_indicator, link_href_modifier, use_theme, with_subtle_nav_states, Disclosure,
    Orientation, Separator,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::render::{focusable_mod, html_data_attrs_reactive, scroll_y};
use crate::route::DocsRoute;
use crate::state::{navigate_to_target, use_docs_state, DocsState};

fn page_toc_headings(state: DocsState) -> Vec<TocHeading> {
    if let Some(cr) = state.active_content_route()
        && crate::state::is_api_content_route(&cr)
    {
        let api_index = state.api_index();
        return crate::state::api_toc_headings(&api_index, &cr);
    }
    state
        .current_page()
        .map(|page| {
            page.toc
                .iter()
                .filter(|h| h.level == 2 || h.level == 3)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// Right-rail table of contents showing H2 and H3 headings from the active compiled page.
#[component]
pub fn DocsToc() -> impl View {
    let state = use_docs_state();

    let toc_body = Match::new(
        move || (state.active_route(), state.signals.api_index_rev().get()),
        move |_: &(DocsRoute, u64)| {
            let headings = page_toc_headings(state);
            if headings.is_empty() {
                return AnyView::new(Text("No sections").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .color(theme.text.secondary)
                }));
            }

            let items: Vec<AnyView> = headings
                .into_iter()
                .map(|heading| {
                    let pad_h = if heading.level == 3 { 16.0 } else { 8.0 };
                    let href = format!("#{}", heading.id);
                    let tid = format!("docs-toc-{}", heading.id);
                    let id_sel = heading.id.clone();
                    let id_data = heading.id.clone();
                    let id_style = heading.id.clone();
                    let id_rail = heading.id.clone();
                    let id_text = heading.id.clone();
                    let anchor_id = heading.id;

                    AnyView::new(
                        Node::new()
                            .test_id(tid)
                            .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                                (state.active_anchor().as_deref() == Some(id_sel.as_str()))
                                    .then_some(AriaCurrent::Location)
                            }))
                            .with(focusable_mod())
                            .with(link_href_modifier(href))
                            .with(html_data_attrs_reactive(move || {
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_data.as_str());
                                vec![(
                                    "active".to_owned(),
                                    if is_active { "true" } else { "false" }.to_owned(),
                                )]
                            }))
                            .style(move || {
                                let theme = use_theme();
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_style.as_str());
                                let item_bg = if is_active {
                                    theme.status.accent.subtle
                                } else {
                                    ColorRgba::TRANSPARENT
                                };
                                with_subtle_nav_states(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                        .padding_xy(pad_h, 5.0)
                                        .radius(5.0)
                                        .bg(item_bg),
                                    &theme,
                                    is_active,
                                )
                            })
                            .on_press(move |_| {
                                navigate_to_target(state, None, Some(anchor_id.clone()));
                            })
                            .child(Node::new().style(move || {
                                let theme = use_theme();
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_rail.as_str());
                                let rail = if is_active {
                                    accent_indicator(&theme)
                                } else {
                                    theme.border.default
                                };
                                TypedStyle::new()
                                    .width_px(2.0)
                                    .height_px(14.0)
                                    .flex_shrink(0.0)
                                    .bg(rail)
                                    .radius(1.0)
                            }))
                            .child(Text(heading.text).style(move || {
                                let theme = use_theme();
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_text.as_str());
                                let fg = if is_active {
                                    theme.text.link
                                } else {
                                    theme.text.secondary
                                };
                                let weight = if is_active { 600 } else { 400 };
                                TypedStyle::new()
                                    .flex_grow(1.0)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::Anywhere)
                                    .font_size(theme.typography.label.size)
                                    .font_weight(weight)
                                    .color(fg)
                            })),
                    )
                })
                .collect();

            AnyView::new(
                Node::new()
                    .test_id("docs-toc-scroll")
                    .with(scroll_y())
                    .style(
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .width_pct(100.0)
                            .flex_col()
                            .gap(4.0),
                    )
                    .children(items),
            )
        },
    );

    Node::new()
        .test_id("docs-toc")
        .show_on(MediaQuery::min_width(1200))
        .aria(
            AriaProps::new()
                .role(AriaRole::Complementary)
                .label("On this page"),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(220.0)
                .height_pct(100.0)
                .flex_shrink(0.0)
                .flex_row()
                .bg(theme.surface.canvas)
        })
        .child(
            Separator::new()
                .orientation(Orientation::Vertical)
                .nv_style(TypedStyle::new().flex_shrink(0.0)),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .height_pct(100.0)
                        .flex_col()
                        .padding(20.0)
                        .gap(10.0),
                )
                .child(
                    Text("On This Page")
                        .test_id("docs-toc-title")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .font_weight(700)
                                .color(theme.text.primary)
                        }),
                )
                .child(toc_body),
        )
}

/// Collapsible mobile/tablet "On This Page" disclosure (`< 1200pt`) built on
/// `nativeview_ui::Disclosure`.
#[component]
pub fn DocsTocMobile() -> impl View {
    let state = use_docs_state();
    let expanded = Signal::new(false);

    Match::new(
        move || (state.active_route(), state.signals.api_index_rev().get()),
        move |_: &(DocsRoute, u64)| {
            let headings = page_toc_headings(state);
            if headings.is_empty() {
                return AnyView::empty();
            }

            let headings_for_summary = headings.clone();
            let items: Vec<AnyView> = headings
                .into_iter()
                .map(|heading| {
                    let pad_h = if heading.level == 3 { 16.0 } else { 8.0 };
                    let href = format!("#{}", heading.id);
                    let tid = format!("docs-toc-mobile-{}", heading.id);
                    let id_style = heading.id.clone();
                    let id_rail = heading.id.clone();
                    let id_text = heading.id.clone();
                    let anchor_id = heading.id;

                    AnyView::new(
                        Node::new()
                            .test_id(tid)
                            .aria(AriaProps::new().role(AriaRole::Link))
                            .with(focusable_mod())
                            .with(link_href_modifier(href))
                            .style(move || {
                                let theme = use_theme();
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_style.as_str());
                                with_subtle_nav_states(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0)
                                        .padding_xy(pad_h, 5.0)
                                        .radius(5.0),
                                    &theme,
                                    is_active,
                                )
                            })
                            .on_press(move |_| {
                                expanded.set(false);
                                navigate_to_target(state, None, Some(anchor_id.clone()));
                            })
                            .child(Node::new().style(move || {
                                let theme = use_theme();
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_rail.as_str());
                                let rail = if is_active {
                                    accent_indicator(&theme)
                                } else {
                                    theme.border.default
                                };
                                TypedStyle::new()
                                    .width_px(2.0)
                                    .height_px(14.0)
                                    .flex_shrink(0.0)
                                    .bg(rail)
                                    .radius(1.0)
                            }))
                            .child(Text(heading.text).style(move || {
                                let theme = use_theme();
                                let is_active =
                                    state.active_anchor().as_deref() == Some(id_text.as_str());
                                let fg = if is_active {
                                    theme.text.link
                                } else {
                                    theme.text.secondary
                                };
                                let weight = if is_active { 600 } else { 400 };
                                TypedStyle::new()
                                    .flex_grow(1.0)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::Anywhere)
                                    .font_size(theme.typography.label.size)
                                    .font_weight(weight)
                                    .color(fg)
                            })),
                    )
                })
                .collect();

            AnyView::new(
                Node::new()
                    .test_id("docs-toc-mobile-wrap")
                    .show_on(MediaQuery::max_width(1199))
                    .style(TypedStyle::new().width_pct(100.0))
                    .child(
                        Disclosure::new(move || {
                            let active_anchor = state.active_anchor();
                            let active_title = active_anchor
                                .as_deref()
                                .and_then(|aid| headings_for_summary.iter().find(|h| h.id == aid))
                                .or_else(|| headings_for_summary.first())
                                .map(|h| h.text.as_str());
                            match active_title {
                                Some(title) if !title.is_empty() => {
                                    format!("On This Page · {title}")
                                }
                                _ => "On This Page".to_owned(),
                            }
                        })
                        .open(move || Some(expanded.get()))
                        .on_open_change(move |next| expanded.set(next))
                        .test_id("docs-toc-mobile")
                        .children(
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(4.0))
                                .children(items),
                        ),
                    ),
            )
        },
    )
}
