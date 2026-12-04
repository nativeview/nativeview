//! Headless controller surface (`"controller"`): installs multi-DPI tray icon, handles
//! left/right tray clicks, presence/badge sync, close-veto fallback, and tray recovery.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_app_scene::spec::AppSceneBackend as DirectAppSceneOps;
use nativeview_app_scene::{
    AppPresence, AppSceneEvent, DirectAppSceneClient, EVENT_DISPLAYS_CHANGED,
    EVENT_PRESENCE_CHANGED, EVENT_SURFACE_LIFECYCLE, NV_MOD_APP_SCENE_SERVICE_ID,
    SurfaceLifecycleKind,
};
use nativeview_desktop_menu::spec::DesktopMenuBackend as DirectDesktopMenuOps;
use nativeview_desktop_menu::{
    DesktopMenuEvent, DirectDesktopMenuClient, EVENT_MENU_ACTION, EVENT_TRAY_ACTIVATED,
    EVENT_TRAY_AVAILABILITY_CHANGED, MenuBuilder, NV_MOD_DESKTOP_MENU_SERVICE_ID, TrayIconPatch,
    TrayIconSpec, TrayTrigger,
};
use nativeview_reactive::{create_effect, on_cleanup, untrack, use_shared_atom};
use nativeview_view::{Node, Show, View, component};

use crate::icons::build_tray_icon_frames;
use crate::model::{
    MENU_ITEM_CYCLE_PRESENCE, MENU_ITEM_OPEN_FLYOUT, MENU_ITEM_QUIT, MENU_ITEM_SEPARATOR,
    MENU_ITEM_SETTINGS, MONITOR_STATE, MonitorMetrics, TRAY_ID, direct_clients, next_presence,
    popover_flyout_spec, popover_primary_fallback_spec, settings_window_spec,
};
use crate::surfaces::DemoPopover;

struct ControllerSyncState {
    installed_rev: u64,
    tray_installed: bool,
    last_synced_title: String,
    last_synced_badge: Option<String>,
    last_synced_presence: AppPresence,
}

impl Default for ControllerSyncState {
    fn default() -> Self {
        Self {
            installed_rev: 0,
            tray_installed: false,
            last_synced_title: String::new(),
            last_synced_badge: None,
            last_synced_presence: AppPresence::Adaptive,
        }
    }
}

pub(crate) fn open_settings_singleton(scene: &DirectAppSceneClient) {
    if let Ok(sid) = scene.open_surface(settings_window_spec()) {
        MONITOR_STATE.with_mut(|s| {
            s.settings_surface_id = Some(sid);
        });
    }
}

