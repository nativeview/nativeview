//! Adaptive single-row top navbar (`AriaRole::Banner`, 44pt): brand mark, collapsible desktop
//! sidebar toggle (`⌘\`), section tabs with sliding indicator, compact language menu, `⌘K` search
//! trigger, workbench/appearance popover, and GitHub link.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify};
use nativeview_motion::projection::LayoutGroup;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, AriaTriState, CursorKind};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    external_link_modifier, link_href_modifier, use_platform_key_style, use_safe_area_insets,
    use_theme, ModFlags, PhysicalKeyCode, SafeAreaEdges, ShortcutHint, ShortcutSpec, ThemeMode,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Show, Text, View};

use crate::config::DocsNavSection;
use crate::primitives::LanguageMenu;
use crate::render::focusable_mod;
use crate::route::DocsRoute;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{
    above_indicator, active_fill, control, count_badge, icon, layer_state, press_ms, quiet_row,
    row_radius, sliding_fill, surface, text, COMPACT_MAX_PX, DESKTOP_MIN_PX, NAVBAR_HEIGHT,
    NAV_TAB_LAYOUT_ID,
};

/// One section tab (`docs-section-<id>`): quiet text, primary when active, sitting on the shared
/// [`NAV_TAB_LAYOUT_ID`] highlight that glides between tabs.
fn section_tab(state: DocsState, sec: DocsNavSection) -> AnyView {
    let (route, href) = state.with_untracked(|s| {
        let r = s.localized_public_route(&sec.default_route);
        let h = s.config.resolve_href(r.as_str());
        (r, h)
    });
    let is_active = state.is_section_active_signal(&sec.id);
    AnyView::new(
        Node::new()
            .test_id(format!("docs-section-{}", sec.id))
            .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                is_active.get().then_some(AriaCurrent::Page)
            }))
            .with(focusable_mod())
            .with(link_href_modifier(href))
            .style(move || quiet_row(&use_theme()).padding_xy(8.0, 4.0).gap(6.0))
            .on_press(move |_| navigate_to(state, route.clone()))
            .child(Show::new(
                move || is_active.get(),
                || {
                    sliding_fill(NAV_TAB_LAYOUT_ID, |t| {
                        TypedStyle::new().bg(active_fill(t)).radius(row_radius(t))
                    })
                },
            ))
            .child(Text(sec.label).style(move || {
                let theme = use_theme();
                let color = if is_active.get() {
                    theme.text.primary
                } else {
                    theme.text.secondary
                };
                above_indicator(text(14.0 * theme.text_scale, 500, color))
            }))
            .child(
                sec.badge
                    .filter(|b| nativeview_mdx::is_allowed_badge(b))
                    .map(|b| Node::new().style(above_indicator(TypedStyle::new())).child(count_badge(b))),
            ),
    )
}

#[component]
fn SectionTabs(sections: Vec<DocsNavSection>) -> impl View {
    let state = use_docs_state();
    LayoutGroup::provide("docs-navbar-sections");
    Match::new(
        move || state.locale(),
        move |_: &String| {
            let tabs: Vec<AnyView> = sections
                .iter()
                .cloned()
                .map(|sec| section_tab(state, sec))
                .collect();
            Node::new()
                .test_id("docs-section-tabs")
                .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
                .aria(AriaProps::new().role(AriaRole::Navigation).label("Documentation sections"))
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(2.0))
                .children(tabs)
        },
    )
}

/// Compact mobile-only theme toggle (desktop/tablet uses the Workbench Appearance control).
fn mobile_theme_toggle(state: DocsState) -> impl View {
    Node::new()
        .test_id("docs-theme-toggle")
        .show_on(MediaQuery::max_width(COMPACT_MAX_PX))
        .aria(AriaProps::new().role(AriaRole::Button).label("Toggle color theme"))
        .with(focusable_mod())
        .style(move || {
            quiet_row(&use_theme())
                .justify_content(FlexJustify::Center)
                .width_px(28.0)
                .height_px(28.0)
                .flex_shrink(0.0)
        })
        .on_press(move |_| {
            let next = if state.theme().is_dark() {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
            state.set_theme_mode(next);
        })
        .child(Show::new(
            move || state.theme().is_dark(),
            || icon(icons::SUN, 15.0, |t| t.text.secondary),
        ))
        .child(Show::new(
            move || !state.theme().is_dark(),
            || icon(icons::MOON, 15.0, |t| t.text.secondary),
        ))
}

fn search_trigger(state: DocsState) -> impl View {
    let spec = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK);
    let platform = use_platform_key_style();
    let mut shortcut_hint = String::with_capacity(8);
    spec.format_into(platform, &mut shortcut_hint);
    let aria_label = format!("Search {shortcut_hint} — documentation");

    Node::new()
        .debug_id("docs-search-trigger")
        .test_id("docs-search-trigger")
        .aria(AriaProps::new().role(AriaRole::Button).label(aria_label))
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            control(&theme, surface::sidebar(&theme))
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .width_px(176.0)
                .height_px(28.0)
                .padding_xy(12.0, 0.0)
                .radius(row_radius(&theme))
                .at(
                    MediaQuery::max_width(DESKTOP_MIN_PX - 1),
                    RowPatch::new()
                        .width_px(28.0)
                        .padding(0.0)
                        .justify_content(FlexJustify::Center)
                        .gap(0.0),
                )
        })
        .on_press(move |_| state.open_search())
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                .child(icon(icons::SEARCH, 14.0, |t| t.text.secondary))
                .child(Text(move || state.ui_strings().search_button).show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).style(move || {
                    let theme = use_theme();
                    text(theme.typography.label.size, 400, theme.text.secondary)
                })),
        )
        .child(
            Node::new().show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).child(
                ShortcutHint::new(spec)
                    .test_id("docs-search-shortcut-kbd")
                    .nv_style(move || {
                        let theme = use_theme();
                        Some(
                            text(theme.typography.caption.size, 500, theme.text.secondary)
                                .padding_xy(4.0, 0.5)
                                .radius(4.0)
                                .bg(surface::elevated(&theme))
                                .border(1.0, theme.border.default),
                        )
                    }),
            ),
        )
}

