//! Top-level responsive `KitchenSinkApp` shell: toolbar, search filter, sidebar/mobile nav,
//! `ThemeProvider`, `FocusScopeProvider`, `ToastProvider`, and synced `KitchenSinkState` store.

use nve_abi::{EdgeInsets, FlexAlign, FlexJustify, METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW};
use nve_dioxus::prelude::*;
use nve_host_services::HostServiceProvider;
use nve_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, FocusScopeProvider, Input,
    Separator, ShortcutProvider, ThemeProvider, ToastProvider,
};

use crate::i18n_copy::copy;
use crate::sections;
use crate::sidebar::SidebarNavItem;
use crate::state::{
    next_theme_mode, take_or_default_host_services, take_or_default_store, DensityPreset,
    GallerySection, KitchenSinkState, LocalePreset, SharedHostServices, SharedKitchenSinkStore,
    TextScalePreset, ThemeMode,
};

/// Shared reactive state handle passed to section components so every mutation updates both
/// the live Dioxus signal and the `KitchenSinkModule` persistence store synchronously.
#[derive(Clone, Copy)]
pub struct AppHandle {
    pub state: Signal<KitchenSinkState>,
    store: Signal<SharedKitchenSinkStore>,
    host: Signal<SharedHostServices>,
}

impl PartialEq for AppHandle {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state && self.store == other.store && self.host == other.host
    }
}

impl AppHandle {
    pub fn read_state(self) -> KitchenSinkState {
        self.state.read().clone()
    }

    pub fn update(mut self, f: impl FnOnce(&mut KitchenSinkState)) {
        let next = {
            let mut st = self.state.write();
            f(&mut st);
            st.clone()
        };
        if let Ok(mut guard) = self.store.read().lock() {
            *guard = next;
        }
    }

    pub fn toggle_inspector(self) {
        let _ = self
            .host
            .read()
            .invoke_sync(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[]);
    }
}

