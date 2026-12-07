//! Desktop Skia runner and headless CPU-Skia smoke verifier wiring pure-spec
//! `MemorySecureStore` into Direct-FFI (`OwnedHostOps<NvModSecureStoreHostOps>`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, NvModStatus, OwnedHostOps};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_secure_store::{
    box_secure_store_host_ops, MemorySecureStore, NvModSecureStoreHostOps,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};
use nv_runtime::direct::DirectHostPump;

use crate::app::SecureStoreShowcaseApp;
use crate::create_secure_store_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 600;

/// Pure-spec [`DesktopHostBridge`] registering [`MemorySecureStore`] into the process Direct-FFI
/// ops table (`NV_MOD_SECURE_STORE_SERVICE_ID = 0x0012`) and unregistering cleanly on drop.
pub struct SecureStoreDesktopBridge {
    core: Arc<CoreHostServices>,
    backend: Arc<MemorySecureStore>,
    _ops: OwnedHostOps<NvModSecureStoreHostOps>,
}

impl SecureStoreDesktopBridge {
    /// Creates a pure-spec bridge backed by a fresh [`MemorySecureStore`], failing fast if global
    /// Direct-FFI registration returns a non-`Ok` status.
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemorySecureStore::new()))
    }

    /// Creates a bridge backed by an explicit [`MemorySecureStore`] instance.
    pub fn try_with_backend(backend: Arc<MemorySecureStore>) -> Result<Self, NvModStatus> {
        let ops = box_secure_store_host_ops(Arc::clone(&backend));
        let status = ops.register_global();
        if status != NvModStatus::Ok {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            backend,
            _ops: ops,
        })
    }

    /// Returns the underlying [`MemorySecureStore`] backend.
    #[must_use]
    pub fn backend(&self) -> &Arc<MemorySecureStore> {
        &self.backend
    }
}

impl DesktopHostBridge for SecureStoreDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_secure_store_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecureStoreSmokeReport {
    pub rendered_non_blank: bool,
    pub set_get_pixels_distinct: bool,
    pub reveal_pixels_distinct: bool,
    pub delete_pixels_distinct: bool,
}

/// Default [`DesktopPreviewOptions`] for the interactive Secure Store showcase window.
#[must_use]
pub fn secure_store_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Secure Store Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Runs a headless CPU-Skia verification pass driving `SecureStoreShowcaseApp` through
/// [`SecureStoreDesktopBridge`] (`set` -> `get` -> `reveal` -> `delete`), asserting distinct
/// rendered inspector pixels at every transition.
pub fn run_secure_store_smoke(
    screenshot_path: Option<&Path>,
) -> Result<SecureStoreSmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;
    let report = {
        let bridge = SecureStoreDesktopBridge::try_new()
            .map_err(|st| format!("SecureStoreDesktopBridge register_global failed: {st:?}"))?;
        let pump = DirectHostPump::new();
        let mut app = ReactiveRuntimeApp::new(create_secure_store_surface());
        let _ = app.bind_direct_host_sync(Some(pump.env()));
        let mut skia = SkiaBackend::new();

        let initial_root = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "secure-store-showcase-root",
            0,
        )?;
        let initial_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "secure-store-inspector",
            0,
        )?;

        press_test_id(app.surface_mut(), "action-set")?;
        press_test_id(app.surface_mut(), "action-get")?;
        let loaded_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "secure-store-inspector",
            0,
        )?;

        press_test_id(app.surface_mut(), "action-toggle-reveal")?;
        let revealed_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "secure-store-inspector",
            0,
        )?;

        press_test_id(app.surface_mut(), "action-delete")?;
        let deleted_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(5),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "secure-store-inspector",
            0,
        )?;

        let _ = app.bind_direct_host_sync(None);
        drop(pump);
        drop(bridge);

        SecureStoreSmokeReport {
            rendered_non_blank: has_non_uniform_pixels(&initial_root.rgba),
            set_get_pixels_distinct: loaded_card.rgba != initial_card.rgba,
            reveal_pixels_distinct: revealed_card.rgba != loaded_card.rgba,
            delete_pixels_distinct: deleted_card.rgba != revealed_card.rgba,
        }
    };

    if let Some(path) = screenshot_path {
        let shot_bridge = SecureStoreDesktopBridge::try_new()
            .map_err(|st| format!("screenshot bridge register_global failed: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            secure_store_window_options(),
            path.to_path_buf(),
            Arc::new(shot_bridge),
            SecureStoreShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(report)
}

/// Launches the interactive Desktop Skia window hosting `SecureStoreShowcaseApp`.
pub fn run_secure_store_desktop() -> Result<(), DesktopHostError> {
    let bridge = SecureStoreDesktopBridge::try_new()
        .map_err(|st| DesktopHostError::Window(format!("register_global failed: {st:?}")))?;
    run_reactive_app_with_bridge(
        secure_store_window_options(),
        Arc::new(bridge),
        SecureStoreShowcaseApp::new,
    )
}
