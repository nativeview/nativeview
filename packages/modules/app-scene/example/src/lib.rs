//! Multi-platform reference app for `nativeview-app-scene` (`0x001A`) and `nativeview-desktop-menu` v2.
//!
//! Routes `"controller"`, `"popover"`, `"settings"`, `"sheet"`, and `"pip"` inside one shared
//! `ReactiveMultiSurfaceApp` cdylib (`[INV:multi-surface-shared-dylib]`) with zero-alloc
//! `SharedAtom<MonitorMetrics>` cross-surface wakes (`[INV:cross-surface-reactive-wake]`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod controller;
pub mod icons;
pub mod model;
pub mod surfaces;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_app::{ReactiveMultiSurfaceApp, ReactiveMultiSurfaceNvApp, SurfaceMountCtx};
use nativeview_engine::NvApp;
use nativeview_view::AnyView;

use controller::DemoController;
pub use icons::build_tray_icon_frames;
pub use model::{
    MENU_ITEM_CYCLE_PRESENCE, MENU_ITEM_OPEN_FLYOUT, MENU_ITEM_QUIT, MENU_ITEM_SETTINGS,
    MONITOR_STATE, MonitorMetrics, TRAY_ID, next_presence, pip_window_spec, popover_flyout_spec,
    popover_primary_fallback_spec, settings_window_spec, sheet_modal_spec,
};
use surfaces::{DemoPip, DemoPopover, DemoSettings, DemoSheet};

/// Multi-surface NV application routing `"controller"`, `"popover"`, `"settings"`, `"sheet"`,
/// and `"pip"`.
pub struct AppSceneDemoApp;

impl ReactiveMultiSurfaceApp for AppSceneDemoApp {
    fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
        // Desktop shells in accessory/adaptive mode pass `"controller"` explicitly; mobile and
        // single-surface hosts boot without `surface_key` and render the interactive UI directly.
        "popover"
    }

    fn mount_surface(ctx: SurfaceMountCtx) -> AnyView {
        let surface_id = ctx.surface_id();
        match ctx.surface_key() {
            "controller" => AnyView::new(DemoController::new(surface_id)),
            "popover" => AnyView::new(DemoPopover::new(surface_id)),
            "settings" => AnyView::new(DemoSettings::new(surface_id)),
            "sheet" => AnyView::new(DemoSheet::new(surface_id)),
            "pip" => AnyView::new(DemoPip::new(surface_id)),
            _ => AnyView::new(DemoPopover::new(surface_id)),
        }
    }
}

/// Convenience helper creating a `ReactiveMultiSurfaceNvApp` for tests and static hosts.
#[must_use]
pub fn create_multi_surface_app(
    surface_id: SurfaceId,
) -> ReactiveMultiSurfaceNvApp<AppSceneDemoApp> {
    ReactiveMultiSurfaceNvApp::create(surface_id)
}

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(ReactiveMultiSurfaceNvApp<AppSceneDemoApp>);
