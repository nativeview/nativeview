//! Dogfoodable macOS/desktop menu-bar status monitor built with `DioxusMultiSurfaceApp`,
//! `SharedAtom<T>`, `nve-desktop-menu` v2, and `nve-app-scene`.
//!
//! Surfaces routed inside one shared `cdylib` (`[INV:multi-surface-shared-dylib]`):
//! - `"controller"` (`SurfacePresentation::Headless` at `SurfaceId(1)`): configures
//!   `AppPresence::Adaptive`, installs a multi-DPI (`16x16 @1x` + `32x32 @2x`) template tray icon,
//!   syncs live `MONITOR_STATE` into the tray title & badge, toggles `"popover"` on left-click,
//!   opens `"settings"` or quits from the right-click menu, and falls back to `"popover"` as a
//!   `Primary` window when `!has_system_tray` or `tray_availability_changed(false)` fires.
//! - `"popover"` (`AnchoredFlyout`, `FlyoutSizing::Intrinsic`): live metrics + quick actions.
//! - `"settings"` (`Secondary` singleton): mutates the same `SharedAtom` live across surfaces.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nve_abi::SurfaceId;
use nve_app_scene::generated::AppSceneBackend as DirectAppSceneOps;
use nve_app_scene::{
    AppPresence, DirectAppSceneClient, FlyoutSizing, ScreenRect, Size2f, SurfaceOpenSpec,
};
use nve_desktop_menu::generated::DesktopMenuBackend as DirectDesktopMenuOps;
use nve_desktop_menu::{
    DesktopMenuEvent, DirectDesktopMenuClient, MenuBuilder, TrayAnchorRect, TrayIconFrame,
    TrayIconPatch, TrayIconSpec, TrayTrigger, EVENT_MENU_ACTION, EVENT_TRAY_ACTIVATED,
    EVENT_TRAY_AVAILABILITY_CHANGED, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nve_dioxus::prelude::*;
use nve_dioxus::{
    use_direct_event, use_direct_host, use_shared_atom, DirectHostHandle, DioxusMultiSurfaceApp,
    DioxusMultiSurfaceNveApp, SharedAtom, SurfaceMountCtx,
};
use nve_engine::NveApp;
use nve_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row, Separator,
    ThemeProvider,
};

pub const TRAY_ID: u32 = 1;
pub const MENU_ITEM_SETTINGS: u32 = 101;
pub const MENU_ITEM_QUIT: u32 = 102;

/// Reactive cross-surface monitor metrics shared across `"controller"`, `"popover"`, and `"settings"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorMetrics {
    pub cpu_pct: u8,
    pub memory_mb: u32,
    pub paused: bool,
    pub show_cpu_in_menubar: bool,
    pub refresh_interval_ms: u32,
    pub alert_badge: bool,
}

impl Default for MonitorMetrics {
    fn default() -> Self {
        Self {
            cpu_pct: 24,
            memory_mb: 512,
            paused: false,
            show_cpu_in_menubar: true,
            refresh_interval_ms: 1_000,
            alert_badge: false,
        }
    }
}

impl MonitorMetrics {
    #[must_use]
    pub fn tray_title(&self) -> String {
        if self.paused {
            "PAUSED".to_owned()
        } else if self.show_cpu_in_menubar {
            format!("{}%", self.cpu_pct)
        } else {
            String::new()
        }
    }

    #[must_use]
    pub fn badge_label(&self) -> Option<String> {
        self.alert_badge.then(|| format!("{}%", self.cpu_pct))
    }
}

/// Process-wide reactive state shared across all surfaces in the same `NveAppModule`.
pub static MONITOR_STATE: SharedAtom<MonitorMetrics> = SharedAtom::new(MonitorMetrics::default);

/// Generates a multi-DPI (`16x16 @1x` + `32x32 @2x`) monochrome template icon (`alpha` mask).
#[must_use]
pub fn build_tray_icon_frames() -> Vec<TrayIconFrame> {
    fn render_meter(dim: u32, scale_x100: u16) -> TrayIconFrame {
        let mut rgba = vec![0u8; (dim * dim * 4) as usize];
        let bars: [(f32, f32); 3] = [(0.18, 0.45), (0.44, 0.78), (0.70, 0.60)];
        let bar_w = (dim as f32 * 0.16).max(2.0);
        for (bx_norm, bh_norm) in bars {
            let x0 = (dim as f32 * bx_norm).round() as u32;
            let x1 = ((x0 as f32 + bar_w).round() as u32).min(dim);
            let h = (dim as f32 * bh_norm).round() as u32;
            let y1 = dim.saturating_sub((dim / 8).max(1));
            let y0 = y1.saturating_sub(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let off = ((y * dim + x) * 4) as usize;
                    rgba[off] = 0;
                    rgba[off + 1] = 0;
                    rgba[off + 2] = 0;
                    rgba[off + 3] = 255;
                }
            }
        }
        TrayIconFrame {
            width: dim,
            height: dim,
            scale_x100,
            rgba,
        }
    }
    vec![render_meter(16, 100), render_meter(32, 200)]
}

