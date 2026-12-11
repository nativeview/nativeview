//! Top navbar (`AriaRole::Banner`): brand, section tabs with a sliding indicator, `⌘K` search
//! trigger, SDK language menu, Auto / Light / Dark segmented theme control, and a quiet
//! repository link.

use nativeview_abi::{EdgeInsets, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::projection::LayoutGroup;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, AriaTriState, CursorKind};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    external_link_modifier, link_href_modifier, use_safe_area_insets, use_theme, ModFlags,
    PhysicalKeyCode, SafeAreaEdges, ShortcutHint, ShortcutSpec, Theme, ThemeMode,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use crate::config::DocsNavSection;
use crate::primitives::LanguageMenu;
use crate::render::focusable_mod;
use crate::route::DocsRoute;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{
    above_indicator, active_fill, control, count_badge, icon, quiet_row, sliding_fill, surface,
    text, control_radius, row_radius, COMPACT_MAX_PX, DESKTOP_MIN_PX, NAVBAR_HEIGHT,
    NAV_TAB_LAYOUT_ID, THEME_ACTIVE_LAYOUT_ID,
};

fn is_section_active(state: DocsState, id: &str) -> bool {
    let active = state.active_route();
    state.with_untracked(|s| s.config.active_section_for(active.as_str()).is_some_and(|sec| sec.id == id))
}

/// One section tab (`docs-section-<id>`): quiet text, primary when active, sitting on the shared
/// [`NAV_TAB_LAYOUT_ID`] highlight that glides between tabs.
fn section_tab(state: DocsState, sec: DocsNavSection) -> AnyView {
    let href = state.config().resolve_href(&sec.default_route);
    let route = DocsRoute::new(&sec.default_route);
    let (id_aria, id_fill, id_text) = (sec.id.clone(), sec.id.clone(), sec.id.clone());
    AnyView::new(
        Node::new()
            .test_id(format!("docs-section-{}", sec.id))
            .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                is_section_active(state, &id_aria).then_some(AriaCurrent::Page)
            }))
            .with(focusable_mod())
            .with(link_href_modifier(href))
            .style(move || quiet_row(&use_theme()).padding_xy(10.0, 6.0).gap(6.0))
            .on_press(move |_| navigate_to(state, route.clone()))
            .child(Show::new(
                move || is_section_active(state, &id_fill),
                || {
                    sliding_fill(NAV_TAB_LAYOUT_ID, |t| {
                        TypedStyle::new().bg(active_fill(t)).radius(row_radius(t))
                    })
                },
            ))
            .child(Text(sec.label).style(move || {
                let theme = use_theme();
                let color = if is_section_active(state, &id_text) {
                    theme.text.primary
                } else {
                    theme.text.secondary
                };
                above_indicator(text(theme.typography.ui.size, 500, color))
            }))
            .child(sec.badge.map(|b| Node::new().style(above_indicator(TypedStyle::new())).child(count_badge(b)))),
    )
}

#[component]
fn SectionTabs(sections: Vec<DocsNavSection>) -> impl View {
    let state = use_docs_state();
    LayoutGroup::provide("docs-navbar-sections");
    let tabs: Vec<AnyView> = sections.into_iter().map(|sec| section_tab(state, sec)).collect();
    Node::new()
        .test_id("docs-section-tabs")
        .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
        .aria(AriaProps::new().role(AriaRole::Navigation).label("Documentation sections"))
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(2.0))
        .children(tabs)
}

/// One segment of the Auto / Light / Dark control (`role="button"` + `aria-pressed`).
#[component]
fn ThemeModeOption(mode: ThemeMode) -> impl View {
    let state = use_docs_state();
    let (hint, label, glyph) = match mode {
        ThemeMode::System => ("Follow the system theme", "Auto", icons::MONITOR),
        ThemeMode::Light => ("Light theme", "Light", icons::SUN),
        ThemeMode::Dark => ("Dark theme", "Dark", icons::MOON),
    };
    let selected = move || state.theme_mode() == mode;
    let color = move |theme: &Theme| {
        if selected() { theme.text.primary } else { theme.text.secondary }
    };
    Node::new()
        .test_id(format!("docs-theme-mode-{}", mode.as_str()))
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(hint)
                .pressed(move || Some(if selected() { AriaTriState::True } else { AriaTriState::False })),
        )
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            let hover = theme.text.primary;
            let focus = theme.border.focus;
            TypedStyle::new()
                .position_relative()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(8.0, 4.0)
                .radius(row_radius(&theme))
                .cursor(CursorKind::Pointer)
                .color(color(&theme))
                .on_hover_with(|p| p.color(hover))
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
                .at(MediaQuery::max_width(COMPACT_MAX_PX), RowPatch::new().padding_insets(EdgeInsets::symmetric(5.0, 6.0)))
        })
        .on_press(move |_| state.set_theme_mode(mode))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Enter" | " " | "Space") {
                cx.stop_propagation();
                state.set_theme_mode(mode);
            }
        })
        .child(Show::new(selected, || {
            // Selection reads as a lifted segment; its 1px edge keeps a 3:1 boundary (WCAG 1.4.11).
            sliding_fill(THEME_ACTIVE_LAYOUT_ID, |t| {
                TypedStyle::new()
                    .bg(surface::elevated(t))
                    .border(1.0, t.border.strong)
                    .radius(row_radius(t))
            })
        }))
        .child(Node::new().style(above_indicator(TypedStyle::new().flex_row())).child(icon(glyph, 14.0, move |t| color(t))))
        .child(Text(label).show_on(MediaQuery::min_width(DESKTOP_MIN_PX + 200)).style(move || {
            let theme = use_theme();
            above_indicator(text(theme.typography.label.size, 500, color(&theme)))
        }))
}

