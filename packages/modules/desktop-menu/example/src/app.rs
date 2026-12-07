//! Interactive `view!` UI for the standalone `nativeview-desktop-menu` showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_reactive::{create_effect, untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::actions::{
    cycle_accelerator_platform, cycle_tray_patch, install_app_menu, install_tray_icon,
    install_window_menu, probe_capabilities, query_tray_anchor, remove_tray_icon,
    select_accelerator_preset, toggle_autosave_item, toggle_save_enabled, trigger_context_menu,
};
use crate::state::{
    format_anchor_rect, format_capabilities, platform_name, DesktopMenuShowcaseState,
    ACCELERATOR_PRESETS,
};

/// Root interactive `view!` component exercising `DirectDesktopMenuClient`, `MenuBuilder`,
/// `TrayIconSpec`/`TrayIconPatch`, and `Accelerator` parsing/matching.
#[component]
pub fn DesktopMenuShowcaseApp() -> impl View {
    let host = use_direct_host();
    let state = LocalSignal::new(DesktopMenuShowcaseState::default());

    let host_hydrate = host.clone();
    create_effect(move || {
        let _rev = host_hydrate.binding_revision();
        untrack(|| {
            if host_hydrate.peek_env().is_some() {
                probe_capabilities(&host_hydrate, state, "Host Bound");
            }
        });
    });

    let accel_buttons: Vec<AnyView> = ACCELERATOR_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if state.get().accel_preset_idx == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| select_accelerator_preset(state, idx),
                ) {
                    Text(format!("{} ({})", preset.label, preset.spec))
                }
            })
        })
        .collect();

    let h_caps = host.clone();
    let h_app = host.clone();
    let h_win = host.clone();
    let h_auto = host.clone();
    let h_save = host.clone();
    let h_ctx = host.clone();
    let h_tray_set = host.clone();
    let h_tray_patch = host.clone();
    let h_tray_anchor = host.clone();
    let h_tray_rm = host;

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "desktop-menu-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Desktop Menu Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-app-menu",
                            variant: move || {
                                if state.get().app_menu_items > 0 {
                                    BadgeVariant::Accent
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || format!("Menu Items: {}", state.get().app_menu_items),
                        )
                        Badge(
                            test_id: "badge-tray-status",
                            variant: move || {
                                let cur = state.get();
                                if cur.tray_installed && cur.tray_visible {
                                    BadgeVariant::Success
                                } else if cur.tray_installed {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || {
                                let cur = state.get();
                                if cur.tray_installed && cur.tray_visible {
                                    "Tray: Active".to_owned()
                                } else if cur.tray_installed {
                                    "Tray: Hidden".to_owned()
                                } else {
                                    "Tray: Absent".to_owned()
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if state.get().has_error {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || state.get().last_op,
                        )
                    }
                }

                Text(
                    "Pure-spec Direct-FFI desktop menu bar, popup context menu, system tray, and portable accelerator matcher (NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017).",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Menu Bar, O(1) Item Patching & Context Menu",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-probe-caps",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| probe_capabilities(&h_caps, state, "Probed Caps"),
                        ) {
                            Text("Probe Capabilities")
                        }
                        Button(
                            test_id: "action-set-app-menu",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| install_app_menu(&h_app, state),
                        ) {
                            Text("Set App Menu")
                        }
                        Button(
                            test_id: "action-set-window-menu",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| install_window_menu(&h_win, state),
                        ) {
                            Text("Set Window Menu")
                        }
                        Button(
                            test_id: "action-toggle-autosave",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| toggle_autosave_item(&h_auto, state),
                        ) {
                            Text("Patch Auto-Save")
                        }
                        Button(
                            test_id: "action-toggle-save-enabled",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| toggle_save_enabled(&h_save, state),
                        ) {
                            Text("Toggle Save Enabled")
                        }
                        Button(
                            test_id: "action-show-context",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| trigger_context_menu(&h_ctx, state),
                        ) {
                            Text("Show Context Menu")
                        }
                    }
                }

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "System Tray Icon Lifecycle & 28-Byte Anchor Rect",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-set-tray",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| install_tray_icon(&h_tray_set, state),
                        ) {
                            Text("Install Tray Icon")
                        }
                        Button(
                            test_id: "action-update-tray",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| cycle_tray_patch(&h_tray_patch, state),
                        ) {
                            Text("Patch Tray Status")
                        }
                        Button(
                            test_id: "action-query-anchor",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| query_tray_anchor(&h_tray_anchor, state),
                        ) {
                            Text("Get Anchor Rect")
                        }
                        Button(
                            test_id: "action-remove-tray",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| remove_tray_icon(&h_tray_rm, state),
                        ) {
                            Text("Remove Tray")
                        }
                    }
                }

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Portable Accelerator Parser & Matcher",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        {accel_buttons}
                        Button(
                            test_id: "accel-platform-cycle",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| cycle_accelerator_platform(state),
                        ) {
                            Text(move || format!("Platform: {}", platform_name(state.get().accel_platform)))
                        }
                    }
                }

                Node(
                    test_id: "desktop-menu-inspector-card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Text(
                        move || match state.get().capabilities {
                            Some(caps) => format_capabilities(caps),
                            None => "Caps: (not probed)".to_owned(),
                        },
                        test_id: "menu-caps-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            let cur = state.get();
                            format!(
                                "Menus: app={} items | window={} items | autosave={} | save_enabled={}",
                                cur.app_menu_items,
                                cur.window_menu_items,
                                cur.autosave_checked,
                                cur.save_enabled
                            )
                        },
                        test_id: "menu-tree-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            format!(
                                "Context Popups Sent: {}",
                                state.get().context_requests_sent
                            )
                        },
                        test_id: "menu-context-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            let cur = state.get();
                            format!(
                                "Tray: installed={} visible={} title=\"{}\"",
                                cur.tray_installed, cur.tray_visible, cur.tray_title
                            )
                        },
                        test_id: "menu-tray-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || format_anchor_rect(state.get().tray_anchor),
                        test_id: "menu-anchor-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            let p = state.get().accel_probe;
                            format!(
                                "Accelerator: {} -> {} [{}] match={} reject_wrong_mod={}",
                                p.spec,
                                p.formatted,
                                platform_name(p.platform),
                                p.matched_expected,
                                p.rejected_wrong_mod
                            )
                        },
                        test_id: "menu-accel-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || state.get().status_line,
                        test_id: "menu-status-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                        },
                    )
                }
            }
        }
    }
}