#[must_use]
pub fn popover_flyout_spec(anchor: Option<TrayAnchorRect>) -> SurfaceOpenSpec {
    let rect = anchor.map(|a| ScreenRect::new(a.x, a.y, a.width, a.height));
    let mut spec =
        SurfaceOpenSpec::status_flyout("popover", TRAY_ID, rect, Size2f::new(320.0, 220.0));
    spec.sizing = FlyoutSizing::Intrinsic;
    spec.min_size = Some(Size2f::new(260.0, 160.0));
    spec.max_size = Some(Size2f::new(420.0, 520.0));
    spec
}

#[must_use]
pub fn popover_primary_fallback_spec() -> SurfaceOpenSpec {
    SurfaceOpenSpec::primary("popover", "Menubar Monitor", 340.0, 260.0)
}

#[must_use]
pub fn settings_window_spec() -> SurfaceOpenSpec {
    SurfaceOpenSpec::secondary_singleton("settings", "Menubar Monitor — Settings", 400.0, 280.0)
}

fn direct_clients(
    host: &DirectHostHandle,
) -> (Option<DirectDesktopMenuClient>, Option<DirectAppSceneClient>) {
    let Some(env) = host.env() else {
        return (None, None);
    };
    let async_tbl = Arc::clone(host.local_async());
    // SAFETY: `env` comes directly from the live `DirectHostHandle` owned by this `DioxusSurface`.
    let menu = unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(&async_tbl)) };
    // SAFETY: Same live `env` and `LocalAsyncTable`.
    let scene = unsafe { DirectAppSceneClient::from_env(env, async_tbl) };
    (menu, scene)
}

fn install_tray_or_fallback(
    menu: &DirectDesktopMenuClient,
    scene: &DirectAppSceneClient,
    metrics: &MonitorMetrics,
) -> bool {
    let has_tray = menu.capabilities().is_ok_and(|c| c.has_system_tray);
    if !has_tray {
        let _ = scene.open_surface(popover_primary_fallback_spec());
        return false;
    }
    let _ = scene.set_app_presence(AppPresence::Adaptive);
    let menu_items = MenuBuilder::new()
        .action(MENU_ITEM_SETTINGS, "Settings…", "CmdOrCtrl+,")
        .separator(103)
        .action(MENU_ITEM_QUIT, "Quit Menubar Monitor", "CmdOrCtrl+Q")
        .build_items()
        .unwrap_or_default();
    let spec = TrayIconSpec {
        tray_id: TRAY_ID,
        title: metrics.tray_title(),
        tooltip: "NVE Menubar Monitor".to_owned(),
        accessible_label: "NVE Menubar Monitor".to_owned(),
        icon_frames: build_tray_icon_frames(),
        is_template: true,
        visible: true,
        menu_on_left_click: false,
        menu_items,
    };
    let _ = menu.set_tray_icon(spec);
    let _ = scene.set_app_badge(metrics.badge_label());
    true
}

/// Multi-surface NVE application routing `"controller"`, `"popover"`, and `"settings"`.
pub struct MenubarMonitorApp;

impl DioxusMultiSurfaceApp for MenubarMonitorApp {
    fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
        "controller"
    }

    fn mount_surface(ctx: SurfaceMountCtx) -> Element {
        match ctx.surface_key() {
            "controller" => rsx! { MonitorController {} },
            "popover" => rsx! { MonitorPopover {} },
            "settings" => rsx! { MonitorSettings {} },
            _ => rsx! { MonitorPopover {} },
        }
    }
}

#[derive(Default)]
struct ControllerSyncState {
    installed_rev: u64,
    tray_installed: bool,
    last_synced_title: String,
    last_synced_badge: Option<String>,
}

