//! Interactive UI surfaces: `"popover"`, `"settings"`, `"sheet"`, and `"pip"`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_app_scene::spec::AppSceneBackend as DirectAppSceneOps;
use nativeview_app_scene::{
    AppPresence, AppSceneEvent, FlyoutChrome, SurfaceLifecycleKind, EVENT_DISPLAYS_CHANGED,
    EVENT_PRESENCE_CHANGED, EVENT_SURFACE_LIFECYCLE, NV_MOD_APP_SCENE_SERVICE_ID,
};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{use_direct_event, use_direct_host, use_shared_atom};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row, Separator,
    ThemeProvider,
};

use crate::controller::open_settings_singleton;
use crate::model::{
    direct_clients, next_presence, pip_window_spec, sheet_modal_spec, MonitorMetrics,
    MONITOR_STATE,
};

#[component]
pub(crate) fn DemoPopover(surface_id: SurfaceId) -> Element {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);

    // Hydrate capabilities & displays BEFORE reading `atom.get()` so Frame 1 immediately renders
    // live host capabilities and displays (even when `"popover"` mounts directly on Web/iOS/Android).
    let hydrated = dioxus_core::use_hook(|| Rc::new(RefCell::new(0u64)));
    let rev = host.binding_revision();
    if rev != *hydrated.borrow()
        && let (_, Some(scene)) = direct_clients(&host)
    {
        *hydrated.borrow_mut() = rev;
        let caps = scene.capabilities().ok();
        let displays = scene.list_displays().unwrap_or_default();
        if caps.is_some() || !displays.is_empty() {
            MONITOR_STATE.with_mut(|s| {
                if let Some(c) = caps {
                    s.capabilities = Some(c);
                    if !c.supports_accessory_mode {
                        s.presence = AppPresence::Standard;
                    }
                }
                if !displays.is_empty() {
                    s.displays = displays;
                }
            });
        }
    }

    // Receive live display/presence updates when `"popover"` runs standalone without `"controller"`.
    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_DISPLAYS_CHANGED,
        move |payload| {
            if !MONITOR_STATE.get().controller_mounted
                && let Some(AppSceneEvent::DisplaysChanged { displays }) =
                    AppSceneEvent::read_direct(EVENT_DISPLAYS_CHANGED, payload)
            {
                MONITOR_STATE.with_mut(|s| s.displays = displays);
            }
        },
    );
    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_PRESENCE_CHANGED,
        move |payload| {
            if !MONITOR_STATE.get().controller_mounted
                && let Some(AppSceneEvent::PresenceChanged { presence }) =
                    AppSceneEvent::read_direct(EVENT_PRESENCE_CHANGED, payload)
            {
                MONITOR_STATE.with_mut(|s| s.presence = presence);
            }
        },
    );

    let m = atom.get();

    let status_label = if m.paused { "Paused" } else { "Live" };
    let status_variant = if m.paused {
        BadgeVariant::Warning
    } else {
        BadgeVariant::Success
    };
    let presence_label = m.presence_label();
    let supports_accessory = m.capabilities.is_some_and(|c| c.supports_accessory_mode);
    let supports_multi_surface = m.capabilities.is_some_and(|c| c.supports_multi_surface);
    let supports_sheet = m.capabilities.is_some_and(|c| c.supports_sheet);
    let supports_pip = m.capabilities.is_some_and(|c| c.supports_pip);
    let supports_badge = m.capabilities.is_some_and(|c| c.supports_app_badge);

    let caps_summary = match m.capabilities {
        Some(c) => format!(
            "multi={} accessory={} flyout={} sheet={} pip={} badge={}",
            c.supports_multi_surface,
            c.supports_accessory_mode,
            c.supports_anchored_flyout,
            c.supports_sheet,
            c.supports_pip,
            c.supports_app_badge
        ),
        None => "capabilities unavailable".to_owned(),
    };
    let display_summary = match m.displays.first() {
        Some(d) => format!(
            "{} display(s) — primary {}x{} work {}x{} @{:.1}x",
            m.displays.len(),
            d.bounds_width as i32,
            d.bounds_height as i32,
            d.work_width as i32,
            d.work_height as i32,
            d.scale_factor
        ),
        None => "0 displays reported".to_owned(),
    };

    let host_pres = host.clone();
    let host_badge = host.clone();
    let host_settings = host.clone();
    let host_sheet = host.clone();
    let host_pip = host.clone();

    rsx! {
        ThemeProvider {
            Card {
                variant: CardVariant::Elevated,
                Col {
                    gap: 10.0,
                    Row {
                        gap: 8.0,
                        text { "NV App Scene Demo" }
                        Badge { label: status_label, variant: status_variant }
                        Badge { label: presence_label, variant: BadgeVariant::Accent }
                    }
                    Separator {}
                    Col {
                        gap: 4.0,
                        text { "CPU Usage: {m.cpu_pct}% | Memory: {m.memory_mb} MB" }
                        text { "Chrome: {m.flyout_chrome_label()} | Vetoed closes: {m.vetoed_close_count}" }
                        text { "Displays: {display_summary}" }
                        text { "Caps: {caps_summary}" }
                    }
                    Separator {}
                    Row {
                        gap: 8.0,
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| {
                                    s.cpu_pct = (s.cpu_pct.saturating_add(5)).min(100);
                                    s.memory_mb = s.memory_mb.saturating_add(32);
                                });
                            },
                            "Sample +5%"
                        }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| s.paused = !s.paused);
                            },
                            if m.paused { "Resume" } else { "Pause" }
                        }
                        if supports_accessory {
                            Button {
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Secondary,
                                on_press: move |_| {
                                    let cur = MONITOR_STATE.get();
                                    let next = next_presence(cur.presence);
                                    MONITOR_STATE.with_mut(|s| s.presence = next);
                                    // When `DemoController` is mounted, it owns host FFI sync so
                                    // we avoid duplicate `set_app_presence` calls.
                                    if !cur.controller_mounted
                                        && let (_, Some(scene)) = direct_clients(&host_pres)
                                    {
                                        let _ = scene.set_app_presence(next);
                                    }
                                },
                                "Cycle Presence"
                            }
                        }
                        if supports_badge {
                            Button {
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Secondary,
                                on_press: move |_| {
                                    let mut next_badge = None;
                                    let mut has_controller = false;
                                    MONITOR_STATE.with_mut(|s| {
                                        s.alert_badge = !s.alert_badge;
                                        next_badge = s.badge_label();
                                        has_controller = s.controller_mounted;
                                    });
                                    if !has_controller
                                        && let (_, Some(scene)) = direct_clients(&host_badge)
                                    {
                                        let _ = scene.set_app_badge(next_badge);
                                    }
                                },
                                if m.alert_badge { "Clear Badge" } else { "Set Badge" }
                            }
                        }
                    }
                    Row {
                        gap: 8.0,
                        if supports_multi_surface {
                            Button {
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Ghost,
                                on_press: move |_| {
                                    if let (_, Some(scene)) = direct_clients(&host_settings) {
                                        open_settings_singleton(&scene);
                                    }
                                },
                                "Settings…"
                            }
                        }
                        if supports_sheet {
                            Button {
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Ghost,
                                on_press: move |_| {
                                    if let (_, Some(scene)) = direct_clients(&host_sheet) {
                                        let _ = scene.open_surface(sheet_modal_spec(surface_id));
                                    }
                                },
                                "Open Sheet"
                            }
                        }
                        if supports_pip {
                            Button {
                                size: ButtonSize::Sm,
                                variant: ButtonVariant::Ghost,
                                on_press: move |_| {
                                    if let (_, Some(scene)) = direct_clients(&host_pip) {
                                        let _ = scene.toggle_surface(pip_window_spec());
                                    }
                                },
                                "Toggle PiP"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn DemoSettings(surface_id: SurfaceId) -> Element {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);
    let m = atom.get();

    dioxus_core::use_hook(|| {
        MONITOR_STATE.with_mut(|s| {
            s.settings_surface_id = Some(surface_id.raw());
            s.settings_surface_mounted = true;
        });
    });
    dioxus_core::use_drop(move || {
        MONITOR_STATE.with_mut(|s| {
            if s.settings_surface_id == Some(surface_id.raw()) {
                s.settings_surface_mounted = false;
            }
        });
    });

    let host_close = host.clone();
    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_SURFACE_LIFECYCLE,
        move |payload| {
            let Some(AppSceneEvent::SurfaceLifecycle {
                surface_id: target_id,
                kind: SurfaceLifecycleKind::CloseRequested,
            }) = AppSceneEvent::read_direct(EVENT_SURFACE_LIFECYCLE, payload)
            else {
                return;
            };
            if target_id != surface_id {
                return;
            }
            let allow = !MONITOR_STATE.get().veto_settings_close;
            if !allow {
                MONITOR_STATE.with_mut(|s| {
                    s.vetoed_close_count = s.vetoed_close_count.saturating_add(1);
                });
            }
            if let (_, Some(scene)) = direct_clients(&host_close) {
                let _ = scene.respond_close_request(surface_id.raw(), allow);
            }
        },
    );

    rsx! {
        ThemeProvider {
            Card {
                variant: CardVariant::Elevated,
                Col {
                    gap: 12.0,
                    text { "App Scene Demo Settings" }
                    Separator {}
                    Row {
                        gap: 8.0,
                        text { "Close-veto mode: {m.veto_settings_close} (vetoed: {m.vetoed_close_count})" }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| {
                                    s.veto_settings_close = !s.veto_settings_close;
                                });
                            },
                            if m.veto_settings_close { "Allow Close" } else { "Veto Close" }
                        }
                    }
                    Row {
                        gap: 8.0,
                        text { "Flyout chrome: {m.flyout_chrome_label()}" }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| {
                                    s.flyout_chrome = match s.flyout_chrome {
                                        FlyoutChrome::FloatingPanel => FlyoutChrome::AttachedPopover,
                                        FlyoutChrome::AttachedPopover => FlyoutChrome::FloatingPanel,
                                    };
                                });
                            },
                            "Toggle Chrome"
                        }
                    }
                    Row {
                        gap: 8.0,
                        text { "Show CPU in menu bar: {m.show_cpu_in_menubar}" }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| {
                                    s.show_cpu_in_menubar = !s.show_cpu_in_menubar;
                                });
                            },
                            if m.show_cpu_in_menubar { "Hide CPU" } else { "Show CPU" }
                        }
                    }
                    Row {
                        gap: 8.0,
                        text { "Current CPU: {m.cpu_pct}% | Memory: {m.memory_mb} MB" }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| {
                                    s.cpu_pct = (s.cpu_pct.saturating_add(10)).min(100);
                                });
                            },
                            "Bump +10%"
                        }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(MonitorMetrics::reset_user_settings);
                            },
                            "Reset"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn DemoSheet(surface_id: SurfaceId) -> Element {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);
    let m = atom.get();

    rsx! {
        ThemeProvider {
            Card {
                variant: CardVariant::Elevated,
                Col {
                    gap: 10.0,
                    text { "Native Modal Sheet" }
                    Separator {}
                    text { "Presented via beginSheet: / UISheetPresentationController / Android bottom sheet." }
                    text { "Live CPU: {m.cpu_pct}% | Memory: {m.memory_mb} MB | Presence: {m.presence_label()}" }
                    Row {
                        gap: 8.0,
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |_| {
                                if let (_, Some(scene)) = direct_clients(&host) {
                                    let _ = scene.close_surface(surface_id.raw(), true);
                                }
                            },
                            "Dismiss Sheet"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn DemoPip(surface_id: SurfaceId) -> Element {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);
    let m = atom.get();

    rsx! {
        ThemeProvider {
            Card {
                variant: CardVariant::Elevated,
                Col {
                    gap: 8.0,
                    Row {
                        gap: 8.0,
                        text { "PiP Monitor" }
                        Badge { label: format!("{}%", m.cpu_pct), variant: BadgeVariant::Accent }
                    }
                    text { "Memory: {m.memory_mb} MB" }
                    Row {
                        gap: 8.0,
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| {
                                    s.cpu_pct = (s.cpu_pct.saturating_add(5)).min(100);
                                });
                            },
                            "+5%"
                        }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |_| {
                                if let (_, Some(scene)) = direct_clients(&host) {
                                    let _ = scene.close_surface(surface_id.raw(), true);
                                }
                            },
                            "Close PiP"
                        }
                    }
                }
            }
        }
    }
}