fn install_tray_or_fallback(
    menu: &DirectDesktopMenuClient,
    scene: &DirectAppSceneClient,
    metrics: &MonitorMetrics,
) -> bool {
    let caps = scene.capabilities().ok();
    let displays = scene.list_displays().unwrap_or_default();
    let has_tray = menu.capabilities().is_ok_and(|c| c.has_system_tray);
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
        s.tray_available = has_tray;
        s.tray_installed = has_tray;
    });

    if !has_tray {
        let _ = scene.open_surface(popover_primary_fallback_spec());
        return false;
    }

    let _ = scene.set_app_presence(metrics.presence);
    let menu_items = MenuBuilder::new()
        .action(MENU_ITEM_OPEN_FLYOUT, "Open Flyout", "CmdOrCtrl+O")
        .action(MENU_ITEM_SETTINGS, "Settings…", "CmdOrCtrl+,")
        .action(MENU_ITEM_CYCLE_PRESENCE, "Cycle Presence", "CmdOrCtrl+P")
        .separator(MENU_ITEM_SEPARATOR)
        .action(MENU_ITEM_QUIT, "Quit App Scene Demo", "CmdOrCtrl+Q")
        .build_items()
        .unwrap_or_default();
    let spec = TrayIconSpec {
        tray_id: TRAY_ID,
        title: metrics.tray_title(),
        tooltip: "NV App Scene Demo".to_owned(),
        accessible_label: "NV App Scene Demo".to_owned(),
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

#[component]
pub(crate) fn DemoController(surface_id: SurfaceId) -> impl View {
    let host = use_direct_host();
    let atom = use_shared_atom(&MONITOR_STATE);

    MONITOR_STATE.with_mut(|s| s.controller_mounted = true);
    on_cleanup(|| {
        MONITOR_STATE.with_mut(|s| s.controller_mounted = false);
    });

    let sync = Rc::new(RefCell::new(ControllerSyncState::default()));

    // Single sync owner: install tray on host bind and mirror live `MONITOR_STATE` mutations into
    // tray title, presence, and badge.
    let host_sync = host.clone();
    let sync_eff = Rc::clone(&sync);
    create_effect(move || {
        let rev = host_sync.binding_revision();
        let metrics = atom.get();
        untrack(|| {
            let (menu_opt, scene_opt) = direct_clients(&host_sync);
            if rev != sync_eff.borrow().installed_rev
                && let (Some(menu), Some(scene)) = (menu_opt.as_ref(), scene_opt.as_ref())
            {
                sync_eff.borrow_mut().installed_rev = rev;
                let installed = install_tray_or_fallback(menu, scene, &metrics);
                let mut st = sync_eff.borrow_mut();
                st.tray_installed = installed;
                st.last_synced_title = metrics.tray_title();
                st.last_synced_badge = metrics.badge_label();
                st.last_synced_presence = metrics.presence;
            }

            if let (Some(menu), Some(scene)) = (menu_opt.as_ref(), scene_opt.as_ref()) {
                if sync_eff.borrow().tray_installed {
                    let title = metrics.tray_title();
                    if title != sync_eff.borrow().last_synced_title {
                        let _ = menu.update_tray_icon(TrayIconPatch {
                            tray_id: TRAY_ID,
                            title: Some(title.clone()),
                            tooltip: None,
                            visible: None,
                        });
                        sync_eff.borrow_mut().last_synced_title = title;
                    }
                    if metrics.presence != sync_eff.borrow().last_synced_presence {
                        let _ = scene.set_app_presence(metrics.presence);
                        sync_eff.borrow_mut().last_synced_presence = metrics.presence;
                    }
                }
                let badge = metrics.badge_label();
                if badge != sync_eff.borrow().last_synced_badge {
                    let _ = scene.set_app_badge(badge.clone());
                    sync_eff.borrow_mut().last_synced_badge = badge;
                }
            }
        });
    });

    // Tray click -> toggle anchored flyout popover.
    let host_tray = host.clone();
    use_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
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
                let chrome = MONITOR_STATE.get().flyout_chrome;
                let _ = scene.toggle_surface(popover_flyout_spec(Some(anchor), chrome));
            }
        },
    );

    // Tray right-click menu actions (Open Flyout, Settings…, Cycle Presence, Quit).
    let host_menu = host.clone();
    let sync_menu = Rc::clone(&sync);
    use_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_MENU_ACTION,
        move |payload| {
            let Some(DesktopMenuEvent::MenuAction { item_id, .. }) =
                DesktopMenuEvent::read_direct(EVENT_MENU_ACTION, payload)
            else {
                return;
            };
            if let (Some(menu), Some(scene)) = direct_clients(&host_menu) {
                match item_id {
                    MENU_ITEM_OPEN_FLYOUT => {
                        let anchor = menu.get_tray_anchor_rect(TRAY_ID).ok().flatten();
                        let chrome = MONITOR_STATE.get().flyout_chrome;
                        let _ = scene.open_surface(popover_flyout_spec(anchor, chrome));
                    }
                    MENU_ITEM_SETTINGS => open_settings_singleton(&scene),
                    MENU_ITEM_CYCLE_PRESENCE => {
                        let next = next_presence(MONITOR_STATE.get().presence);
                        MONITOR_STATE.with_mut(|s| s.presence = next);
                        sync_menu.borrow_mut().last_synced_presence = next;
                        let _ = scene.set_app_presence(next);
                    }
                    MENU_ITEM_QUIT => {
                        let _ = scene.request_app_quit();
                    }
                    _ => {}
                }
            }
        },
    );

    // Live tray availability changes -> fall back to Primary on loss, re-install on recovery.
    let host_avail = host.clone();
    let sync_avail = Rc::clone(&sync);
    use_direct_event(
        NV_MOD_DESKTOP_MENU_SERVICE_ID,
        EVENT_TRAY_AVAILABILITY_CHANGED,
        move |payload| {
            let Some(DesktopMenuEvent::TrayAvailabilityChanged { available }) =
                DesktopMenuEvent::read_direct(EVENT_TRAY_AVAILABILITY_CHANGED, payload)
            else {
                return;
            };
            if !available {
                sync_avail.borrow_mut().tray_installed = false;
                MONITOR_STATE.with_mut(|s| {
                    s.tray_available = false;
                    s.tray_installed = false;
                });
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
                st.last_synced_presence = cur.presence;
            }
        },
    );

    // Surface lifecycle events: respond to every surface NOT actively owned by a mounted
    // `DemoSettings` instance so sibling windows (`"pip"`, `"sheet"`, `"popover"`) stay closable
    // while `"settings"` is open.
    let host_life = host.clone();
    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_SURFACE_LIFECYCLE,
        move |payload| {
            let Some(AppSceneEvent::SurfaceLifecycle {
                surface_id: target_id,
                kind,
            }) = AppSceneEvent::read_direct(EVENT_SURFACE_LIFECYCLE, payload)
            else {
                return;
            };
            let cur = MONITOR_STATE.get();
            match kind {
                SurfaceLifecycleKind::CloseRequested
                    if !(cur.settings_surface_mounted
                        && cur.settings_surface_id == Some(target_id.raw())) =>
                {
                    let allow = !(cur.veto_settings_close
                        && cur.settings_surface_id == Some(target_id.raw()));
                    if !allow {
                        MONITOR_STATE.with_mut(|s| {
                            s.vetoed_close_count = s.vetoed_close_count.saturating_add(1);
                        });
                    }
                    if let (_, Some(scene)) = direct_clients(&host_life) {
                        let _ = scene.respond_close_request(target_id.raw(), allow);
                    }
                }
                SurfaceLifecycleKind::Closed
                    if cur.settings_surface_id == Some(target_id.raw()) =>
                {
                    MONITOR_STATE.with_mut(|s| s.settings_surface_id = None);
                }
                _ => {}
            }
        },
    );

    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_DISPLAYS_CHANGED,
        move |payload| {
            if let Some(AppSceneEvent::DisplaysChanged { displays }) =
                AppSceneEvent::read_direct(EVENT_DISPLAYS_CHANGED, payload)
            {
                MONITOR_STATE.with_mut(|s| s.displays = displays);
            }
        },
    );

    let sync_pres = Rc::clone(&sync);
    use_direct_event(
        NV_MOD_APP_SCENE_SERVICE_ID,
        EVENT_PRESENCE_CHANGED,
        move |payload| {
            if let Some(AppSceneEvent::PresenceChanged { presence }) =
                AppSceneEvent::read_direct(EVENT_PRESENCE_CHANGED, payload)
            {
                sync_pres.borrow_mut().last_synced_presence = presence;
                MONITOR_STATE.with_mut(|s| s.presence = presence);
            }
        },
    );

    // If `desktop-menu` is absent (mobile or tray-less host that mounted `"controller"`), render
    // the interactive UI directly instead of hanging on an empty headless view.
    let host_fallback = host;
    Show::new(
        move || {
            let _rev = host_fallback.binding_revision();
            direct_clients(&host_fallback).0.is_none()
        },
        move || DemoPopover::new(surface_id),
    )
    .fallback(Node::new)
}