#[component]
fn MonitorController() -> Element {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);
    let metrics = atom.get();

    // Non-reactive hook state avoids mutating reactive Signals inside the render body.
    let sync = dioxus_core::use_hook(|| Rc::new(RefCell::new(ControllerSyncState::default())));

    let rev = host.binding_revision();
    if rev != sync.borrow().installed_rev
        && let (Some(menu), Some(scene)) = direct_clients(&host)
    {
        let installed = install_tray_or_fallback(&menu, &scene, &metrics);
        let mut st = sync.borrow_mut();
        st.installed_rev = rev;
        st.tray_installed = installed;
        st.last_synced_title = metrics.tray_title();
        st.last_synced_badge = metrics.badge_label();
    }

    // Keep live tray title and app badge synced whenever `MONITOR_STATE` mutates from any surface.
    if sync.borrow().tray_installed
        && let (Some(menu), Some(scene)) = direct_clients(&host)
    {
        let title = metrics.tray_title();
        if title != sync.borrow().last_synced_title {
            let _ = menu.update_tray_icon(TrayIconPatch {
                tray_id: TRAY_ID,
                title: Some(title.clone()),
                tooltip: None,
                visible: None,
            });
            sync.borrow_mut().last_synced_title = title;
        }
        let badge = metrics.badge_label();
        if badge != sync.borrow().last_synced_badge {
            let _ = scene.set_app_badge(badge.clone());
            sync.borrow_mut().last_synced_badge = badge;
        }
    }

    // Tray click -> toggle anchored flyout popover.
    let host_tray = host.clone();
    use_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_TRAY_ACTIVATED,
        move |payload| {
            let Some(DesktopMenuEvent::TrayActivated {
                tray_id,
                trigger,
                anchor,
            }) = DesktopMenuEvent::read_direct(EVENT_TRAY_ACTIVATED, payload)
            else {
                return;
            };
            if tray_id == TRAY_ID
                && matches!(trigger, TrayTrigger::LeftClick | TrayTrigger::DoubleClick)
                && let (_, Some(scene)) = direct_clients(&host_tray)
            {
                let _ = scene.toggle_surface(popover_flyout_spec(Some(anchor)));
            }
        },
    );

    // Tray right-click menu actions (`Settings…`, `Quit`).
    let host_menu = host.clone();
    use_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        move |payload| {
            let Some(DesktopMenuEvent::MenuAction { item_id, .. }) =
                DesktopMenuEvent::read_direct(EVENT_MENU_ACTION, payload)
            else {
                return;
            };
            if let (_, Some(scene)) = direct_clients(&host_menu) {
                match item_id {
                    MENU_ITEM_SETTINGS => {
                        let _ = scene.open_surface(settings_window_spec());
                    }
                    MENU_ITEM_QUIT => {
                        let _ = scene.request_app_quit();
                    }
                    _ => {}
                }
            }
        },
    );

    // Live tray availability changes -> fall back to Primary on loss, re-install tray on recovery.
    let host_avail = host.clone();
    let sync_avail = Rc::clone(&sync);
    use_direct_event(
        NVE_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_TRAY_AVAILABILITY_CHANGED,
        move |payload| {
            let Some(DesktopMenuEvent::TrayAvailabilityChanged { available }) =
                DesktopMenuEvent::read_direct(EVENT_TRAY_AVAILABILITY_CHANGED, payload)
            else {
                return;
            };
            if !available {
                sync_avail.borrow_mut().tray_installed = false;
                if let (_, Some(scene)) = direct_clients(&host_avail) {
                    let _ = scene.open_surface(popover_primary_fallback_spec());
                }
            } else if !sync_avail.borrow().tray_installed
                && let (Some(menu), Some(scene)) = direct_clients(&host_avail)
            {
                let cur = MONITOR_STATE.get();
                let installed = install_tray_or_fallback(&menu, &scene, &cur);
                let mut st = sync_avail.borrow_mut();
                st.tray_installed = installed;
                st.last_synced_title = cur.tray_title();
                st.last_synced_badge = cur.badge_label();
            }
        },
    );

    rsx! {
        view {}
    }
}

#[component]
fn MonitorPopover() -> Element {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);
    let m = atom.get();
    let status_label = if m.paused { "Paused" } else { "Live" };
    let status_variant = if m.paused {
        BadgeVariant::Warning
    } else {
        BadgeVariant::Success
    };

    rsx! {
        ThemeProvider {
            Card {
                variant: CardVariant::Elevated,
                Col {
                    gap: 10.0,
                    Row {
                        gap: 8.0,
                        text { "Menubar Monitor" }
                        Badge { label: status_label, variant: status_variant }
                    }
                    Separator {}
                    Col {
                        gap: 4.0,
                        text { "CPU Usage: {m.cpu_pct}%" }
                        text { "Memory: {m.memory_mb} MB" }
                        text { "Refresh: {m.refresh_interval_ms} ms" }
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
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |_| {
                                if let (_, Some(scene)) = direct_clients(&host) {
                                    let _ = scene.open_surface(settings_window_spec());
                                }
                            },
                            "Settings…"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MonitorSettings() -> Element {
    let atom = use_shared_atom(&MONITOR_STATE);
    let m = atom.get();

    rsx! {
        ThemeProvider {
            Card {
                variant: CardVariant::Elevated,
                Col {
                    gap: 12.0,
                    text { "Menubar Monitor Settings" }
                    Separator {}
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
                        text { "Alert badge: {m.alert_badge}" }
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |_| {
                                MONITOR_STATE.with_mut(|s| s.alert_badge = !s.alert_badge);
                            },
                            if m.alert_badge { "Disable Badge" } else { "Enable Badge" }
                        }
                    }
                    Row {
                        gap: 8.0,
                        text { "Current CPU: {m.cpu_pct}% ({m.refresh_interval_ms} ms)" }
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
                                MONITOR_STATE.set(MonitorMetrics::default());
                            },
                            "Reset"
                        }
                    }
                }
            }
        }
    }
}

/// Convenience helper creating a `DioxusMultiSurfaceNveApp` for tests and static hosts.
#[must_use]
pub fn create_multi_surface_app(surface_id: SurfaceId) -> DioxusMultiSurfaceNveApp<MenubarMonitorApp> {
    DioxusMultiSurfaceNveApp::create(surface_id)
}

#[cfg(feature = "cdylib-export")]
nve_engine::export_nve_app!(DioxusMultiSurfaceNveApp<MenubarMonitorApp>);
