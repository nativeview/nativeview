//! Native Desktop Menu Bar, Context Menu & System Tray demo card for Kitchen Sink.
//!
//! Dogfoods `nativeview-desktop-menu` (`DirectDesktopMenuClient` over `NV_IFACE_DIRECT_HOST = 6`)
//! and degrades gracefully on Web / mobile hosts where `capabilities()` honestly reports all `false`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_desktop_menu::spec::DesktopMenuBackend as DirectDesktopMenuOps;
use nativeview_desktop_menu::{
    ContextMenuRequest, DirectDesktopMenuClient, MenuBuilder, PredefinedMenuRole, TrayIconFrame,
    TrayIconSpec,
};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    use_theme, use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, ToastOptions, ToastVariant,
};

use crate::i18n_copy::copy;
use crate::shell::AppHandle;

pub const KS_MENU_INCREMENT: u32 = 1001;
pub const KS_MENU_RESET: u32 = 1002;
const KS_TRAY_ID: u32 = 1;

fn build_demo_menu_items() -> Vec<nativeview_desktop_menu::MenuItemSpec> {
    MenuBuilder::new()
        .submenu(1, "Kitchen Sink", |m| {
            m.action(KS_MENU_INCREMENT, "Increment Counter", "CmdOrCtrl+I")
                .action(KS_MENU_RESET, "Reset Counter", "CmdOrCtrl+Shift+R")
                .separator(10)
                .predefined(11, PredefinedMenuRole::Quit)
        })
        .build_items()
        .unwrap_or_default()
}

fn build_demo_tray_rgba() -> Vec<u8> {
    // Crisp 16x16 rounded-square accent badge (straight RGBA8, 1024 bytes).
    let mut buf = vec![0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let inside = (2..14).contains(&x) && (2..14).contains(&y);
            let off = (y * 16 + x) * 4;
            if inside {
                buf[off] = 0x3B;
                buf[off + 1] = 0x82;
                buf[off + 2] = 0xF6;
                buf[off + 3] = 0xFF;
            }
        }
    }
    buf
}