#[component]
fn ThemeModeControl() -> impl View {
    LayoutGroup::provide("docs-navbar-theme");
    let options: Vec<AnyView> = ThemeMode::ALL
        .into_iter()
        .map(|mode| AnyView::new(ThemeModeOption::new(mode)))
        .collect();
    Node::new()
        .test_id("docs-theme-mode")
        .aria(AriaProps::new().role(AriaRole::Group).label("Color theme"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .gap(2.0)
                .padding(2.0)
                .radius(control_radius(&theme))
                .bg(surface::sidebar(&theme))
                .border(1.0, theme.border.subtle)
        })
        .children(options)
}

fn search_trigger(state: DocsState) -> impl View {
    Node::new()
        .debug_id("docs-search-trigger")
        .test_id("docs-search-trigger")
        .aria(AriaProps::new().role(AriaRole::Button).label("Search documentation (Command K)"))
        .with(focusable_mod())
        .style(move || {
            let theme = use_theme();
            control(&theme, surface::sidebar(&theme))
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .width_px(248.0)
                .height_px(34.0)
                .padding_xy(10.0, 0.0)
                .at(
                    MediaQuery::max_width(DESKTOP_MIN_PX - 1),
                    RowPatch::new().width_px(34.0).padding_insets(EdgeInsets::symmetric(0.0, 0.0)),
                )
        })
        .on_press(move |_| state.open_search())
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0))
                .child(icon(icons::SEARCH, 15.0, |t| t.text.secondary))
                .child(Text("Search documentation…").show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).style(move || {
                    let theme = use_theme();
                    text(theme.typography.ui.size, 400, theme.text.secondary)
                })),
        )
        .child(
            Node::new().show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).child(
                ShortcutHint::new(ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK))
                    .test_id("docs-search-shortcut-kbd")
                    .nv_style(move || {
                        let theme = use_theme();
                        Some(
                            text(theme.typography.caption.size, 500, theme.text.secondary)
                                .padding_xy(5.0, 1.0)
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
pub fn DocsNavbar() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let site_title = config.site_title.clone();
    let brand_mark = config.brand_mark.clone();
    let home_href = config.resolve_href("/");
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
                .width_px(34.0)
                .height_px(34.0)
                .flex_shrink(0.0)
        })
        .on_press(move |_| state.toggle_mobile_drawer())
        .child(icon(icons::MENU, 18.0, |t| t.text.primary));

    let brand = Node::new()
        .test_id("docs-brand-link")
        .aria(AriaProps::new().role(AriaRole::Link).label(format!("{site_title} home")))
        .with(focusable_mod())
        .with(link_href_modifier(home_href))
        .style(move || quiet_row(&use_theme()).gap(10.0).padding_xy(6.0, 4.0).flex_shrink(0.0))
        .on_press(move |_| navigate_to(state, DocsRoute::root()))
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .height_px(24.0)
                        .min_width_px(24.0)
                        .padding_xy(5.0, 0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .radius(row_radius(&theme))
                        .bg(theme.text.primary)
                })
                .child(Text(brand_mark).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 700, surface::reading(&theme))
                })),
        )
        .child(Text(site_title.clone()).test_id("docs-brand-title").show_on(MediaQuery::min_width(DESKTOP_MIN_PX)).style(move || {
            let theme = use_theme();
            text(theme.typography.body.size, 600, theme.text.primary).letter_spacing(-0.2)
        }));

    let github = config.github_repo_url.clone().map(|repo_url| {
        let ext = external_link_modifier(&repo_url);
        Node::new()
            .test_id("docs-github-link")
            .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
            .aria(AriaProps::new().role(AriaRole::Link).label("GitHub repository"))
            .with(focusable_mod())
            .with(link_href_modifier(repo_url))
            .with(ext)
            .style(move || quiet_row(&use_theme()).justify_content(FlexJustify::Center).width_px(34.0).height_px(34.0))
            .child(icon(icons::GITHUB, 18.0, |t| t.text.secondary))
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
                .padding_insets(safe.add_to_edge_insets(EdgeInsets::symmetric(8.0, 16.0)))
                .gap(16.0)
                .bg(surface::elevated(&theme))
                .z_index(50)
                .at(
                    MediaQuery::max_width(COMPACT_MAX_PX),
                    RowPatch::new()
                        .padding_insets(safe.add_to_edge_insets(EdgeInsets::symmetric(6.0, 10.0)))
                        .gap(8.0),
                )
        })
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0).min_width_px(0.0))
                .child(menu_toggle)
                .child(brand)
                .child((!sections.is_empty()).then(|| {
                    Node::new()
                        .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new().width_px(1.0).height_px(18.0).margin_x(8.0).bg(theme.border.default)
                        })
                }))
                .child((!sections.is_empty()).then(|| SectionTabs::new(sections))),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0).flex_shrink(0.0))
                .child(search_trigger(state))
                .child(LanguageMenu::new())
                .child(ThemeModeControl::new())
                .child(super::DocsWorkbench::new())
                .child(github),
        )
}