/// Root interactive Kitchen Sink gallery component.
#[component]
pub fn KitchenSinkApp() -> Element {
    let shared_store = dioxus_core::use_hook(take_or_default_store);
    let shared_host = dioxus_core::use_hook(take_or_default_host_services);
    let initial_state = shared_store
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let state = use_signal(|| initial_state);
    // Root context: the module updates host environment (OS appearance) in place through it.
    dioxus_core::use_hook(|| dioxus_core::provide_root_context(state));
    let store_sig = use_signal(|| shared_store);
    let host_sig = use_signal(|| shared_host);
    let handle = AppHandle {
        state,
        store: store_sig,
        host: host_sig,
    };

    let snap = state.read().clone();
    let theme = snap.build_theme();
    let scale_overrides = snap
        .text_scale_override
        .map_or_else(TraitOverrides::new, |p| TraitOverrides::single::<TextScale>(p.scale()));

    rsx! {
        TraitScope {
            overrides: scale_overrides,
            FocusScopeProvider {
                ThemeProvider {
                    theme: theme,
                    ShortcutProvider {
                        ToastProvider {
                            max_visible: 5,
                            render_viewport: true,
                            KitchenSinkShell { handle }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn KitchenSinkShell(handle: AppHandle) -> Element {
    let theme = use_theme();
    let snap = handle.read_state();
    let pseudo = snap.pseudo_locale;
    let mut search_query = use_signal(String::new);
    let query_owned = search_query.read().clone();
    let query = query_owned.trim();
    let contains_ci = |haystack: &str, needle: &str| -> bool {
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    };

    let matching_sections: Vec<GallerySection> = if query.is_empty() {
        vec![snap.active_section]
    } else {
        GallerySection::ALL
            .into_iter()
            .filter(|sec| contains_ci(sec.label(), query) || contains_ci(sec.keywords(), query))
            .collect()
    };

    let large_text = theme.text_scale >= 1.5;
    // Edge-to-edge hosts (iOS, Android) report system bars as safe-area insets: the toolbar's
    // background bleeds under the status bar while its controls and the body stay clear of it
    // (`env(safe-area-inset-*)`; all zero on desktop and the web).
    let safe = use_trait::<SafeAreaInsets>();
    let toolbar_insets = EdgeInsets {
        top: 10.0 + safe.top,
        right: 16.0 + safe.right,
        bottom: 10.0,
        left: 16.0 + safe.left,
    };
    let body_insets = EdgeInsets {
        top: 0.0,
        right: safe.right,
        bottom: safe.bottom,
        left: safe.left,
    };
    let body_layout_style = (if large_text {
        TypedStyle::new()
            .flex_row()
            .width_pct(100.0)
            .flex_shrink(0.0)
            .at(MediaQuery::max_width(899), RowPatch::new().flex_col())
    } else {
        TypedStyle::new()
            .flex_row()
            .width_pct(100.0)
            .flex_grow(1.0)
            .min_height_px(0.0)
            .at(MediaQuery::max_width(899), RowPatch::new().flex_col())
    })
    .padding_insets(body_insets);
    let main_scroll_style = if large_text {
        TypedStyle::new()
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .flex_basis_pct(0.0)
            .min_width_px(0.0)
            .at(
                MediaQuery::max_width(899),
                RowPatch::new().flex_basis(Dimension::Auto).flex_grow(0.0),
            )
    } else {
        TypedStyle::new()
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .flex_basis_pct(0.0)
            .min_width_px(0.0)
            .min_height_px(0.0)
    };
    let main_pad_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1080.0)
        .flex_col()
        .padding(20.0)
        .gap(18.0)
        .at(MediaQuery::max_width(639), RowPatch::new().padding(12.0).gap(14.0));
    let search_wrap_style = if large_text {
        TypedStyle::new()
            .flex_grow(1.0)
            .flex_basis_px(theme.scaled_control_px(210.0).min(380.0))
            .max_width_pct(100.0)
            .min_width_px(0.0)
    } else {
        TypedStyle::new()
            .width_px(210.0)
            .min_width_px(0.0)
            .at(MediaQuery::max_width(639), RowPatch::new().width_pct(100.0))
    };

    let toolbar_controls_style = TypedStyle::new()
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::FlexEnd)
        .gap(8.0)
        .flex_grow(1.0)
        .min_width_px(0.0)
        .at(
            MediaQuery::max_width(899),
            RowPatch::new().justify_content(FlexJustify::FlexStart),
        );

    let title_text = copy("NVE Kitchen Sink", pseudo);
    let subtitle_text = copy("Component & Engine Gallery", pseudo);
    let search_placeholder = copy("Filter components...", pseudo);
    let theme_btn_label = copy(
        match snap.theme_mode {
            ThemeMode::System => "Theme: Auto",
            ThemeMode::Dark => "Theme: Dark",
            ThemeMode::Light => "Theme: Light",
        },
        pseudo,
    );
    let pseudo_btn_label = if pseudo { "Pseudo: ON" } else { "Pseudo" };
    let motion_btn_label = if snap.reduced_motion {
        copy("Reduced Motion: ON", pseudo)
    } else {
        copy("Reduced Motion: OFF", pseudo)
    };

    let bg_surface = theme.surface.base;
    let bg_elevated = theme.surface.raised;
    let border_col = theme.border.default;
    let text_primary = theme.text.primary;
    let text_muted = theme.text.tertiary;
    let accent_ink = theme.status.accent.on_solid;
    let cap_sz = theme.typography.caption.size;
    let cap_lh = theme.typography.caption.line_height;
    let ui_sz = theme.typography.ui.size;
    let ui_lh = theme.typography.ui.line_height;
    let title_sz = theme.typography.title.size;
    let title_lh = theme.typography.title.line_height;
    let scale_pct = (theme.text_scale * 100.0).round() as u32;
    let wrap_row_4 = TypedStyle::new()
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .gap(4.0);

    rsx! {
        view {
            test_id: "kitchen-sink-root",
            nve_style: TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .flex_col()
                .bg(bg_surface)
                .overflow_x(Overflow::Hidden)
                .overflow_y(if large_text { Overflow::Auto } else { Overflow::Hidden }),

            // Top live controls toolbar
            view {
                test_id: "ks-toolbar",
                nve_table: sections::tv_focus_group("ks-toolbar"),
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0)
                    .padding_insets(toolbar_insets)
                    .bg(bg_elevated)
                    .flex_shrink(0.0),

                // Brand & title
                view {
                    nve_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(10.0)
                        .min_width_px(0.0),
                    view {
                        nve_style: TypedStyle::new()
                            .padding_xy(8.0, 4.0)
                            .radius(6.0)
                            .bg(theme.status.accent.solid),
                        text {
                            nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).font_weight(700).color(accent_ink),
                            "NVE"
                        }
                    }
                    view {
                        nve_style: TypedStyle::new().flex_col().gap(1.0).min_width_px(0.0),
                        text {
                            test_id: "ks-brand-title",
                            nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                            "{title_text}"
                        }
                        text {
                            nve_show_on: ShowOn(MediaQuery::min_width(640)),
                            nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).color(text_muted),
                            "{subtitle_text}"
                        }
                    }
                }

                // Live search + Theme / Density / Locale / Pseudo / Reduced Motion controls
                view {
                    nve_style: toolbar_controls_style,

                    view {
                        nve_style: search_wrap_style,
                        Input {
                            test_id: Some("ks-search-input".to_owned()),
                            value: search_query(),
                            placeholder: Some(search_placeholder),
                            on_change: move |v: String| search_query.set(v),
                        }
                    }

                    // Theme toggle
                    Button {
                        test_id: Some("ks-theme-toggle".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            handle.update(|st| st.theme_mode = next_theme_mode(st.theme_mode));
                        },
                        text { "{theme_btn_label}" }
                    }

                    // Density selector (Compact / Comfortable / Spacious)
                    view {
                        test_id: "ks-density-group",
                        nve_style: wrap_row_4.clone(),
                        for preset in DensityPreset::ALL {
                            Button {
                                key: "{preset.id()}",
                                test_id: Some(format!("ks-density-{}", preset.id())),
                                variant: if snap.density == preset { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Sm,
                                on_press: move |_| handle.update(|st| st.density = preset),
                                text { "{copy(preset.label(), pseudo)}" }
                            }
                        }
                    }

                    // Dynamic Type scale selector (100% / 150% / 200% / 300%)
                    view {
                        test_id: "ks-text-scale-group",
                        nve_style: wrap_row_4.clone(),
                        for preset in TextScalePreset::ALL {
                            Button {
                                key: "{preset.id()}",
                                test_id: Some(format!("ks-text-scale-{}", preset.id())),
                                variant: if snap.text_scale_override == Some(preset)
                                    || (snap.text_scale_override.is_none() && (theme.text_scale - preset.scale()).abs() < 0.05)
                                { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    let next = (preset != TextScalePreset::Scale100).then_some(preset);
                                    handle.update(|st| st.text_scale_override = next);
                                },
                                text { "{preset.label()}" }
                            }
                        }
                    }

                    // Locale switcher (en-US / de-DE / ar-EG / ja-JP) + PseudoLocalizer
                    view {
                        test_id: "ks-locale-group",
                        nve_style: wrap_row_4,
                        for loc in LocalePreset::ALL {
                            Button {
                                key: "{loc.tag()}",
                                test_id: Some(format!("ks-locale-{}", loc.tag())),
                                variant: if snap.locale == loc {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    handle.update(|st| st.locale = loc);
                                },
                                text { "{loc.tag()}" }
                            }
                        }
                        Button {
                            test_id: Some("ks-pseudo-toggle".to_owned()),
                            variant: if pseudo {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            },
                            size: ButtonSize::Sm,
                            on_press: move |_| {
                                handle.update(|st| st.pseudo_locale = !st.pseudo_locale);
                            },
                            text { "{pseudo_btn_label}" }
                        }
                    }

                    // Reduced Motion toggle
                    Button {
                        test_id: Some("ks-reduced-motion-toggle".to_owned()),
                        variant: if snap.reduced_motion {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        },
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            handle.update(|st| st.reduced_motion = !st.reduced_motion);
                        },
                        text { "{motion_btn_label}" }
                    }

                    // Live Visual Layout Inspector toggle (routes via SERVICE_WINDOW on Web & Skia)
                    Button {
                        test_id: Some("ks-inspector-toggle".to_owned()),
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            handle.toggle_inspector();
                        },
                        text { "{copy(\"Inspector\", pseudo)}" }
                    }
                }
            }

            Separator { margin: 0.0 }

            // Mobile compact section pill strip (< 900px), outside the desktop flex row so it
            // never consumes horizontal space on backends that keep responsive nodes mounted.
            view {
                test_id: "ks-mobile-nav",
                nve_show_on: ShowOn(MediaQuery::max_width(899)),
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(6.0)
                    .padding_xy(12.0, 10.0)
                    .bg(bg_elevated)
                    .flex_shrink(0.0),
                for sec in GallerySection::ALL {
                    Button {
                        key: "{sec.id()}",
                        test_id: Some(format!("ks-mobile-tab-{}", sec.id())),
                        variant: if query.is_empty() && snap.active_section == sec {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        size: ButtonSize::Sm,
                        on_press: move |_| {
                            search_query.set(String::new());
                            handle.update(|st| st.active_section = sec);
                        },
                        text { "{copy(sec.short_label(), pseudo)}" }
                    }
                }
            }

            // Responsive Body: Desktop Sidebar + Scrollable Gallery Content
            view {
                nve_style: body_layout_style,

                // Desktop left navigation sidebar (>= 900px)
                view {
                    test_id: "ks-desktop-sidebar",
                    nve_table: sections::tv_focus_group("ks-sidebar"),
                    nve_show_on: ShowOn(MediaQuery::min_width(900)),
                    nve_style: TypedStyle::new()
                        .width_px(theme.scaled_control_px(248.0).min(300.0))
                        .flex_shrink(0.0)
                        .flex_col()
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding(14.0)
                        .gap(12.0)
                        .bg(bg_elevated)
                        .border(1.0, border_col)
                        .overflow_mode(Overflow::Auto),
                    view {
                        nve_style: TypedStyle::new().flex_col().gap(6.0).width_pct(100.0),
                        text {
                            nve_style: TypedStyle::new()
                                .font_size(cap_sz)
                                .line_height_ratio(cap_lh)
                                .font_weight(700)
                                .color(text_muted)
                                .padding_xy(8.0, 4.0),
                            "{copy(\"SECTIONS\", pseudo)}"
                        }
                        for sec in GallerySection::ALL {
                            SidebarNavItem {
                                key: "{sec.id()}",
                                section: sec,
                                active: query.is_empty() && snap.active_section == sec,
                                pseudo,
                                on_select: move |_| {
                                    search_query.set(String::new());
                                    handle.update(|st| st.active_section = sec);
                                },
                            }
                        }
                    }

                    // Live State Snapshot Summary
                    view {
                        test_id: "ks-sidebar-summary",
                        nve_style: TypedStyle::new()
                            .flex_col()
                            .gap(6.0)
                            .padding(12.0)
                            .radius(10.0)
                            .bg(bg_surface)
                            .border(1.0, border_col),
                        text {
                            nve_style: TypedStyle::new().font_size(cap_sz).line_height_ratio(cap_lh).font_weight(700).color(text_muted),
                            "{copy(\"LIVE SESSION STATE\", pseudo)}"
                        }
                        text {
                            nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_primary),
                            "Theme: {snap.theme_mode.label()} · {snap.density.label()}"
                        }
                        text {
                            nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                            "Locale: {snap.locale.tag()} · Text: {scale_pct}% · Count: {snap.counter}"
                        }
                        Badge {
                            label: "Binary Snapshot Ready".to_owned(),
                            variant: BadgeVariant::Success,
                        }
                    }
                }

                // Main scrollable showcase surface
                scrollview {
                    test_id: "ks-main-scroll",
                    nve_style: main_scroll_style,
                    view {
                        nve_style: main_pad_style,

                        if !query.is_empty() {
                            view {
                                test_id: "ks-search-banner",
                                nve_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .flex_wrap(FlexWrap::Wrap)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .gap(8.0)
                                    .padding(12.0)
                                    .radius(10.0)
                                    .bg(bg_elevated)
                                    .border(1.0, border_col),
                                text {
                                    nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).font_weight(600).color(text_primary),
                                    "Filter: \"{search_query}\" ({matching_sections.len()} matching section(s))"
                                }
                                Button {
                                    test_id: Some("ks-search-clear".to_owned()),
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    on_press: move |_| search_query.set(String::new()),
                                    text { "{copy(\"Clear Filter\", pseudo)}" }
                                }
                            }
                        }

                        if matching_sections.is_empty() {
                            view {
                                test_id: "ks-search-empty",
                                nve_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .padding(28.0)
                                    .radius(12.0)
                                    .bg(bg_elevated)
                                    .border(1.0, border_col)
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0),
                                text {
                                    nve_style: TypedStyle::new().font_size(title_sz).line_height_ratio(title_lh).font_weight(700).color(text_primary),
                                    "{copy(\"No matching components\", pseudo)}"
                                }
                                text {
                                    nve_style: TypedStyle::new().font_size(ui_sz).line_height_ratio(ui_lh).color(text_muted),
                                    "{copy(\"Try searching for button, combobox, datepicker, dialog, virtuallist, canvas, or errorboundary.\", pseudo)}"
                                }
                            }
                        }

                        for sec in matching_sections {
                            match sec {
                                GallerySection::Overview => rsx! { sections::overview::OverviewSection { handle } },
                                GallerySection::Forms => rsx! { sections::forms::FormsSection { handle } },
                                GallerySection::Selection => rsx! { sections::selection::SelectionSection { handle } },
                                GallerySection::Overlays => rsx! { sections::overlays::OverlaysSection { handle } },
                                GallerySection::Layout => rsx! { sections::layout::LayoutSection { handle } },
                                GallerySection::Motion => rsx! { sections::motion::MotionSection { handle } },
                                GallerySection::Vector => rsx! { sections::vector::VectorSection { handle } },
                            }
                        }
                    }
                }
            }
        }
    }
}