/// Top navigation bar rendered across all viewports.
#[component]
pub fn DocsNavbar(
    /// Show the workbench popover button (`false` when embedded inside a host app's theme shell).
    #[prop(default = true)]
    show_workbench: bool,
    /// Hide docs-owned theme toggle when inheriting the surrounding host app's `ThemeProvider`.
    #[prop(default = false)]
    inherit_theme: bool,
    /// Show sidebar toggle buttons (`false` when the shell hides the sidebar).
    #[prop(default = true)]
    show_sidebar: bool,
) -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let site_title = config.site_title.clone();
    let brand_mark = config.brand_mark.clone();
    let home_route = config.branding.home_route.clone().unwrap_or_else(DocsRoute::root);
    let home_href = config.resolve_href(home_route.as_str());
    let sections = config.sections.clone();

    let menu_toggle = Node::new()
        .test_id("docs-mobile-menu-toggle")
        .debug_id("docs-mobile-menu-toggle")
        .show_on(MediaQuery::max_width(DESKTOP_MIN_PX - 1))
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label("Toggle navigation sidebar")
                .controls("docs-sidebar-drawer")
                .expanded(move || {
                    Some(if state.mobile_drawer_open() { AriaTriState::True } else { AriaTriState::False })
                }),
        )
        .with(focusable_mod())
        .style(move || {
            quiet_row(&use_theme())
                .justify_content(FlexJustify::Center)
                .width_px(28.0)
                .height_px(28.0)
                .flex_shrink(0.0)
        })
        .on_press(move |_| state.toggle_mobile_drawer())
        .child(icon(icons::MENU, 16.0, |t| t.text.primary));

    let sidebar_toggle = Show::new(
        move || state.current_custom_page().is_none(),
        move || {
            Node::new()
                .test_id("docs-sidebar-toggle")
                .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label("Toggle navigation sidebar (Command Backslash)")
                        .controls("docs-sidebar-desktop")
                        .expanded(move || {
                            Some(if state.sidebar_collapsed() {
                                AriaTriState::False
                            } else {
                                AriaTriState::True
                            })
                        }),
                )
                .with(focusable_mod())
                .style(move || {
                    let theme = use_theme();
                    if state.sidebar_collapsed() {
                        quiet_row(&theme)
                            .justify_content(FlexJustify::Center)
                            .width_px(28.0)
                            .height_px(28.0)
                            .flex_shrink(0.0)
                    } else {
                        let hover = theme.state.active;
                        let pressed = layer_state(&theme, theme.state.active, theme.state.hover);
                        let focus = theme.border.focus;
                        TypedStyle::new()
                            .position_relative()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .width_px(28.0)
                            .height_px(28.0)
                            .flex_shrink(0.0)
                            .radius(row_radius(&theme))
                            .bg(theme.state.hover)
                            .cursor(CursorKind::Pointer)
                            .transition_colors()
                            .duration_ms(press_ms(&theme))
                            .ease_out()
                            .on_hover_with(|p| p.bg(hover))
                            .on_active_with(|p| p.bg(pressed))
                            .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
                    }
                })
                .on_press(move |_| state.toggle_sidebar())
                .child(icon(icons::PANEL_LEFT, 15.0, move |t| {
                    if state.sidebar_collapsed() {
                        t.text.secondary
                    } else {
                        t.text.primary
                    }
                }))
        },
    );

    let brand_label = if brand_mark.is_empty() {
        format!("{site_title} home")
    } else {
        format!("{brand_mark} — {site_title} home")
    };
    let brand = Node::new()
        .test_id("docs-brand-link")
        .aria(AriaProps::new().role(AriaRole::Link).label(brand_label))
        .with(focusable_mod())
        .with(link_href_modifier(home_href))
        .style(move || quiet_row(&use_theme()).gap(8.0).padding_xy(5.0, 3.0).flex_shrink(0.0))
        .on_press(move |_| navigate_to(state, home_route.clone()))
        .child((!brand_mark.is_empty()).then(|| {
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .height_px(22.0)
                        .min_width_px(22.0)
                        .padding_xy(5.0, 0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .radius(row_radius(&theme))
                        .bg(theme.text.primary)
                })
                .child(Text(brand_mark).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 600, surface::reading(&theme))
                }))
        }))
        .child(Text(site_title.clone()).test_id("docs-brand-title").show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).style(move || {
            let theme = use_theme();
            text(14.0 * theme.text_scale, 600, theme.text.primary).letter_spacing(-0.2)
        }));

    let locale_switcher = (config.locales.len() > 1).then(|| {
        let locales = config.locales.clone();
        let pills: Vec<AnyView> = locales
            .into_iter()
            .map(|loc| {
                let code = loc.code.clone();
                let code_active = code.clone();
                let code_press = code.clone();
                let label = code.to_ascii_uppercase();
                let a11y = format!("Switch language to {}", loc.native_label);
                AnyView::new(
                    Node::new()
                        .test_id(format!("docs-locale-{}", loc.code))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(a11y)
                                .pressed(move || {
                                    Some(if state.locale().eq_ignore_ascii_case(&code_active) {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }),
                        )
                        .with(focusable_mod())
                        .style(move || {
                            let theme = use_theme();
                            let active = state.locale().eq_ignore_ascii_case(&code);
                            let bg = if active {
                                active_fill(&theme)
                            } else {
                                surface::sidebar(&theme)
                            };
                            control(&theme, bg)
                                .height_px(26.0)
                                .padding_xy(7.0, 0.0)
                                .at(MediaQuery::max_width(379), RowPatch::new().padding_xy(5.0, 0.0))
                        })
                        .on_press(move |_| state.switch_locale(&code_press))
                        .child(Text(label).style(move || {
                            let theme = use_theme();
                            text(theme.typography.caption.size, 600, theme.text.primary)
                        })),
                )
            })
            .collect();
        Node::new()
            .test_id("docs-locale-switcher")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Group)
                    .label(move || state.ui_strings().locale_switcher_label),
            )
            .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(3.0))
            .children(pills)
    });

    let github = config.github_repo_url.clone().map(|repo_url| {
        let ext = external_link_modifier(&repo_url);
        Node::new()
            .test_id("docs-github-link")
            .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
            .aria(AriaProps::new().role(AriaRole::Link).label("GitHub repository"))
            .with(focusable_mod())
            .with(link_href_modifier(repo_url))
            .with(ext)
            .style(move || quiet_row(&use_theme()).justify_content(FlexJustify::Center).width_px(28.0).height_px(28.0))
            .child(icon(icons::GITHUB, 16.0, |t| t.text.secondary))
    });

    Node::new()
        .test_id("docs-navbar")
        .aria(AriaProps::new().role(AriaRole::Banner).label(format!("{site_title} navigation")))
        .style(move || {
            let theme = use_theme();
            let safe = use_safe_area_insets().masked(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL);
            TypedStyle::new()
                .width_pct(100.0)
                .min_height_px(theme.scaled_control_px(NAVBAR_HEIGHT) + safe.top)
                .flex_shrink(0.0)
                .flex_row()
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .padding_insets(safe.add_to_edge_insets(EdgeInsets::symmetric(6.0, 14.0)))
                .gap(12.0)
                .bg(surface::elevated(&theme))
                .z_index(50)
                .at(
                    MediaQuery::max_width(COMPACT_MAX_PX),
                    RowPatch::new()
                        .padding_insets(safe.add_to_edge_insets(EdgeInsets::symmetric(5.0, 10.0)))
                        .gap(6.0),
                )
                .at(
                    MediaQuery::max_width(379),
                    RowPatch::new()
                        .padding_insets(safe.add_to_edge_insets(EdgeInsets::symmetric(5.0, 8.0)))
                        .gap(4.0),
                )
        })
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0).min_width_px(0.0))
                .child(show_sidebar.then_some(menu_toggle))
                .child(brand)
                .child(show_sidebar.then_some(sidebar_toggle))
                .child((!sections.is_empty()).then(|| {
                    Node::new()
                        .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new().width_px(1.0).height_px(16.0).margin_x(6.0).bg(theme.border.default)
                        })
                }))
                .child((!sections.is_empty()).then(|| SectionTabs::new(sections))),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0)
                        .flex_shrink(0.0)
                        .at(MediaQuery::max_width(379), RowPatch::new().gap(4.0)),
                )
                .child(locale_switcher)
                .child(LanguageMenu::new())
                .child(search_trigger(state))
                .child((!inherit_theme).then(|| mobile_theme_toggle(state)))
                .child(show_workbench.then(super::DocsWorkbench::new))
                .child(github),
        )
}
