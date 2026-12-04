//! Sticky top navbar (`AriaRole::Banner`) with brand, sections, `⌘K` search, roving-focus 3-state
//! theme control, and compact `< 640px` mobile spacing.

use nativeview_abi::{ColorRgba, EdgeInsets, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    accent_indicator, external_link_modifier, link_href_modifier, tab_colors, use_theme,
    with_pressable_states, with_subtle_nav_states, FocusableEntry, ModFlags, Orientation,
    PhysicalKeyCode, RovingFocus, ShortcutHint, ShortcutSpec, ThemeMode,
};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::render::{focusable_mod, tab_index_mod};
use crate::route::DocsRoute;
use crate::state::{navigate_to, use_docs_state};

/// One segment of the System / Light / Dark theme control (`role="radio"`) with WAI-ARIA roving
/// focus (`ArrowLeft`/`ArrowRight`/`Home`/`End`) and declarative hover/active/focus-visible rules.
#[component]
fn ThemeModeOption(mode: ThemeMode) -> impl View {
    let state = use_docs_state();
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

    let label_view: AnyView = if mode == ThemeMode::System {
        AnyView::new((
            Text(mode.label())
                .show_on(MediaQuery::min_width(640))
                .style(move || {
                    let theme = use_theme();
                    let selected = state.theme_mode() == mode;
                    let c = tab_colors(&theme, selected, false);
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .font_weight(600)
                        .color(c.fg)
                }),
            Text(compact_label)
                .show_on(MediaQuery::max_width(639))
                .style(move || {
                    let theme = use_theme();
                    let selected = state.theme_mode() == mode;
                    let c = tab_colors(&theme, selected, false);
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .font_weight(600)
                        .color(c.fg)
                }),
        ))
    } else {
        AnyView::new(Text(compact_label).style(move || {
            let theme = use_theme();
            let selected = state.theme_mode() == mode;
            let c = tab_colors(&theme, selected, false);
            TypedStyle::new()
                .font_size(theme.typography.label.size)
                .font_weight(600)
                .color(c.fg)
                .at(
                    MediaQuery::max_width(639),
                    RowPatch::new().font_size(theme.typography.caption.size),
                )
        }))
    };

    Node::new()
        .test_id(format!("docs-theme-mode-{}", mode.as_str()))
        .aria(
            AriaProps::new()
                .role(AriaRole::Radio)
                .label(hint)
                .checked(move || {
                    Some(if state.theme_mode() == mode {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .with(tab_index_mod(move || {
            Some(if state.theme_mode() == mode { 0i16 } else { -1i16 })
        }))
        .style(move || {
            let theme = use_theme();
            let selected = state.theme_mode() == mode;
            let c = tab_colors(&theme, selected, false);
            with_pressable_states(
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
            )
        })
        .on_press(move |_| state.set_theme_mode(mode))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key().to_owned();
            match key.as_str() {
                "Enter" | " " | "Space" => {
                    cx.stop_propagation();
                    state.set_theme_mode(mode);
                }
                "ArrowLeft" | "ArrowRight" | "Home" | "End" => {
                    let items: Vec<FocusableEntry> = ThemeMode::ALL
                        .iter()
                        .map(|m| FocusableEntry::new(m.as_str()))
                        .collect();
                    let mut roving = RovingFocus::with_items(Orientation::Horizontal, items);
                    let current_mode = state.with_untracked(|s| s.theme_mode());
                    let _ = roving.set_active_id(current_mode.as_str());
                    if let Some(next_idx) = roving.handle_key(&key)
                        && let Some(&next_mode) = ThemeMode::ALL.get(next_idx)
                    {
                        cx.stop_propagation();
                        state.set_theme_mode(next_mode);
                    }
                }
                _ => {}
            }
        })
        .child(label_view)
}

/// Sticky top navigation bar rendered across all viewports.
#[component]
pub fn DocsNavbar() -> impl View {
    let state = use_docs_state();
    let config = state.config();
    let site_title = config.site_title.clone();
    let brand_mark = config.brand_mark.clone();
    let home_href = config.resolve_href("/");
    let github_url = config.github_repo_url.clone();
    let sections = config.sections.clone();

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

    let sections_view = (!sections.is_empty()).then(|| {
        let config_for_tabs = config.clone();
        let tab_views: Vec<AnyView> = sections
            .into_iter()
            .map(|sec| {
                let sec_id = sec.id;
                let sec_label = sec.label;
                let sec_href = config_for_tabs.resolve_href(&sec.default_route);
                let target_route = DocsRoute::new(&sec.default_route);
                let tid = format!("docs-section-{sec_id}");
                let id_for_style = sec_id.clone();
                let id_for_fg = sec_id;
                let cfg_style = config_for_tabs.clone();
                let cfg_fg = config_for_tabs.clone();

                let badge_view = sec.badge.map(|badge_txt| {
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .padding_xy(5.0, 1.0)
                                .radius(999.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default)
                        })
                        .child(Text(badge_txt).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .font_weight(600)
                                .color(theme.status.info.text)
                        }))
                });

                AnyView::new(
                    Node::new()
                        .test_id(tid)
                        .aria(AriaProps::new().role(AriaRole::Link))
                        .with(focusable_mod())
                        .with(link_href_modifier(sec_href))
                        .style(move || {
                            let theme = use_theme();
                            let active_route = state.active_route();
                            let is_active = cfg_style
                                .active_section_for(active_route.as_str())
                                .is_some_and(|s| s.id == id_for_style);
                            let bg = if is_active {
                                theme.status.accent.subtle
                            } else {
                                ColorRgba::TRANSPARENT
                            };
                            let border_c = if is_active {
                                accent_indicator(&theme)
                            } else {
                                ColorRgba::TRANSPARENT
                            };
                            with_pressable_states(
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
                            )
                        })
                        .on_press(move |_| {
                            navigate_to(state, target_route.clone());
                        })
                        .child(Text(sec_label).style(move || {
                            let theme = use_theme();
                            let active_route = state.active_route();
                            let is_active = cfg_fg
                                .active_section_for(active_route.as_str())
                                .is_some_and(|s| s.id == id_for_fg);
                            let fg = if is_active {
                                theme.text.link
                            } else {
                                theme.text.secondary
                            };
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .font_weight(500)
                                .color(fg)
                        }))
                        .child(badge_view),
                )
            })
            .collect();

        Node::new()
            .test_id("docs-section-tabs")
            .show_on(MediaQuery::min_width(960))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Navigation)
                    .label("Documentation sections"),
            )
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(4.0)
                    .margin(0.0),
            )
            .children(tab_views)
    });

    let github_view = github_url.map(|repo_url| {
        let ext_mod = external_link_modifier(&repo_url);
        Node::new()
            .test_id("docs-github-link")
            .show_on(MediaQuery::min_width(960))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Link)
                    .label("GitHub repository"),
            )
            .with(focusable_mod())
            .with(link_href_modifier(repo_url))
            .with(ext_mod)
            .style(move || {
                let theme = use_theme();
                with_pressable_states(
                    TypedStyle::new()
                        .padding_xy(10.0, 6.0)
                        .radius(8.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default),
                    &theme,
                    theme.surface.subtle,
                    false,
                )
            })
            .child(Text("GitHub").style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.label.size)
                    .font_weight(600)
                    .color(theme.text.secondary)
            }))
    });

    let theme_mode_options: Vec<AnyView> = ThemeMode::ALL
        .into_iter()
        .map(|mode| AnyView::new(ThemeModeOption::new(mode)))
        .collect();

    Node::new()
        .test_id("docs-navbar")
        .aria(
            AriaProps::new()
                .role(AriaRole::Banner)
                .label(format!("{site_title} navigation")),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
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
                )
        })
        // Left cluster: mobile drawer toggle + brand mark + section tabs
        .child(
            Node::new()
                .style(cluster_style)
                .child(
                    Node::new()
                        .debug_id("docs-mobile-menu-toggle")
                        .test_id("docs-mobile-menu-toggle")
                        .show_on(MediaQuery::max_width(959))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Toggle navigation sidebar")
                                .controls("docs-sidebar-drawer")
                                .expanded(move || {
                                    Some(if state.mobile_drawer_open() {
                                        AriaTriState::True
                                    } else {
                                        AriaTriState::False
                                    })
                                }),
                        )
                        .with(focusable_mod())
                        .style(move || {
                            let theme = use_theme();
                            with_pressable_states(
                                TypedStyle::new()
                                    .padding_xy(10.0, 6.0)
                                    .radius(6.0)
                                    .border(1.0, theme.border.default)
                                    .bg(theme.surface.subtle)
                                    .at(
                                        MediaQuery::max_width(639),
                                        RowPatch::new()
                                            .padding_insets(EdgeInsets::symmetric(5.0, 8.0)),
                                    ),
                                &theme,
                                theme.surface.subtle,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            state.toggle_mobile_drawer();
                        })
                        .child(
                            Text(move || {
                                if state.mobile_drawer_open() {
                                    "Close"
                                } else {
                                    "Menu"
                                }
                            })
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                                    .at(
                                        MediaQuery::max_width(639),
                                        RowPatch::new().font_size(theme.typography.label.size),
                                    )
                            }),
                        ),
                )
                // Brand link
                .child(
                    Node::new()
                        .test_id("docs-brand-link")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Link)
                                .label(format!("{site_title} home")),
                        )
                        .with(focusable_mod())
                        .with(link_href_modifier(home_href))
                        .style(move || {
                            let theme = use_theme();
                            with_subtle_nav_states(
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0)
                                    .padding_xy(4.0, 4.0)
                                    .radius(6.0),
                                &theme,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            navigate_to(state, DocsRoute::root());
                        })
                        .child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .padding_xy(7.0, 3.0)
                                        .radius(6.0)
                                        .bg(theme.status.accent.subtle)
                                        .border(1.0, theme.status.accent.border)
                                })
                                .child(Text(brand_mark).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(700)
                                        .color(theme.text.link)
                                })),
                        )
                        .child(
                            Text(site_title)
                                .test_id("docs-brand-title")
                                .show_on(MediaQuery::min_width(960))
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.body.size)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                }),
                        ),
                )
                .child(sections_view),
        )
        // Right cluster: ⌘K search trigger pill, System/Light/Dark radiogroup, GitHub link
        .child(
            Node::new()
                .style(right_cluster_style)
                .child(
                    Node::new()
                        .debug_id("docs-search-trigger")
                        .test_id("docs-search-trigger")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Search documentation (Command K)"),
                        )
                        .with(focusable_mod())
                        .style(move || {
                            let theme = use_theme();
                            with_pressable_states(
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
                            )
                        })
                        .on_press(move |_| {
                            state.open_search();
                        })
                        .child(
                            Text("Search docs...")
                                .show_on(MediaQuery::min_width(960))
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .color(theme.text.secondary)
                                }),
                        )
                        .child(
                            Text("Search")
                                .show_on(MediaQuery::max_width(959))
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .color(theme.text.secondary)
                                        .at(
                                            MediaQuery::max_width(639),
                                            RowPatch::new().font_size(theme.typography.label.size),
                                        )
                                }),
                        )
                        .child(
                            Node::new()
                                .show_on(MediaQuery::min_width(640))
                                .child(
                                    ShortcutHint::new(ShortcutSpec::physical(
                                        ModFlags::PRIMARY,
                                        PhysicalKeyCode::KeyK,
                                    ))
                                    .test_id("docs-search-shortcut-kbd")
                                    .nv_style(move || {
                                        let theme = use_theme();
                                        Some(
                                            TypedStyle::new()
                                                .padding_xy(6.0, 2.0)
                                                .radius(4.0)
                                                .bg(theme.surface.base)
                                                .border(1.0, theme.border.default)
                                                .font_size(theme.typography.caption.size),
                                        )
                                    }),
                                ),
                        ),
                )
                .child(
                    Node::new()
                        .test_id("docs-theme-mode")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::RadioGroup)
                                .label("Color theme"),
                        )
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_row()
                                .gap(2.0)
                                .padding(2.0)
                                .radius(8.0)
                                .bg(theme.surface.subtle)
                                .border(1.0, theme.border.default)
                        })
                        .children(theme_mode_options),
                )
                .child(github_view),
        )
}