#[component]
pub fn DesktopMenuDemoCard(handle: AppHandle) -> Element {
    let theme = use_theme();
    let snap = handle.read_state();
    let pseudo = snap.pseudo_locale;
    let caps = snap.desktop_menu_caps;
    let mut toast = use_toast();
    let mut ctx_req_seq = use_signal(|| 1u64);
    let direct_host = use_direct_host();
    let install_host = direct_host.clone();
    let context_host = direct_host.clone();
    let tray_host = direct_host;

    let text_primary = theme.text.primary;
    let text_muted = theme.text.tertiary;
    let cap_variant = |ok: bool| {
        if ok {
            BadgeVariant::Accent
        } else {
            BadgeVariant::Neutral
        }
    };
    let install_btn_label = if snap.desktop_menu_installed {
        copy("Reinstall OS Menu", pseudo)
    } else {
        copy("Install Native Menu", pseudo)
    };
    let tray_btn_label = if snap.desktop_tray_active {
        copy("Remove Tray Icon", pseudo)
    } else {
        copy("Toggle System Tray", pseudo)
    };

    rsx! {
        Card {
            test_id: Some("ks-desktop-menu-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(16.0),
            gap: Some(12.0),
            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.title.size)
                        .line_height_ratio(theme.typography.title.line_height)
                        .font_weight(700)
                        .color(text_primary),
                    "{copy(\"Native Desktop Menu, Context Menu & System Tray\", pseudo)}"
                }
                Badge {
                    test_id: Some("ks-desktop-menu-last-event".to_owned()),
                    label: format!("Last Event: {}", snap.desktop_menu_last_event),
                    variant: BadgeVariant::Neutral,
                }
            }
            text {
                nv_style: TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .line_height_ratio(theme.typography.ui.line_height)
                    .color(text_muted),
                "Direct-FFI `nativeview-desktop-menu` (`0x0017`): native OS menu bars, non-blocking context menus, and tray icons on desktop; honest all-Off fallback on Web/mobile."
            }
            view {
                test_id: "ks-desktop-menu-caps",
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                Badge {
                    label: format!("App Menu: {}", if caps.has_app_menu_bar { "On" } else { "Off" }),
                    variant: cap_variant(caps.has_app_menu_bar),
                }
                Badge {
                    label: format!("Window Menu: {}", if caps.has_window_menu_bar { "On" } else { "Off" }),
                    variant: cap_variant(caps.has_window_menu_bar),
                }
                Badge {
                    label: format!("Context Menu: {}", if caps.has_native_context_menu { "On" } else { "Off" }),
                    variant: cap_variant(caps.has_native_context_menu),
                }
                Badge {
                    label: format!("System Tray: {}", if caps.has_system_tray { "On" } else { "Off" }),
                    variant: cap_variant(caps.has_system_tray),
                }
            }
            view {
                nv_table: crate::sections::tv_focus_group("ks-desktop-menu-shelf"),
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("ks-desktop-menu-install".to_owned()),
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let live_caps = handle.read_state().desktop_menu_caps;
                        if let Some(env) = install_host.peek_env() {
                            // SAFETY: `env` stays alive while bound by the active host.
                            let client = unsafe {
                                DirectDesktopMenuClient::from_env(
                                    env,
                                    std::sync::Arc::clone(install_host.local_async()),
                                )
                            };
                            let Some(client) = client else {
                                toast.push(
                                    ToastOptions::new("Direct Host Unbound")
                                        .with_description("Run Kitchen Sink inside a native desktop shell to install OS menus.")
                                        .with_variant(ToastVariant::Info),
                                );
                                return;
                            };
                            let items = build_demo_menu_items();
                            let res = if live_caps.has_app_menu_bar {
                                client.set_app_menu(items)
                            } else if live_caps.has_window_menu_bar {
                                client.set_window_menu(1, items)
                            } else {
                                Err(nativeview_abi::NvModStatus::Unsupported)
                            };
                            match res {
                                Ok(()) => {
                                    handle.update(|st| st.desktop_menu_installed = true);
                                    toast.push(
                                        ToastOptions::new("Native OS Menu Installed")
                                            .with_description("Try Increment Counter (CmdOrCtrl+I) from the OS menu bar.")
                                            .with_variant(ToastVariant::Success),
                                    );
                                }
                                Err(_) => {
                                    toast.push(
                                        ToastOptions::new("Native Menu Bar Unavailable")
                                            .with_description("Host reported no OS menu bar; using in-window nativeview-ui controls.")
                                            .with_variant(ToastVariant::Info),
                                    );
                                }
                            }
                        } else {
                            toast.push(
                                ToastOptions::new("Direct Host Unbound")
                                    .with_description("Run Kitchen Sink inside a native desktop shell to install OS menus.")
                                    .with_variant(ToastVariant::Info),
                            );
                        }
                    },
                    text { "{install_btn_label}" }
                }
                Button {
                    test_id: Some("ks-desktop-menu-context".to_owned()),
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let req_id = ctx_req_seq();
                        ctx_req_seq.set(req_id.saturating_add(1));
                        let live_caps = handle.read_state().desktop_menu_caps;
                        if live_caps.has_native_context_menu
                            && let Some(env) = context_host.peek_env()
                        {
                            // SAFETY: `env` stays alive while bound by the active host.
                            let client = unsafe {
                                DirectDesktopMenuClient::from_env(
                                    env,
                                    std::sync::Arc::clone(context_host.local_async()),
                                )
                            };
                            if let Some(client) = client
                                && client
                                    .show_context_menu(ContextMenuRequest {
                                        request_id: req_id,
                                        surface_id: 1,
                                        x: 160.0,
                                        y: 120.0,
                                        items: MenuBuilder::new()
                                            .action(KS_MENU_INCREMENT, "Increment Counter", "")
                                            .action(KS_MENU_RESET, "Reset Counter", "")
                                            .build_items()
                                            .unwrap_or_default(),
                                    })
                                    .is_ok()
                            {
                                return;
                            }
                        }
                        toast.push(
                            ToastOptions::new("In-Window Context Fallback")
                                .with_description("Host has no native context menu; use nativeview-ui DropdownMenu above.")
                                .with_variant(ToastVariant::Info),
                        );
                    },
                    text { "{copy(\"Open Context Menu\", pseudo)}" }
                }
                Button {
                    test_id: Some("ks-desktop-menu-tray".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let st = handle.read_state();
                        let active = st.desktop_tray_active;
                        let live_caps = st.desktop_menu_caps;
                        if live_caps.has_system_tray
                            && let Some(env) = tray_host.peek_env()
                        {
                            // SAFETY: `env` stays alive while bound by the active host.
                            let client = unsafe {
                                DirectDesktopMenuClient::from_env(
                                    env,
                                    std::sync::Arc::clone(tray_host.local_async()),
                                )
                            };
                            if let Some(client) = client {
                                if active {
                                    if client.remove_tray_icon(KS_TRAY_ID).is_ok() {
                                        handle.update(|st| st.desktop_tray_active = false);
                                        toast.push(
                                            ToastOptions::new("System Tray Removed")
                                                .with_variant(ToastVariant::Info),
                                        );
                                    }
                                } else if client
                                    .set_tray_icon(TrayIconSpec {
                                        tray_id: KS_TRAY_ID,
                                        title: String::new(),
                                        tooltip: "NV Kitchen Sink".to_owned(),
                                        accessible_label: "NV Kitchen Sink".to_owned(),
                                        icon_frames: vec![TrayIconFrame {
                                            width: 16,
                                            height: 16,
                                            scale_x100: 100,
                                            rgba: build_demo_tray_rgba(),
                                        }],
                                        is_template: false,
                                        visible: true,
                                        menu_on_left_click: false,
                                        menu_items: MenuBuilder::new()
                                            .action(KS_MENU_INCREMENT, "Increment Counter", "")
                                            .action(KS_MENU_RESET, "Reset Counter", "")
                                            .build_items()
                                            .unwrap_or_default(),
                                    })
                                    .is_ok()
                                {
                                    handle.update(|st| st.desktop_tray_active = true);
                                    toast.push(
                                        ToastOptions::new("System Tray Active")
                                            .with_variant(ToastVariant::Success),
                                    );
                                }
                                return;
                            }
                        }
                        toast.push(
                            ToastOptions::new("System Tray Unavailable")
                                .with_description("Host reported no system tray backend.")
                                .with_variant(ToastVariant::Info),
                        );
                    },
                    text { "{tray_btn_label}" }
                }
            }
        }
    }
}
