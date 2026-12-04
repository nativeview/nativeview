//! Page breadcrumbs, "Edit this page on GitHub" link, and responsive Prev/Next pagination cards.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    link_href_modifier, use_theme, with_pressable_states, with_subtle_nav_states, Link as UiLink,
    Separator,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::render::focusable_mod;
use crate::route::DocsRoute;
use crate::state::{navigate_to, use_docs_state};

/// Breadcrumb trail rendered above the article heading.
#[component]
pub fn Breadcrumbs() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || state.active_route(),
        move |_: &DocsRoute| {
            let base_path = state.with_untracked(|s| s.config.base_path.clone());
            let trail = state.breadcrumbs();
            if trail.is_empty() {
                return AnyView::empty();
            }
            let last_idx = trail.len().saturating_sub(1);

            let crumbs: Vec<AnyView> = trail
                .into_iter()
                .enumerate()
                .map(|(idx, (label, route))| {
                    let is_last = idx == last_idx;
                    let weight = if is_last { 600 } else { 400 };
                    let href = if route.is_empty() {
                        String::new()
                    } else {
                        DocsRoute::new(&route).href(&base_path)
                    };
                    let has_route = !route.is_empty() && !is_last;

                    let sep = (idx > 0).then(|| {
                        Text("/").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .color(theme.text.secondary)
                        })
                    });

                    let item: AnyView = if has_route {
                        let target = DocsRoute::new(&route);
                        AnyView::new(
                            Node::new()
                                .test_id(format!("docs-breadcrumb-{idx}"))
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(focusable_mod())
                                .with(link_href_modifier(href))
                                .style(move || {
                                    let theme = use_theme();
                                    with_subtle_nav_states(
                                        TypedStyle::new().padding_xy(4.0, 2.0).radius(4.0),
                                        &theme,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    navigate_to(state, target.clone());
                                })
                                .child(Text(label).style(move || {
                                    let theme = use_theme();
                                    let fg = if is_last {
                                        theme.text.primary
                                    } else {
                                        theme.text.secondary
                                    };
                                    TypedStyle::new()
                                        .font_size(theme.typography.label.size)
                                        .font_weight(weight)
                                        .color(fg)
                                })),
                        )
                    } else {
                        AnyView::new(Text(label).style(move || {
                            let theme = use_theme();
                            let fg = if is_last {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            };
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .font_weight(weight)
                                .color(fg)
                        }))
                    };

                    AnyView::new(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(6.0),
                            )
                            .child(sep)
                            .child(item),
                    )
                })
                .collect();

            AnyView::new(
                Node::new()
                    .test_id("docs-breadcrumbs")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Navigation)
                            .label("Breadcrumb"),
                    )
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    )
                    .children(crumbs),
            )
        },
    )
}

/// Page footer displaying the optional GitHub edit link and responsive Prev/Next pagination cards.
#[component]
pub fn PageFooter() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || state.active_route(),
        move |_: &DocsRoute| {
            let (prev_next, config, edit_url) = state.with_untracked(|s| {
                let edit = s
                    .current_page()
                    .and_then(|page| s.config.edit_url_for(&page.source_path));
                (s.prev_next(), s.config.clone(), edit)
            });

            let edit_view = edit_url.map(|url| {
                Node::new()
                    .style(TypedStyle::new().flex_row())
                    .child(
                        UiLink::new(url)
                            .test_id("docs-edit-link")
                            .accessibility_label("Edit this page on GitHub")
                            .nv_style(move || {
                                let theme = use_theme();
                                Some(with_subtle_nav_states(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(6.0)
                                        .padding_xy(6.0, 4.0)
                                        .radius(6.0),
                                    &theme,
                                    false,
                                ))
                            })
                            .children(Text("Edit this page on GitHub ↗").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.label.size)
                                    .font_weight(500)
                                    .color(theme.text.link)
                            })),
                    )
            });

            let prev_next_view = (prev_next.prev.is_some() || prev_next.next.is_some()).then(|| {
                let prev_slot: AnyView = if let Some(prev) = prev_next.prev {
                    let prev_route = config.docs_route_for_content(&prev.route);
                    let prev_href = config.resolve_href(prev_route.as_str());
                    let prev_label = format!("Previous page: {}", prev.title);
                    AnyView::new(
                        Node::new()
                            .test_id("docs-prev-link")
                            .aria(AriaProps::new().role(AriaRole::Link).label(prev_label))
                            .with(focusable_mod())
                            .with(link_href_modifier(prev_href))
                            .style(move || {
                                let theme = use_theme();
                                with_pressable_states(
                                    TypedStyle::new()
                                        .flex_grow(1.0)
                                        .min_width_px(0.0)
                                        .flex_col()
                                        .gap(4.0)
                                        .padding(14.0)
                                        .radius(8.0)
                                        .bg(theme.surface.base)
                                        .border(1.0, theme.border.default),
                                    &theme,
                                    theme.surface.base,
                                    false,
                                )
                            })
                            .on_press(move |_| {
                                navigate_to(state, prev_route.clone());
                            })
                            .child(Text("← Previous").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .font_weight(600)
                                    .color(theme.text.secondary)
                            }))
                            .child(Text(prev.title).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            })),
                    )
                } else {
                    AnyView::new(
                        Node::new()
                            .show_on(MediaQuery::min_width(640))
                            .style(TypedStyle::new().flex_grow(1.0)),
                    )
                };

                let next_slot: AnyView = if let Some(next) = prev_next.next {
                    let next_route = config.docs_route_for_content(&next.route);
                    let next_href = config.resolve_href(next_route.as_str());
                    let next_label = format!("Next page: {}", next.title);
                    AnyView::new(
                        Node::new()
                            .test_id("docs-next-link")
                            .aria(AriaProps::new().role(AriaRole::Link).label(next_label))
                            .with(focusable_mod())
                            .with(link_href_modifier(next_href))
                            .style(move || {
                                let theme = use_theme();
                                with_pressable_states(
                                    TypedStyle::new()
                                        .flex_grow(1.0)
                                        .min_width_px(0.0)
                                        .flex_col()
                                        .align_items(FlexAlign::FlexEnd)
                                        .gap(4.0)
                                        .padding(14.0)
                                        .radius(8.0)
                                        .bg(theme.surface.base)
                                        .border(1.0, theme.border.default),
                                    &theme,
                                    theme.surface.base,
                                    false,
                                )
                            })
                            .on_press(move |_| {
                                navigate_to(state, next_route.clone());
                            })
                            .child(Text("Next →").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .font_weight(600)
                                    .color(theme.text.secondary)
                            }))
                            .child(Text(next.title).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            })),
                    )
                } else {
                    AnyView::new(
                        Node::new()
                            .show_on(MediaQuery::min_width(640))
                            .style(TypedStyle::new().flex_grow(1.0)),
                    )
                };

                Node::new()
                    .test_id("docs-prev-next")
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(12.0)
                            .at(MediaQuery::max_width(639), RowPatch::new().flex_col()),
                    )
                    .child(prev_slot)
                    .child(next_slot)
            });

            Node::new()
                .test_id("docs-page-footer")
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(16.0)
                        .padding_top(12.0),
                )
                .child(Separator::new())
                .child(edit_view)
                .child(prev_next_view)
        },
    )
}
