//! Left navigation sidebar (`AriaRole::Navigation`, `260px` desktop / `nativeview_ui::Sheet`
//! mobile slide-over drawer).

use nativeview_abi::{ColorRgba, EdgeInsets, FlexAlign, FlexJustify};
use nativeview_mdx::NavNode;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, AriaTriState};
use nativeview_ui::{
    accent_indicator, link_href_modifier, use_theme, with_subtle_nav_states, Link as UiLink,
    Orientation, Separator, Sheet, SheetSide,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Show, Text, View};

use crate::render::{focusable_mod, scroll_y};
use crate::route::DocsRoute;
use crate::state::{navigate_to, use_docs_state, DocsState};

/// Convert a normalized route into a deterministic `test_id` slug (e.g. `"/guides/intro"` ->
/// `"guides-intro"`).
pub fn route_test_id_slug(route: &str) -> String {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        return "root".to_string();
    }
    trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn build_sidebar_nav_list(state: DocsState, mobile_overlay: bool) -> AnyView {
    let config = state.with_untracked(|s| s.config.clone());
    let sections = config.sections.clone();
    let base_path = config.base_path.clone();

    let mobile_sections_view = (mobile_overlay && !sections.is_empty()).then(|| {
        let cfg_sec = config.clone();
        let sec_views: Vec<AnyView> = sections
            .into_iter()
            .map(|sec| {
                let sec_route = DocsRoute::new(&sec.default_route);
                let sec_href = sec_route.href(&base_path);
                let sec_id = sec.id;
                let id_style = sec_id.clone();
                let id_fg = sec_id.clone();
                let cfg_s = cfg_sec.clone();
                let cfg_f = cfg_sec.clone();
                AnyView::new(
                    Node::new()
                        .test_id(format!("docs-mobile-section-{sec_id}"))
                        .aria(AriaProps::new().role(AriaRole::Link))
                        .with(focusable_mod())
                        .with(link_href_modifier(sec_href))
                        .style(move || {
                            let theme = use_theme();
                            let active_route = state.active_route();
                            let is_active = cfg_s
                                .active_section_for(active_route.as_str())
                                .is_some_and(|s| s.id == id_style);
                            with_subtle_nav_states(
                                TypedStyle::new()
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                                    .padding_xy(6.0, 5.0)
                                    .radius(6.0),
                                &theme,
                                is_active,
                            )
                        })
                        .on_press(move |_| {
                            navigate_to(state, sec_route.clone());
                        })
                        .child(Text(sec.label).style(move || {
                            let theme = use_theme();
                            let active_route = state.active_route();
                            let is_active = cfg_f
                                .active_section_for(active_route.as_str())
                                .is_some_and(|s| s.id == id_fg);
                            let fg = if is_active {
                                theme.text.link
                            } else {
                                theme.text.primary
                            };
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(600)
                                .color(fg)
                        })),
                )
            })
            .collect();

        Node::new()
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_col()
                    .gap(4.0)
                    .padding_xy(8.0, 6.0)
                    .border(1.0, theme.border.default)
                    .radius(8.0)
                    .bg(theme.surface.subtle)
            })
            .children(sec_views)
    });

    let cfg_scope = config.clone();
    let nav_view = Match::new(
        move || {
            let active = state.active_route();
            let is_api = cfg_scope
                .content_route_for(active.as_str())
                .is_some_and(|cr| crate::state::is_api_content_route(&cr));
            let root_slug = cfg_scope
                .active_section_for(active.as_str())
                .and_then(|s| s.sidebar_root_slug.clone());
            (is_api, root_slug)
        },
        move |(is_api, root_slug): &(bool, Option<String>)| {
            if *is_api {
                return AnyView::new(crate::api_view::ApiSidebarView::new());
            }
            let items = state.with_untracked(|s| {
                s.config
                    .scoped_sidebar_items(&s.site.nav.items, root_slug.as_deref())
            });
            let views: Vec<AnyView> = items
                .into_iter()
                .map(|node| AnyView::new(SidebarNodeView::new(node, 0)))
                .collect();
            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
                    .children(views),
            )
        },
    );

    AnyView::new((mobile_sections_view, nav_view))
}

