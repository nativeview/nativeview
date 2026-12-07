//! Real CPU-Skia verification of `packages/modules/system-env/example`:
//! - Non-blank paint and pixel-distinct Light -> Dark -> High-Contrast + RTL transitions via
//!   `run_system_env_smoke`,
//! - Cropped inspector-card pixel updates across preset mutations and `action-refresh`,
//! - `SystemEnvDesktopBridge` global Direct-FFI ops registration (`NvModStatus::Ok`) and
//!   post-drop null unregistration check (serialized via `BRIDGE_TEST_LOCK`).
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{get_direct_host_ops, FrameId, InterfaceId, NvModStatus};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
};
use nativeview_system_env::{
    parse_locale_tag, NvModSystemEnvHostOps, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_system_env_showcase::create_system_env_surface_with_memory;
use nativeview_system_env_showcase::desktop::{
    run_system_env_smoke, system_env_direct_host_env, SystemEnvDesktopBridge, WINDOW_HEIGHT,
    WINDOW_WIDTH,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};

static BRIDGE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn skia_headless_smoke_renders_and_exercises_theme_and_locale_transitions() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let report = run_system_env_smoke(None).expect("system-env Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.dark_preset_distinct);
    assert!(report.high_contrast_rtl_distinct);
}

#[test]
fn skia_cropped_inspector_card_changes_pixels_across_refresh_and_presets() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = SystemEnvDesktopBridge::new();
    assert_eq!(bridge.registration_status(), NvModStatus::Ok);

    let mut app = ReactiveRuntimeApp::new(create_system_env_surface_with_memory(Arc::clone(
        bridge.backend(),
    )));
    let _ = app.bind_direct_host_sync(Some(system_env_direct_host_env()));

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
        "system-env-inspector-card",
        2,
    )
    .expect("render initial inspector card");
    assert!(has_non_uniform_pixels(&initial_card.rgba));

    press_test_id(app.surface_mut(), "preset-theme-high-contrast")
        .expect("press preset-theme-high-contrast");
    let hc_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "system-env-inspector-card",
        2,
    )
    .expect("render high-contrast inspector card");
    assert_ne!(
        hc_card.rgba, initial_card.rgba,
        "cropped inspector card must change pixels after switching to High Contrast"
    );

    bridge.backend().set_locale(parse_locale_tag(
        "he_IL.UTF-8",
        Some("Asia/Jerusalem".to_owned()),
        true,
    ));
    press_test_id(app.surface_mut(), "action-refresh").expect("press action-refresh");
    let refreshed_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "system-env-inspector-card",
        2,
    )
    .expect("render refreshed inspector card");
    assert_ne!(
        refreshed_card.rgba, hc_card.rgba,
        "cropped inspector card must change pixels after external locale mutation + Refresh"
    );

    let _ = app.bind_direct_host_sync(None);
    drop(bridge);
}

#[test]
fn system_env_bridge_registers_and_unregisters_direct_ffi_ops() {
    let _guard = BRIDGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = SystemEnvDesktopBridge::new();
    assert_eq!(
        bridge.registration_status(),
        NvModStatus::Ok,
        "SystemEnvDesktopBridge::register_global must return NvModStatus::Ok"
    );

    let ptr = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_SYSTEM_ENV_SERVICE_ID.0),
        NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
        core::mem::size_of::<NvModSystemEnvHostOps>(),
    );
    assert!(
        !ptr.is_null(),
        "SystemEnvDesktopBridge must register NV_MOD_SYSTEM_ENV_SERVICE_ID in global Direct-FFI table"
    );

    drop(bridge);
    let after_drop = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_SYSTEM_ENV_SERVICE_ID.0),
        NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
        core::mem::size_of::<NvModSystemEnvHostOps>(),
    );
    assert!(
        after_drop.is_null(),
        "dropping SystemEnvDesktopBridge must unregister NV_MOD_SYSTEM_ENV_SERVICE_ID cleanly"
    );
}
