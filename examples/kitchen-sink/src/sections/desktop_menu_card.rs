//! Native Desktop Menu Bar, Context Menu & System Tray demo card for Kitchen Sink.
//!
//! Dogfoods `nativeview-desktop-menu` (`DirectDesktopMenuClient` over `NV_IFACE_DIRECT_HOST = 6`)
//! and degrades gracefully on Web / mobile hosts where `capabilities()` honestly reports all `false`.

use nativeview_app::use_direct_host;
use nativeview_desktop_menu::spec::DesktopMenuBackend as DirectDesktopMenuOps;
use nativeview_desktop_menu::{
    ContextMenuRequest, DirectDesktopMenuClient, MenuBuilder, PredefinedMenuRole, TrayIconFrame,
    TrayIconSpec,
};
use nativeview_reactive::LocalSignal;
use nativeview_ui::{
    use_toast, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ToastOptions, ToastVariant,
};
use nativeview_view::{component, use_node_rect, use_node_ref, view, View};

use crate::i18n_copy::copy;
use crate::sections::{tv_focus_group, DemoStage};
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

fn cap_variant(ok: bool) -> BadgeVariant {
    if ok {
        BadgeVariant::Accent
    } else {
        BadgeVariant::Neutral
    }
}

#[component]
pub fn DesktopMenuDemoCard(handle: AppHandle) -> impl View {
    let toast = use_toast();
    let ctx_req_seq = LocalSignal::new(1u64);
    let context_anchor_ref = use_node_ref();
    let context_anchor_rect = use_node_rect(context_anchor_ref);
    let direct_host = use_direct_host();
    let install_host = direct_host.clone();
    let context_host = direct_host.clone();
    let tray_host = direct_host;

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        DemoStage(
            test_id: "ks-desktop-menu-card",
            title: move || Some(copy("Native Desktop Menu, Context Menu & System Tray", pseudo())),
            description: "Native OS menu bars, non-blocking context menus, and system tray icons on desktop hosts; reports unavailable capabilities on Web and mobile.",
        ) {
            Node(class: "flex-row flex-wrap items-center justify-between gap-2") {
                Node(
                    test_id: "ks-desktop-menu-caps",
                    class: "flex-row flex-wrap gap-1.5",
                ) {
                    Badge(
                        label: move || {
                            let on = handle.read_state().desktop_menu_caps.has_app_menu_bar;
                            format!("App Menu: {}", if on { "On" } else { "Off" })
                        },
                        variant: move || cap_variant(handle.read_state().desktop_menu_caps.has_app_menu_bar),
                    )
                    Badge(
                        label: move || {
                            let on = handle.read_state().desktop_menu_caps.has_window_menu_bar;
                            format!("Window Menu: {}", if on { "On" } else { "Off" })
                        },
                        variant: move || cap_variant(handle.read_state().desktop_menu_caps.has_window_menu_bar),
                    )
                    Badge(
                        label: move || {
                            let on = handle.read_state().desktop_menu_caps.has_native_context_menu;
                            format!("Context Menu: {}", if on { "On" } else { "Off" })
                        },
                        variant: move || cap_variant(handle.read_state().desktop_menu_caps.has_native_context_menu),
                    )
                    Badge(
                        label: move || {
                            let on = handle.read_state().desktop_menu_caps.has_system_tray;
                            format!("System Tray: {}", if on { "On" } else { "Off" })
                        },
                        variant: move || cap_variant(handle.read_state().desktop_menu_caps.has_system_tray),
                    )
                }
                Badge(
                    test_id: "ks-desktop-menu-last-event",
                    label: move || format!("Last Event: {}", handle.read_state().desktop_menu_last_event),
                    variant: BadgeVariant::Neutral,
                )
            }
            Node(
                with: tv_focus_group("ks-desktop-menu-shelf"),
                class: "flex-row flex-wrap gap-2",
            ) {
                Button(
                    test_id: "ks-desktop-menu-install",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let live_caps = handle.peek_state().desktop_menu_caps;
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
                ) {
                    Text(move || {
                        let st = handle.read_state();
                        if st.desktop_menu_installed {
                            copy("Reinstall OS Menu", st.pseudo_locale)
                        } else {
                            copy("Install Native Menu", st.pseudo_locale)
                        }
                    })
                }
                Node(node_ref: context_anchor_ref) {
                    Button(
                        test_id: "ks-desktop-menu-context",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            let req_id = ctx_req_seq.peek();
                            ctx_req_seq.set(req_id.saturating_add(1));
                            let live_caps = handle.peek_state().desktop_menu_caps;
                            let (anchor_x, anchor_y) = context_anchor_rect
                                .peek()
                                .filter(|r| r.width > 0.0 && r.height > 0.0)
                                .map_or((160.0, 120.0), |r| (r.x, r.y + r.height + 4.0));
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
                                            x: anchor_x,
                                            y: anchor_y,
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
                                    .with_description("Host has no native context menu; use the DropdownMenu above.")
                                    .with_variant(ToastVariant::Info),
                            );
                        },
                    ) {
                        Text(move || copy("Open Context Menu", pseudo()))
                    }
                }
                Button(
                    test_id: "ks-desktop-menu-tray",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let st = handle.peek_state();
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
                ) {
                    Text(move || {
                        let st = handle.read_state();
                        if st.desktop_tray_active {
                            copy("Remove Tray Icon", st.pseudo_locale)
                        } else {
                            copy("Toggle System Tray", st.pseudo_locale)
                        }
                    })
                }
            }
        }
    }
}