/// Left sidebar rendered inline at `260px` on desktop (`>= 960pt`) or as a left-anchored
/// [`nativeview_ui::Sheet`] top-layer modal drawer on mobile.
#[component]
pub fn DocsSidebar(mobile_overlay: bool) -> impl View {
    let state = use_docs_state();

    if mobile_overlay {
        return AnyView::new(
            Sheet::new(move || state.mobile_drawer_open())
                .side(SheetSide::Left)
                .width_px(300.0)
                .title("Navigation")
                .close_label("Close")
                .close_test_id("docs-sidebar-close")
                .accessibility_label("Documentation sidebar")
                .previous_focus("docs-mobile-menu-toggle")
                .close_on_escape(true)
                .close_on_backdrop(true)
                .test_id("docs-sidebar-drawer")
                .on_close(move |()| {
                    state.set_mobile_drawer(false);
                })
                .children(move || {
                    Node::new()
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Navigation)
                                .label("Documentation navigation"),
                        )
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .padding(14.0)
                                .gap(6.0),
                        )
                        .child(build_sidebar_nav_list(state, true))
                }),
        );
    }

    AnyView::new(
        Node::new()
            .test_id("docs-sidebar-desktop")
            .show_on(MediaQuery::min_width(960))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Navigation)
                    .label("Documentation sidebar"),
            )
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_px(260.0)
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .flex_row()
                    .bg(theme.surface.base)
            })
            .child(
                Node::new()
                    .test_id("docs-sidebar-scroll")
                    .with(scroll_y())
                    .style(
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .height_pct(100.0)
                            .flex_col()
                            .padding(14.0)
                            .gap(6.0),
                    )
                    .child(build_sidebar_nav_list(state, false)),
            )
            .child(
                Separator::new()
                    .orientation(Orientation::Vertical)
                    .nv_style(TypedStyle::new().flex_shrink(0.0)),
            ),
    )
}

