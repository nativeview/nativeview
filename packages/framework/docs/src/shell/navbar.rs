//! Sticky top navbar (`accessibility_role: "banner"`) with brand, sections, `⌘K` search,
//! roving-focus 3-state theme control, and compact `< 640px` mobile spacing.

use nativeview_abi::EdgeInsets;
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    accent_indicator, tab_colors, with_pressable_states, with_subtle_nav_states, FocusableEntry,
    ModFlags, Orientation, PhysicalKeyCode, RovingFocus, ShortcutHint, ShortcutSpec, ThemeMode,
};

use crate::route::DocsRoute;
use crate::state::{navigate_to, use_docs_state};

/// One segment of the System / Light / Dark theme control (`role="radio"`) with WAI-ARIA roving
/// focus (`ArrowLeft`/`ArrowRight`/`Home`/`End`) and declarative hover/active/focus-visible rules.
#[component]
fn ThemeModeOption(mode: ThemeMode, selected: bool) -> Element {
    let mut state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let c = tab_colors(&theme, selected, false);
    let hint = match mode {
        ThemeMode::System => "Follow the system theme",
        ThemeMode::Light => "Light theme",
        ThemeMode::Dark => "Dark theme",
    };
    let compact_label = match mode {
        ThemeMode::System => "Sys",
        ThemeMode::Light => "Light",
        ThemeMode::Dark => "Dark",
    };
    let option_style = with_pressable_states(
        TypedStyle::new()
            .padding_xy(8.0, 4.0)
            .radius(6.0)
            .bg(c.bg)
            .border(1.0, c.border)
            .at(
                MediaQuery::max_width(639),
                RowPatch::new().padding_insets(EdgeInsets::symmetric(4.0, 6.0)),
            ),
        &theme,
        c.bg,
        false,
    );

    rsx! {
        pressable {
            test_id: "docs-theme-mode-{mode.as_str()}",
            accessibility_role: "radio",
            accessibility_label: "{hint}",
            aria_checked: if selected { "true" } else { "false" },
            tab_index: if selected { 0 } else { -1 },
            nv_style: option_style,
            onpress: move |_| state.write().set_theme_mode(mode),
            onkeydown: move |ev: KeyEvent| {
                let key_data = ev.data();
                let key = key_data.key.as_str();
                match key {
                    "Enter" | " " | "Space" => {
                        ev.stop_propagation();
                        state.write().set_theme_mode(mode);
                    }
                    "ArrowLeft" | "ArrowRight" | "Home" | "End" => {
                        let items: Vec<FocusableEntry> = ThemeMode::ALL
                            .iter()
                            .map(|m| FocusableEntry::new(m.as_str()))
                            .collect();
                        let mut roving = RovingFocus::with_items(Orientation::Horizontal, items);
                        let current_mode = state.read().theme_mode();
                        let _ = roving.set_active_id(current_mode.as_str());
                        if let Some(next_idx) = roving.handle_key(key)
                            && let Some(&next_mode) = ThemeMode::ALL.get(next_idx)
                        {
                            ev.stop_propagation();
                            state.write().set_theme_mode(next_mode);
                        }
                    }
                    _ => {}
                }
            },
            if mode == ThemeMode::System {
                text {
                    nv_show_on: ShowOn(MediaQuery::min_width(640)),
                    nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(600).color(c.fg),
                    "{mode.label()}"
                }
                text {
                    nv_show_on: ShowOn(MediaQuery::max_width(639)),
                    nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(600).color(c.fg),
                    "{compact_label}"
                }
            } else {
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .font_weight(600)
                        .color(c.fg)
                        .at(MediaQuery::max_width(639), RowPatch::new().font_size(theme.typography.caption.size)),
                    "{compact_label}"
                }
            }
        }
    }
}

