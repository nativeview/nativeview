//! Sticky right "On This Page" table of contents (`accessibility_role: "complementary"`, `220px`,
//! hidden `< 1200pt`) and responsive mobile/tablet [`DocsTocMobile`] disclosure (`< 1200pt`).

use nativeview_dioxus::prelude::*;
use nativeview_ui::{accent_indicator, with_subtle_nav_states, Disclosure, Orientation, Separator};

use crate::state::{navigate_to_target, use_docs_state};

/// Right-rail table of contents showing H2 and H3 headings from the active compiled page.
#[component]
pub fn DocsToc() -> Element {
    let state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let active_anchor = snap.active_anchor.clone();
    let headings: Vec<_> = snap
        .current_page()
        .map(|page| {
            page.toc
                .iter()
                .filter(|h| h.level == 2 || h.level == 3)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    drop(snap);

    rsx! {
        view {
            test_id: "docs-toc",
            nv_show_on: ShowOn(MediaQuery::min_width(1200)),
            accessibility_role: "complementary",
            accessibility_label: "On this page",
            nv_style: TypedStyle::new()
                .width_px(220.0)
                .height_pct(100.0)
                .flex_shrink(0.0)
                .flex_row()
                .bg(theme.surface.canvas),

            Separator {
                orientation: Orientation::Vertical,
                nv_style: Some(TypedStyle::new().flex_shrink(0.0)),
            }

            view {
                nv_style: TypedStyle::new()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width_px(0.0)
                    .height_pct(100.0)
                    .flex_col()
                    .padding(20.0)
                    .gap(10.0),

                text {
                    test_id: "docs-toc-title",
                    nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(700).color(theme.text.primary),
                    "On This Page"
                }

                if headings.is_empty() {
                    text {
                        nv_style: TypedStyle::new().font_size(theme.typography.label.size).color(theme.text.secondary),
                        "No sections"
                    }
                } else {
                    scrollview {
                        test_id: "docs-toc-scroll",
                        nv_style: TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_height_px(0.0)
                            .width_pct(100.0)
                            .flex_col()
                            .gap(4.0),
                        for heading in headings {
                            {
                                let is_active = active_anchor.as_deref() == Some(heading.id.as_str());
                                let fg = if is_active { theme.text.link } else { theme.text.secondary };
                                let rail = if is_active { accent_indicator(&theme) } else { theme.border.default };
                                let weight = if is_active { 600 } else { 400 };
                                let pad_h = if heading.level == 3 { 16.0 } else { 8.0 };
                                let href = format!("#{}", heading.id);
                                let tid = format!("docs-toc-{}", heading.id);
                                let anchor_id = heading.id.clone();
                                let item_bg = if is_active {
                                    theme.status.accent.subtle
                                } else {
                                    ColorRgba::TRANSPARENT
                                };
                                let item_style = with_subtle_nav_states(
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
                                );

                                let toc_table = TableAttr::chain(
                                    nativeview_ui::link_href_attr(href),
                                    crate::render::html_data_attrs(vec![(
                                        "active".to_owned(),
                                        if is_active { "true" } else { "false" }.to_owned(),
                                    )]),
                                );
                                rsx! {
                                    pressable {
                                        key: "{heading.id}",
                                        test_id: "{tid}",
                                        accessibility_role: "link",
                                        aria_selected: if is_active { Some("true".to_owned()) } else { None },
                                        nv_table: toc_table,
                                        nv_style: item_style,
                                        onpress: move |_| {
                                            navigate_to_target(state, None, Some(anchor_id.clone()));
                                        },
                                        view {
                                            nv_style: TypedStyle::new()
                                                .width_px(2.0)
                                                .height_px(14.0)
                                                .flex_shrink(0.0)
                                                .bg(rail)
                                                .radius(1.0),
                                        }
                                        text {
                                            nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(weight).color(fg),
                                            "{heading.text}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Collapsible mobile/tablet "On This Page" disclosure (`< 1200pt`) built on `nativeview_ui::Disclosure`.
#[component]
pub fn DocsTocMobile() -> Element {
    let state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let mut expanded = use_signal(|| false);
    let snap = state.read();
    let active_anchor = snap.active_anchor.clone();
    let headings: Vec<_> = snap
        .current_page()
        .map(|page| {
            page.toc
                .iter()
                .filter(|h| h.level == 2 || h.level == 3)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    drop(snap);

    if headings.is_empty() {
        return rsx! {};
    }

    let active_title = active_anchor
        .as_deref()
        .and_then(|aid| headings.iter().find(|h| h.id == aid))
        .or_else(|| headings.first())
        .map(|h| h.text.as_str());
    let summary = match active_title {
        Some(title) if !title.is_empty() => format!("On This Page · {title}"),
        _ => "On This Page".to_owned(),
    };

    rsx! {
        view {
            test_id: "docs-toc-mobile-wrap",
            nv_show_on: ShowOn(MediaQuery::max_width(1199)),
            nv_style: TypedStyle::new().width_pct(100.0),
            Disclosure {
                summary: summary,
                open: Some(expanded()),
                on_open_change: move |next| expanded.set(next),
                test_id: Some("docs-toc-mobile".to_owned()),
                view {
                    nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(4.0),
                    for heading in headings {
                        {
                            let is_active = active_anchor.as_deref() == Some(heading.id.as_str());
                            let fg = if is_active { theme.text.link } else { theme.text.secondary };
                            let rail = if is_active { accent_indicator(&theme) } else { theme.border.default };
                            let weight = if is_active { 600 } else { 400 };
                            let pad_h = if heading.level == 3 { 16.0 } else { 8.0 };
                            let href = format!("#{}", heading.id);
                            let tid = format!("docs-toc-mobile-{}", heading.id);
                            let anchor_id = heading.id.clone();
                            let item_style = with_subtle_nav_states(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0)
                                    .padding_xy(pad_h, 5.0)
                                    .radius(5.0),
                                &theme,
                                is_active,
                            );

                            rsx! {
                                pressable {
                                    key: "mob-toc-{heading.id}",
                                    test_id: "{tid}",
                                    accessibility_role: "link",
                                    nv_table: nativeview_ui::link_href_attr(href),
                                    nv_style: item_style,
                                    onpress: move |_| {
                                        expanded.set(false);
                                        navigate_to_target(state, None, Some(anchor_id.clone()));
                                    },
                                    view {
                                        nv_style: TypedStyle::new()
                                            .width_px(2.0)
                                            .height_px(14.0)
                                            .flex_shrink(0.0)
                                            .bg(rail)
                                            .radius(1.0),
                                    }
                                    text {
                                        nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(weight).color(fg),
                                        "{heading.text}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