#[component]
fn SidebarNodeView(node: NavNode, depth: usize) -> impl View {
    let state = use_docs_state();
    let config = state.config();

    match node {
        NavNode::Separator { title } => {
            let label_view = title.map(|lbl| {
                Text(lbl).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .font_weight(700)
                        .color(theme.text.secondary)
                        .padding_x(6.0)
                })
            });
            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).padding_y(6.0).gap(4.0))
                    .child(Separator::new())
                    .child(label_view),
            )
        }
        NavNode::Page {
            title,
            route,
            badge,
            ..
        } => {
            let target = config.docs_route_for_content(&route);
            let href = config.resolve_href(target.as_str());
            let tid = format!("docs-nav-{}", route_test_id_slug(&route));
            let target_sel = target.clone();
            let target_style = target.clone();
            let target_rail = target.clone();
            let target_text = target.clone();

            let badge_view = badge.map(sidebar_badge);

            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                        (state.active_route() == target_sel).then_some(AriaCurrent::Page)
                    }))
                    .with(focusable_mod())
                    .with(link_href_modifier(href))
                    .style(move || {
                        let theme = use_theme();
                        let is_active = state.active_route() == target_style;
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
                                .gap(8.0)
                                .radius(6.0)
                                .bg(bg)
                                .margin(0.0),
                            &theme,
                            is_active,
                        )
                    })
                    .on_press(move |_| {
                        navigate_to(state, target.clone());
                    })
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0)
                                    .flex_grow(1.0)
                                    .min_width_px(0.0),
                            )
                            .child((depth > 0).then(move || {
                                Node::new().style(move || {
                                    let theme = use_theme();
                                    let is_active = state.active_route() == target_rail;
                                    let rail_color = if is_active {
                                        accent_indicator(&theme)
                                    } else {
                                        ColorRgba::TRANSPARENT
                                    };
                                    TypedStyle::new()
                                        .width_px(2.0)
                                        .height_px(14.0)
                                        .flex_shrink(0.0)
                                        .radius(2.0)
                                        .bg(rail_color)
                                })
                            }))
                            .child(Text(title).style(move || {
                                let theme = use_theme();
                                let is_active = state.active_route() == target_text;
                                let fg = if is_active {
                                    theme.text.link
                                } else {
                                    theme.text.secondary
                                };
                                let weight = if is_active { 600 } else { 400 };
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(weight)
                                    .color(fg)
                            })),
                    )
                    .child(badge_view),
            )
        }
        NavNode::ExternalLink {
            title, href, badge, ..
        } => {
            let badge_view = badge.map(sidebar_badge);
            AnyView::new(
                UiLink::new(href)
                    .nv_style(move || {
                        let theme = use_theme();
                        Some(with_subtle_nav_states(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .padding_xy(10.0, 6.0)
                                .radius(6.0),
                            &theme,
                            false,
                        ))
                    })
                    .children((
                        Text(format!("{title} ↗")).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .color(theme.text.secondary)
                        }),
                        badge_view,
                    )),
            )
        }
        NavNode::Folder {
            title,
            slug,
            index_route,
            badge,
            children,
            ..
        } => {
            let mapped_index_route = index_route
                .as_deref()
                .map(|r| config.docs_route_for_content(r));
            let index_href = mapped_index_route
                .as_ref()
                .map(|r| config.resolve_href(r.as_str()));

            let folder_tid = format!("docs-sidebar-folder-{slug}");
            let toggle_tid = format!("docs-nav-toggle-{slug}");
            let slug_for_toggle = slug.clone();
            let slug_for_exp = slug.clone();
            let slug_for_chev = slug.clone();
            let slug_for_vis = slug;
            let badge_view = badge.map(sidebar_badge);

            let chevron = Text(move || {
                if state.is_folder_collapsed(&slug_for_chev) {
                    "▸"
                } else {
                    "▾"
                }
            })
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(12.0)
                    .color(theme.text.secondary)
            });

            let header_row: AnyView = if let (Some(route), Some(href)) =
                (mapped_index_route, index_href)
            {
                let route_sel = route.clone();
                let route_style = route.clone();
                let route_fg = route.clone();
                AnyView::new(
                    Node::new()
                        .test_id(folder_tid)
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(2.0),
                        )
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                                    (state.active_route() == route_sel).then_some(AriaCurrent::Page)
                                }))
                                .with(focusable_mod())
                                .with(link_href_modifier(href))
                                .style(move || {
                                    let theme = use_theme();
                                    let is_active = state.active_route() == route_style;
                                    let title_bg = if is_active {
                                        theme.status.accent.subtle
                                    } else {
                                        ColorRgba::TRANSPARENT
                                    };
                                    with_subtle_nav_states(
                                        TypedStyle::new()
                                            .flex_grow(1.0)
                                            .min_width_px(0.0)
                                            .flex_row()
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .padding_xy(10.0, 6.0)
                                            .gap(6.0)
                                            .radius(6.0)
                                            .bg(title_bg),
                                        &theme,
                                        is_active,
                                    )
                                })
                                .on_press(move |_| {
                                    navigate_to(state, route.clone());
                                })
                                .child(Text(title.clone()).style(move || {
                                    let theme = use_theme();
                                    let is_active = state.active_route() == route_fg;
                                    let header_fg = if is_active {
                                        theme.text.link
                                    } else {
                                        theme.text.primary
                                    };
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .font_weight(600)
                                        .color(header_fg)
                                }))
                                .child(badge_view),
                        )
                        .child(
                            Node::new()
                                .test_id(toggle_tid)
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label(format!("Toggle {title} section"))
                                        .expanded(move || {
                                            Some(if state.is_folder_collapsed(&slug_for_exp) {
                                                AriaTriState::False
                                            } else {
                                                AriaTriState::True
                                            })
                                        }),
                                )
                                .with(focusable_mod())
                                .style(move || {
                                    let theme = use_theme();
                                    with_subtle_nav_states(
                                        TypedStyle::new()
                                            .padding_xy(8.0, 6.0)
                                            .radius(6.0)
                                            .flex_shrink(0.0)
                                            .justify_content(FlexJustify::Center)
                                            .align_items(FlexAlign::Center),
                                        &theme,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    state.toggle_folder(&slug_for_toggle);
                                })
                                .child(chevron),
                        ),
                )
            } else {
                AnyView::new(
                    Node::new()
                        .test_id(folder_tid)
                        .style(TypedStyle::new().width_pct(100.0))
                        .child(
                            Node::new()
                                .test_id(toggle_tid)
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Button)
                                        .label(format!("Toggle {title} section"))
                                        .expanded(move || {
                                            Some(if state.is_folder_collapsed(&slug_for_exp) {
                                                AriaTriState::False
                                            } else {
                                                AriaTriState::True
                                            })
                                        }),
                                )
                                .with(focusable_mod())
                                .style(move || {
                                    let theme = use_theme();
                                    with_subtle_nav_states(
                                        TypedStyle::new()
                                            .width_pct(100.0)
                                            .flex_row()
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .padding_xy(10.0, 6.0)
                                            .gap(8.0)
                                            .radius(6.0)
                                            .bg(ColorRgba::TRANSPARENT),
                                        &theme,
                                        false,
                                    )
                                })
                                .on_press(move |_| {
                                    state.toggle_folder(&slug_for_toggle);
                                })
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::new()
                                                .flex_row()
                                                .align_items(FlexAlign::Center)
                                                .gap(6.0)
                                                .flex_grow(1.0)
                                                .min_width_px(0.0),
                                        )
                                        .child(Text(title).style(move || {
                                            let theme = use_theme();
                                            TypedStyle::new()
                                                .font_size(theme.typography.ui.size)
                                                .font_weight(600)
                                                .color(theme.text.primary)
                                        }))
                                        .child(badge_view),
                                )
                                .child(chevron),
                        ),
                )
            };

            let child_depth = depth + 1;
            let children_view = Show::new(
                move || !state.is_folder_collapsed(&slug_for_vis),
                move || {
                    let sub_views: Vec<AnyView> = children
                        .iter()
                        .cloned()
                        .map(|child| AnyView::new(SidebarNodeView::new(child, child_depth)))
                        .collect();
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .padding_insets(EdgeInsets { top: 2.0, right: 0.0, bottom: 4.0, left: 14.0 })
                                .gap(6.0),
                        )
                        .child(Node::new().style(move || {
                            let theme = use_theme();
                            TypedStyle::new().width_px(1.0).flex_shrink(0.0).bg(theme.border.default)
                        }))
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(2.0))
                                .children(sub_views),
                        )
                },
            );

            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0).padding_y(2.0))
                    .child(header_row)
                    .child(children_view),
            )
        }
    }
}

fn sidebar_badge(badge_text: String) -> impl View {
    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .padding_xy(6.0, 1.0)
                .radius(999.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.default)
        })
        .child(Text(badge_text).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .font_weight(600)
                .color(theme.status.info.text)
        }))
}
