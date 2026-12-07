//! Real CPU-Skia verification of `packages/modules/desktop-menu/example`:
//! - Non-blank paint and pixel-distinct menu/tray transitions via `run_desktop_menu_smoke`,
//! - Cropped inspector-card pixel updates across `set_app_menu`, `set_tray_icon`, and `remove_tray_icon`,
//! - `DesktopMenuDesktopBridge` global Direct-FFI ops registration (`NvModStatus::Ok`) and
//!   post-drop null unregistration check (serialized via `BRIDGE_TEST_LOCK`).
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Mutex;

use nativeview_abi::{get_direct_host_ops, FrameId, InterfaceId, NvModStatus};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
};
use nativeview_desktop_menu::{
    NvModDesktopMenuHostOps, NV_MOD_DESKTOP_MENU_SCHEMA_HASH, NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nativeview_desktop_menu_showcase::create_desktop_menu_surface;
use nativeview_desktop_menu_showcase::desktop::{
    global_direct_host_env, run_desktop_menu_smoke, DesktopMenuDesktopBridge, WINDOW_HEIGHT,
    WINDOW_WIDTH,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};

static BRIDGE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn skia_headless_smoke_renders_and_exercises_menu_and_tray_lifecycle() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let report = run_desktop_menu_smoke(None).expect("desktop-menu Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.menu_pixels_distinct);
    assert!(report.tray_pixels_distinct);
    assert!(report.tray_removed_distinct);
}

#[test]
fn skia_cropped_inspector_card_updates_pixels_across_menu_and_tray_actions() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = DesktopMenuDesktopBridge::new();
    assert_eq!(bridge.registration_status(), NvModStatus::Ok);

    let mut app = ReactiveRuntimeApp::new(create_desktop_menu_surface());
    let _ = app.bind_direct_host_sync(Some(global_direct_host_env()));

    let mut backend = SkiaBackend::new();
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;

    let initial_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "desktop-menu-inspector-card",
        2,
    )
    .expect("render initial inspector card");
    assert!(has_non_uniform_pixels(&initial_card.rgba));

    press_test_id(app.surface_mut(), "action-set-app-menu").expect("press action-set-app-menu");
    press_test_id(app.surface_mut(), "action-set-tray").expect("press action-set-tray");
    let active_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "desktop-menu-inspector-card",
        2,
    )
    .expect("render active menu+tray inspector card");
    assert_ne!(
        active_card.rgba, initial_card.rgba,
        "cropped inspector card must change pixels after installing app menu and tray"
    );

    press_test_id(app.surface_mut(), "action-remove-tray").expect("press action-remove-tray");
    let removed_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "desktop-menu-inspector-card",
        2,
    )
    .expect("render post-remove inspector card");
    assert_ne!(
        removed_card.rgba, active_card.rgba,
        "cropped inspector card must change pixels after removing tray"
    );

    let _ = app.bind_direct_host_sync(None);
    drop(bridge);
}

#[test]
fn desktop_menu_bridge_registers_and_unregisters_direct_ffi_ops() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = DesktopMenuDesktopBridge::new();
    assert_eq!(
        bridge.registration_status(),
        NvModStatus::Ok,
        "DesktopMenuDesktopBridge::register_global must return NvModStatus::Ok"
    );

    let ptr = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_DESKTOP_MENU_SERVICE_ID.0),
        NV_MOD_DESKTOP_MENU_SCHEMA_HASH,
        core::mem::size_of::<NvModDesktopMenuHostOps>(),
    );
    assert!(
        !ptr.is_null(),
        "DesktopMenuDesktopBridge must register NV_MOD_DESKTOP_MENU_SERVICE_ID in global Direct-FFI table"
    );

    drop(bridge);
    let after_drop = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_DESKTOP_MENU_SERVICE_ID.0),
        NV_MOD_DESKTOP_MENU_SCHEMA_HASH,
        core::mem::size_of::<NvModDesktopMenuHostOps>(),
    );
    assert!(
        after_drop.is_null(),
        "dropping DesktopMenuDesktopBridge must unregister NV_MOD_DESKTOP_MENU_SERVICE_ID cleanly"
    );
}
