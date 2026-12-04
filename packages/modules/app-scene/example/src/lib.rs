//! Multi-platform reference app for `nativeview-app-scene` (`0x001A`) and `nativeview-desktop-menu` v2.
//!
//! Routes `"controller"`, `"popover"`, `"settings"`, `"sheet"`, and `"pip"` inside one shared
//! `DioxusMultiSurfaceApp` cdylib (`[INV:multi-surface-shared-dylib]`) with zero-alloc
//! `SharedAtom<MonitorMetrics>` cross-surface wakes (`[INV:cross-surface-reactive-wake]`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod controller;
pub mod icons;
pub mod model;
pub mod surfaces;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{DioxusMultiSurfaceApp, DioxusMultiSurfaceNvApp, SurfaceMountCtx};
use nativeview_engine::NvApp;

use controller::DemoController;
pub use icons::build_tray_icon_frames;
pub use model::{
    next_presence, pip_window_spec, popover_flyout_spec, popover_primary_fallback_spec,
    settings_window_spec, sheet_modal_spec, MonitorMetrics, MENU_ITEM_CYCLE_PRESENCE,
    MENU_ITEM_OPEN_FLYOUT, MENU_ITEM_QUIT, MENU_ITEM_SETTINGS, MONITOR_STATE, TRAY_ID,
};
use surfaces::{DemoPip, DemoPopover, DemoSettings, DemoSheet};

/// Multi-surface NV application routing `"controller"`, `"popover"`, `"settings"`, `"sheet"`,
/// and `"pip"`.
pub struct AppSceneDemoApp;

impl DioxusMultiSurfaceApp for AppSceneDemoApp {
    fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
        // Desktop shells in accessory/adaptive mode pass `"controller"` explicitly; mobile and
        // single-surface hosts boot without `surface_key` and render the interactive UI directly.
        "popover"
    }

    fn mount_surface(ctx: SurfaceMountCtx) -> Element {
        let surface_id = ctx.surface_id();
        match ctx.surface_key() {
            "controller" => rsx! { DemoController { surface_id } },
            "popover" => rsx! { DemoPopover { surface_id } },
            "settings" => rsx! { DemoSettings { surface_id } },
            "sheet" => rsx! { DemoSheet { surface_id } },
            "pip" => rsx! { DemoPip { surface_id } },
            _ => rsx! { DemoPopover { surface_id } },
        }
    }
}

/// Convenience helper creating a `DioxusMultiSurfaceNvApp` for tests and static hosts.
#[must_use]
pub fn create_multi_surface_app(surface_id: SurfaceId) -> DioxusMultiSurfaceNvApp<AppSceneDemoApp> {
    DioxusMultiSurfaceNvApp::create(surface_id)
}

#[cfg(feature = "cdylib-export")]
nativeview_engine::export_nv_app!(DioxusMultiSurfaceNvApp<AppSceneDemoApp>);