/// Sticky top navigation bar rendered across all viewports.
#[component]
pub fn DocsNavbar() -> Element {
    let mut state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let theme_mode = snap.theme_mode();
    let drawer_open = snap.mobile_drawer_open;
    let active_route = snap.active_route.as_str().to_string();
    let site_title = snap.config.site_title.clone();
    let brand_mark = snap.config.brand_mark.clone();
    let home_href = snap.config.resolve_href("/");
    let github_url = snap.config.github_repo_url.clone();
    let active_section_id = snap
        .config
        .active_section_for(&active_route)
        .map(|s| s.id.clone());
    let sections: Vec<_> = snap
        .config
        .sections
        .iter()
        .map(|s| {
            let is_active = active_section_id.as_deref() == Some(s.id.as_str());
            let href = snap.config.resolve_href(&s.default_route);
            (
                s.id.clone(),
                s.label.clone(),
                s.default_route.clone(),
                href,
                s.badge.clone(),
                is_active,
            )
        })
        .collect();
    drop(snap);

    let menu_label = if drawer_open { "Close" } else { "Menu" };
    let menu_expanded = if drawer_open { "true" } else { "false" };

    let navbar_style = TypedStyle::new()
        .width_pct(100.0)
        .min_height_px(theme.scaled_control_px(56.0))
        .flex_shrink(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::Center)
        .padding_xy(16.0, 6.0)
        .gap(12.0)
        .bg(theme.surface.base)
        .z_index(50)
        .at(
            MediaQuery::max_width(639),
            RowPatch::new()
                .padding_insets(EdgeInsets::symmetric(0.0, 10.0))
                .gap(6.0),
        );

    let cluster_style = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .gap(12.0)
        .at(MediaQuery::max_width(639), RowPatch::new().gap(6.0));

    let right_cluster_style = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .gap(8.0)
        .at(MediaQuery::max_width(639), RowPatch::new().gap(6.0));

    let menu_btn_style = with_pressable_states(
        TypedStyle::new()
            .padding_xy(10.0, 6.0)
            .radius(6.0)
            .border(1.0, theme.border.default)
            .bg(theme.surface.subtle)
            .at(
                MediaQuery::max_width(639),
                RowPatch::new().padding_insets(EdgeInsets::symmetric(5.0, 8.0)),
            ),
        &theme,
        theme.surface.subtle,
        false,
    );

    let brand_style = with_subtle_nav_states(
        TypedStyle::new()
            .flex_row()
            .align_items(FlexAlign::Center)
            .gap(8.0)
            .padding_xy(4.0, 4.0)
            .radius(6.0),
        &theme,
        false,
    );

    let search_trigger_style = with_pressable_states(
        TypedStyle::new()
            .flex_row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::SpaceBetween)
            .gap(12.0)
            .padding_xy(10.0, 6.0)
            .radius(8.0)
            .bg(theme.surface.subtle)
            .border(1.0, theme.border.default)
            .at(
                MediaQuery::max_width(639),
                RowPatch::new()
                    .padding_insets(EdgeInsets::symmetric(5.0, 8.0))
                    .gap(4.0),
            ),
        &theme,
        theme.surface.subtle,
        false,
    );

    let github_style = with_pressable_states(
        TypedStyle::new()
            .padding_xy(10.0, 6.0)
            .radius(8.0)
            .bg(theme.surface.subtle)
            .border(1.0, theme.border.default),
        &theme,
        theme.surface.subtle,
        false,
    );

    rsx! {
        view {
            test_id: "docs-navbar",
            accessibility_role: "banner",
            accessibility_label: "{site_title} navigation",
            nv_style: navbar_style,

            // Left cluster: mobile drawer toggle + brand mark + section tabs
            view {
                nv_style: cluster_style,

                pressable {
                    id: "docs-mobile-menu-toggle",
                    test_id: "docs-mobile-menu-toggle",
                    nv_show_on: ShowOn(MediaQuery::max_width(959)),
                    accessibility_role: "button",
                    accessibility_label: "Toggle navigation sidebar",
                    aria_expanded: "{menu_expanded}",
                    aria_controls: "docs-sidebar-drawer",
                    nv_style: menu_btn_style,
                    onpress: move |_| {
                        state.write().toggle_mobile_drawer();
                    },
                    text {
                        nv_style: TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .font_weight(600)
                            .color(theme.text.primary)
                            .at(MediaQuery::max_width(639), RowPatch::new().font_size(theme.typography.label.size)),
                        "{menu_label}"
                    }
                }

                // Brand link
                pressable {
                    test_id: "docs-brand-link",
                    accessibility_role: "link",
                    accessibility_label: "{site_title} home",
                    nv_table: nativeview_ui::link_href_attr(home_href),
                    nv_style: brand_style,
                    onpress: move |_| {
                        navigate_to(state, DocsRoute::root());
                    },
                    view {
                        nv_style: TypedStyle::new()
                            .padding_xy(7.0, 3.0)
                            .radius(6.0)
                            .bg(theme.status.accent.subtle)
                            .border(1.0, theme.status.accent.border),
                        text {
                            nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(700).color(theme.text.link),
                            "{brand_mark}"
                        }
                    }
                    text {
                        test_id: "docs-brand-title",
                        nv_show_on: ShowOn(MediaQuery::min_width(960)),
                        nv_style: TypedStyle::new().font_size(theme.typography.body.size).font_weight(700).color(theme.text.primary),
                        "{site_title}"
                    }
                }

                // Desktop section tabs
                if !sections.is_empty() {
                    view {
                        test_id: "docs-section-tabs",
                        nv_show_on: ShowOn(MediaQuery::min_width(960)),
                        accessibility_role: "navigation",
                        accessibility_label: "Documentation sections",
                        nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0).margin(0.0),
                        for (sec_id, sec_label, sec_route, sec_href, sec_badge, is_active) in sections {
                            {
                                let bg = if is_active { theme.status.accent.subtle } else { ColorRgba::TRANSPARENT };
                                let fg = if is_active { theme.text.link } else { theme.text.secondary };
                                let border_c = if is_active { accent_indicator(&theme) } else { ColorRgba::TRANSPARENT };
                                let tid = format!("docs-section-{sec_id}");
                                let target_route = DocsRoute::new(&sec_route);
                                let sec_style = with_pressable_states(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(6.0)
                                        .padding_xy(10.0, 6.0)
                                        .radius(6.0)
                                        .bg(bg)
                                        .border(1.0, border_c),
                                    &theme,
                                    bg,
                                    false,
                                );
                                rsx! {
                                    pressable {
                                        key: "{sec_id}",
                                        test_id: "{tid}",
                                        accessibility_role: "link",
                                        nv_table: nativeview_ui::link_href_attr(sec_href),
                                        nv_style: sec_style,
                                        onpress: move |_| {
                                            navigate_to(state, target_route.clone());
                                        },
                                        text {
                                            nv_style: TypedStyle::new().font_size(theme.typography.ui.size).font_weight(500).color(fg),
                                            "{sec_label}"
                                        }
                                        if let Some(badge_txt) = sec_badge {
                                            view {
                                                nv_style: TypedStyle::new()
                                                    .padding_xy(5.0, 1.0)
                                                    .radius(999.0)
                                                    .bg(theme.surface.subtle)
                                                    .border(1.0, theme.border.default),
                                                text {
                                                    nv_style: TypedStyle::new().font_size(theme.typography.caption.size).font_weight(600).color(theme.status.info.text),
                                                    "{badge_txt}"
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

            // Right cluster: ⌘K search trigger pill, System/Light/Dark radiogroup, GitHub link
            view {
                nv_style: right_cluster_style,

                pressable {
                    id: "docs-search-trigger",
                    test_id: "docs-search-trigger",
                    accessibility_role: "button",
                    accessibility_label: "Search documentation (Command K)",
                    nv_style: search_trigger_style,
                    onpress: move |_| {
                        state.write().open_search();
                    },
                    text {
                        nv_show_on: ShowOn(MediaQuery::min_width(960)),
                        nv_style: TypedStyle::new().font_size(theme.typography.ui.size).color(theme.text.secondary),
                        "Search docs..."
                    }
                    text {
                        nv_show_on: ShowOn(MediaQuery::max_width(959)),
                        nv_style: TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .color(theme.text.secondary)
                            .at(MediaQuery::max_width(639), RowPatch::new().font_size(theme.typography.label.size)),
                        "Search"
                    }
                    view {
                        nv_show_on: ShowOn(MediaQuery::min_width(640)),
                        ShortcutHint {
                            spec: ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
                            test_id: Some("docs-search-shortcut-kbd".to_owned()),
                            nv_style: Some(
                                TypedStyle::new()
                                    .padding_xy(6.0, 2.0)
                                    .radius(4.0)
                                    .bg(theme.surface.base)
                                    .border(1.0, theme.border.default)
                                    .font_size(theme.typography.caption.size),
                            ),
                        }
                    }
                }

                view {
                    test_id: "docs-theme-mode",
                    accessibility_role: "radiogroup",
                    accessibility_label: "Color theme",
                    nv_style: TypedStyle::new()
                        .flex_row()
                        .gap(2.0)
                        .padding(2.0)
                        .radius(8.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default),
                    for mode in ThemeMode::ALL {
                        ThemeModeOption { key: "{mode.as_str()}", mode, selected: mode == theme_mode }
                    }
                }

                if let Some(repo_url) = github_url {
                    {
                        let ext_listeners = nativeview_ui::external_link_listeners(&repo_url);
                        rsx! {
                            pressable {
                                test_id: "docs-github-link",
                                nv_show_on: ShowOn(MediaQuery::min_width(960)),
                                accessibility_role: "link",
                                accessibility_label: "GitHub repository",
                                nv_table: nativeview_ui::link_href_attr(repo_url),
                                nv_style: github_style,
                                ..ext_listeners,
                                text {
                                    nv_style: TypedStyle::new().font_size(theme.typography.label.size).font_weight(600).color(theme.text.secondary),
                                    "GitHub"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
