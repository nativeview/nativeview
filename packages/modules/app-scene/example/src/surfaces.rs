//! Interactive UI surfaces: `"popover"`, `"settings"`, `"sheet"`, and `"pip"`.

use nativeview_abi::SurfaceId;
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_app_scene::spec::AppSceneBackend as DirectAppSceneOps;
use nativeview_app_scene::{
    AppPresence, AppSceneEvent, EVENT_DISPLAYS_CHANGED, EVENT_PRESENCE_CHANGED,
    EVENT_SURFACE_LIFECYCLE, FlyoutChrome, NV_MOD_APP_SCENE_SERVICE_ID, SurfaceLifecycleKind,
};
use nativeview_reactive::{create_effect, on_cleanup, untrack, use_shared_atom};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row, Separator,
    ThemeProvider,
};
use nativeview_view::{Show, View, component, view};

use crate::controller::open_settings_singleton;
use crate::model::{
    MONITOR_STATE, MonitorMetrics, direct_clients, next_presence, pip_window_spec, sheet_modal_spec,
};

#[component]
pub(crate) fn DemoPopover(surface_id: SurfaceId) -> impl View {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);

    // Hydrate capabilities & displays on mount / host rebind so Frame 1 renders live host
    // capabilities and displays (even when `"popover"` mounts directly on Web/iOS/Android).
    let host_hydrate = host.clone();
    create_effect(move || {
        let _rev = host_hydrate.binding_revision();
        untrack(|| {
            if let (_, Some(scene)) = direct_clients(&host_hydrate) {
                let caps = scene.capabilities().ok();
                let displays = scene.list_displays().unwrap_or_default();
                if caps.is_some() || !displays.is_empty() {
                    atom.with_mut(|s| {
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
        });
    });

    // Receive live display/presence updates when `"popover"` runs standalone without `"controller"`.
    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_DISPLAYS_CHANGED,
        move |payload| {
            if !MONITOR_STATE.get().controller_mounted
                && let Some(AppSceneEvent::DisplaysChanged { displays }) =
                    AppSceneEvent::read_direct(EVENT_DISPLAYS_CHANGED, payload)
            {
                atom.with_mut(|s| s.displays = displays);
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
                atom.with_mut(|s| s.presence = presence);
            }
        },
    );

    let host_pres = host.clone();
    let host_badge = host.clone();
    let host_settings = host.clone();
    let host_sheet = host.clone();
    let host_pip = host;

    let presence_btn = Show::new(
        move || atom.with(|m| m.capabilities.is_some_and(|c| c.supports_accessory_mode)),
        move || {
            let hp = host_pres.clone();
            view! {
                Button(
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| {
                        let cur = MONITOR_STATE.get();
                        let next = next_presence(cur.presence);
                        atom.with_mut(|s| s.presence = next);
                        // When `DemoController` is mounted, it owns host FFI sync so we avoid
                        // duplicate `set_app_presence` calls.
                        if !cur.controller_mounted
                            && let (_, Some(scene)) = direct_clients(&hp)
                        {
                            let _ = scene.set_app_presence(next);
                        }
                    },
                ) {
                    Text("Cycle Presence")
                }
            }
        },
    );

    let badge_btn = Show::new(
        move || atom.with(|m| m.capabilities.is_some_and(|c| c.supports_app_badge)),
        move || {
            let hb = host_badge.clone();
            view! {
                Button(
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| {
                        let mut next_badge = None;
                        let mut has_controller = false;
                        atom.with_mut(|s| {
                            s.alert_badge = !s.alert_badge;
                            next_badge = s.badge_label();
                            has_controller = s.controller_mounted;
                        });
                        if !has_controller
                            && let (_, Some(scene)) = direct_clients(&hb)
                        {
                            let _ = scene.set_app_badge(next_badge);
                        }
                    },
                ) {
                    Text(move || {
                        if atom.with(|m| m.alert_badge) {
                            "Clear Badge"
                        } else {
                            "Set Badge"
                        }
                    })
                }
            }
        },
    );

    let settings_btn = Show::new(
        move || atom.with(|m| m.capabilities.is_some_and(|c| c.supports_multi_surface)),
        move || {
            let hs = host_settings.clone();
            view! {
                Button(
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    on_press: move |()| {
                        if let (_, Some(scene)) = direct_clients(&hs) {
                            open_settings_singleton(&scene);
                        }
                    },
                ) {
                    Text("Settings…")
                }
            }
        },
    );

    let sheet_btn = Show::new(
        move || atom.with(|m| m.capabilities.is_some_and(|c| c.supports_sheet)),
        move || {
            let hs = host_sheet.clone();
            view! {
                Button(
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    on_press: move |()| {
                        if let (_, Some(scene)) = direct_clients(&hs) {
                            let _ = scene.open_surface(sheet_modal_spec(surface_id));
                        }
                    },
                ) {
                    Text("Open Sheet")
                }
            }
        },
    );

    let pip_btn = Show::new(
        move || atom.with(|m| m.capabilities.is_some_and(|c| c.supports_pip)),
        move || {
            let hp = host_pip.clone();
            view! {
                Button(
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    on_press: move |()| {
                        if let (_, Some(scene)) = direct_clients(&hp) {
                            let _ = scene.toggle_surface(pip_window_spec());
                        }
                    },
                ) {
                    Text("Toggle PiP")
                }
            }
        },
    );

    view! {
        ThemeProvider() {
            Card(variant: CardVariant::Elevated) {
                Col(gap: 10.0) {
                    Row(gap: 8.0) {
                        Text("NV App Scene Demo")
                        Badge(
                            label: move || if atom.with(|m| m.paused) { "Paused" } else { "Live" },
                            variant: move || {
                                if atom.with(|m| m.paused) {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Success
                                }
                            },
                        )
                        Badge(
                            label: move || atom.with(MonitorMetrics::presence_label),
                            variant: BadgeVariant::Accent,
                        )
                    }
                    Separator()
                    Col(gap: 4.0) {
                        Text(move || {
                            atom.with(|m| {
                                format!("CPU Usage: {}% | Memory: {} MB", m.cpu_pct, m.memory_mb)
                            })
                        })
                        Text(move || {
                            atom.with(|m| {
                                format!(
                                    "Chrome: {} | Vetoed closes: {}",
                                    m.flyout_chrome_label(),
                                    m.vetoed_close_count
                                )
                            })
                        })
                        Text(move || {
                            atom.with(|m| match m.displays.first() {
                                Some(d) => format!(
                                    "Displays: {} display(s) — primary {}x{} work {}x{} @{:.1}x",
                                    m.displays.len(),
                                    d.bounds_width as i32,
                                    d.bounds_height as i32,
                                    d.work_width as i32,
                                    d.work_height as i32,
                                    d.scale_factor
                                ),
                                None => "Displays: 0 displays reported".to_owned(),
                            })
                        })
                        Text(move || {
                            atom.with(|m| match m.capabilities {
                                Some(c) => format!(
                                    "Caps: multi={} accessory={} flyout={} sheet={} pip={} badge={}",
                                    c.supports_multi_surface,
                                    c.supports_accessory_mode,
                                    c.supports_anchored_flyout,
                                    c.supports_sheet,
                                    c.supports_pip,
                                    c.supports_app_badge
                                ),
                                None => "Caps: capabilities unavailable".to_owned(),
                            })
                        })
                    }
                    Separator()
                    Row(gap: 8.0) {
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                atom.with_mut(|s| {
                                    s.cpu_pct = (s.cpu_pct.saturating_add(5)).min(100);
                                    s.memory_mb = s.memory_mb.saturating_add(32);
                                });
                            },
                        ) {
                            Text("Sample +5%")
                        }
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                atom.with_mut(|s| s.paused = !s.paused);
                            },
                        ) {
                            Text(move || if atom.with(|m| m.paused) { "Resume" } else { "Pause" })
                        }
                        {presence_btn}
                        {badge_btn}
                    }
                    Row(gap: 8.0) {
                        {settings_btn}
                        {sheet_btn}
                        {pip_btn}
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn DemoSettings(surface_id: SurfaceId) -> impl View {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);

    MONITOR_STATE.with_mut(|s| {
        s.settings_surface_id = Some(surface_id.raw());
        s.settings_surface_mounted = true;
    });
    on_cleanup(move || {
        MONITOR_STATE.with_mut(|s| {
            if s.settings_surface_id == Some(surface_id.raw()) {
                s.settings_surface_mounted = false;
            }
        });
    });

    let host_close = host;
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
                atom.with_mut(|s| {
                    s.vetoed_close_count = s.vetoed_close_count.saturating_add(1);
                });
            }
            if let (_, Some(scene)) = direct_clients(&host_close) {
                let _ = scene.respond_close_request(surface_id.raw(), allow);
            }
        },
    );

    view! {
        ThemeProvider() {
            Card(variant: CardVariant::Elevated) {
                Col(gap: 12.0) {
                    Text("App Scene Demo Settings")
                    Separator()
                    Row(gap: 8.0) {
                        Text(move || {
                            atom.with(|m| {
                                format!(
                                    "Close-veto mode: {} (vetoed: {})",
                                    m.veto_settings_close, m.vetoed_close_count
                                )
                            })
                        })
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                atom.with_mut(|s| {
                                    s.veto_settings_close = !s.veto_settings_close;
                                });
                            },
                        ) {
                            Text(move || {
                                if atom.with(|m| m.veto_settings_close) {
                                    "Allow Close"
                                } else {
                                    "Veto Close"
                                }
                            })
                        }
                    }
                    Row(gap: 8.0) {
                        Text(move || {
                            format!(
                                "Flyout chrome: {}",
                                atom.with(MonitorMetrics::flyout_chrome_label)
                            )
                        })
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                atom.with_mut(|s| {
                                    s.flyout_chrome = match s.flyout_chrome {
                                        FlyoutChrome::FloatingPanel => {
                                            FlyoutChrome::AttachedPopover
                                        }
                                        FlyoutChrome::AttachedPopover => {
                                            FlyoutChrome::FloatingPanel
                                        }
                                    };
                                });
                            },
                        ) {
                            Text("Toggle Chrome")
                        }
                    }
                    Row(gap: 8.0) {
                        Text(move || {
                            format!(
                                "Show CPU in menu bar: {}",
                                atom.with(|m| m.show_cpu_in_menubar)
                            )
                        })
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                atom.with_mut(|s| {
                                    s.show_cpu_in_menubar = !s.show_cpu_in_menubar;
                                });
                            },
                        ) {
                            Text(move || {
                                if atom.with(|m| m.show_cpu_in_menubar) {
                                    "Hide CPU"
                                } else {
                                    "Show CPU"
                                }
                            })
                        }
                    }
                    Row(gap: 8.0) {
                        Text(move || {
                            atom.with(|m| {
                                format!(
                                    "Current CPU: {}% | Memory: {} MB",
                                    m.cpu_pct, m.memory_mb
                                )
                            })
                        })
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                atom.with_mut(|s| {
                                    s.cpu_pct = (s.cpu_pct.saturating_add(10)).min(100);
                                });
                            },
                        ) {
                            Text("Bump +10%")
                        }
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| {
                                atom.with_mut(MonitorMetrics::reset_user_settings);
                            },
                        ) {
                            Text("Reset")
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn DemoSheet(surface_id: SurfaceId) -> impl View {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);

    view! {
        ThemeProvider() {
            Card(variant: CardVariant::Elevated) {
                Col(gap: 10.0) {
                    Text("Native Modal Sheet")
                    Separator()
                    Text("Presented via beginSheet: / UISheetPresentationController / Android bottom sheet.")
                    Text(move || {
                        atom.with(|m| {
                            format!(
                                "Live CPU: {}% | Memory: {} MB | Presence: {}",
                                m.cpu_pct,
                                m.memory_mb,
                                m.presence_label()
                            )
                        })
                    })
                    Row(gap: 8.0) {
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                if let (_, Some(scene)) = direct_clients(&host) {
                                    let _ = scene.close_surface(surface_id.raw(), true);
                                }
                            },
                        ) {
                            Text("Dismiss Sheet")
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn DemoPip(surface_id: SurfaceId) -> impl View {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);

    view! {
        ThemeProvider() {
            Card(variant: CardVariant::Elevated) {
                Col(gap: 8.0) {
                    Row(gap: 8.0) {
                        Text("PiP Monitor")
                        Badge(
                            label: move || format!("{}%", atom.with(|m| m.cpu_pct)),
                            variant: BadgeVariant::Accent,
                        )
                    }
                    Text(move || format!("Memory: {} MB", atom.with(|m| m.memory_mb)))
                    Row(gap: 8.0) {
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                atom.with_mut(|s| {
                                    s.cpu_pct = (s.cpu_pct.saturating_add(5)).min(100);
                                });
                            },
                        ) {
                            Text("+5%")
                        }
                        Button(
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| {
                                if let (_, Some(scene)) = direct_clients(&host) {
                                    let _ = scene.close_surface(surface_id.raw(), true);
                                }
                            },
                        ) {
                            Text("Close PiP")
                        }
                    }
                }
            }
        }
    }
}
