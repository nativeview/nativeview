//! Desktop Skia window runner and headless CPU-Skia smoke verifier wiring pure-spec
//! `MemoryDesktopMenu` into Direct-FFI (`OwnedHostOps<NvModDesktopMenuHostOps>`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, ColorRgba, FrameId, NvDirectHostEnv, NvModStatus, OwnedHostOps,
    SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_desktop_menu::{
    box_desktop_menu_host_ops, MemoryDesktopMenu, NvModDesktopMenuHostOps,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};

use crate::app::DesktopMenuShowcaseApp;
use crate::create_desktop_menu_surface;
use crate::state::{ITEM_FILE_AUTOSAVE, SHOWCASE_TRAY_ID};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 720;

/// Returns a Direct-FFI host environment bound to the process global ops table.
#[must_use]
pub fn global_direct_host_env() -> NvDirectHostEnv {
    NvDirectHostEnv {
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        get_host_ops: Some(get_direct_host_ops),
        ..NvDirectHostEnv::EMPTY
    }
}

/// Pure-spec [`DesktopHostBridge`] registering [`MemoryDesktopMenu`] into the process Direct-FFI
/// ops table (`NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`) and unregistering cleanly on drop.
pub struct DesktopMenuDesktopBridge {
    core: Arc<CoreHostServices>,
    backend: Arc<MemoryDesktopMenu>,
    _menu_ops: OwnedHostOps<NvModDesktopMenuHostOps>,
}

impl DesktopMenuDesktopBridge {
    /// Creates a pure-spec bridge backed by a fresh [`MemoryDesktopMenu`], returning the exact
    /// [`NvModStatus`] if global Direct-FFI ops registration fails.
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryDesktopMenu::new()))
    }

    /// Creates a bridge backed by an explicit [`MemoryDesktopMenu`] instance, returning the exact
    /// [`NvModStatus`] if global Direct-FFI ops registration fails.
    pub fn try_with_backend(backend: Arc<MemoryDesktopMenu>) -> Result<Self, NvModStatus> {
        let ops = box_desktop_menu_host_ops(Arc::clone(&backend));
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            backend,
            _menu_ops: ops,
        })
    }

    /// Returns the underlying [`MemoryDesktopMenu`] backend.
    #[must_use]
    pub fn backend(&self) -> &Arc<MemoryDesktopMenu> {
        &self.backend
    }
}

impl DesktopHostBridge for DesktopMenuDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_desktop_menu_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopMenuSmokeReport {
    pub rendered_non_blank: bool,
    pub menu_pixels_distinct: bool,
    pub tray_pixels_distinct: bool,
    pub tray_removed_distinct: bool,
}

fn theme_clear_color() -> ColorRgba {
    ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base
}

/// Executes a headless CPU-Skia verification pass driving [`DesktopMenuShowcaseApp`] over
/// [`DesktopMenuDesktopBridge`] + [`global_direct_host_env`], confirming non-blank paint,
/// pixel-distinct app-menu installation & patching, tray install/patch/anchor, and tray removal.
pub fn run_desktop_menu_smoke(
    screenshot_path: Option<&Path>,
) -> Result<DesktopMenuSmokeReport, String> {
    let clear = theme_clear_color();
    {
        let bridge = DesktopMenuDesktopBridge::try_new()
            .map_err(|st| format!("DesktopMenuDesktopBridge register_global failed: {st:?}"))?;

        let mut app = ReactiveRuntimeApp::new(create_desktop_menu_surface());
        let _ = app.bind_direct_host_sync(Some(global_direct_host_env()));

        let mut skia = SkiaBackend::new();
        let initial = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "desktop-menu-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&initial.rgba) {
            return Err("desktop-menu showcase root rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "action-set-app-menu")?;
        press_test_id(app.surface_mut(), "action-toggle-autosave")?;
        press_test_id(app.surface_mut(), "action-show-context")?;
        let after_menu = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "desktop-menu-showcase-root",
            0,
        )?;
        let app_menu = bridge.backend().app_menu();
        let autosave_off = app_menu
            .iter()
            .find(|item| item.id == ITEM_FILE_AUTOSAVE)
            .is_some_and(|item| !item.checked);
        if app_menu.is_empty() || !autosave_off || bridge.backend().context_requests().len() != 1 {
            return Err("menu/patch/context actions did not update MemoryDesktopMenu".to_owned());
        }
        if after_menu.rgba == initial.rgba {
            return Err("installing app menu & context popup produced identical pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "action-set-tray")?;
        press_test_id(app.surface_mut(), "action-update-tray")?;
        press_test_id(app.surface_mut(), "action-query-anchor")?;
        let after_tray = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "desktop-menu-showcase-root",
            0,
        )?;
        if bridge.backend().tray_icon(SHOWCASE_TRAY_ID).is_none() {
            return Err("installing tray icon did not populate MemoryDesktopMenu".to_owned());
        }
        if after_tray.rgba == after_menu.rgba {
            return Err("installing & patching tray produced identical Skia pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "action-remove-tray")?;
        let after_remove = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "desktop-menu-showcase-root",
            0,
        )?;
        if bridge.backend().tray_count() != 0 {
            return Err("removing tray icon did not clear MemoryDesktopMenu".to_owned());
        }
        if after_remove.rgba == after_tray.rgba {
            return Err("removing tray icon produced identical Skia pixels".to_owned());
        }

        let _ = app.bind_direct_host_sync(None);
    }

    if let Some(path) = screenshot_path {
        let bridge = DesktopMenuDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot desktop-menu Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            desktop_menu_window_options(),
            path.to_path_buf(),
            Arc::new(bridge),
            DesktopMenuShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(DesktopMenuSmokeReport {
        rendered_non_blank: true,
        menu_pixels_distinct: true,
        tray_pixels_distinct: true,
        tray_removed_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Desktop Menu showcase window.
#[must_use]
pub fn desktop_menu_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Desktop Menu Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`DesktopMenuDesktopBridge`].
pub fn run_desktop_menu_desktop() -> Result<(), DesktopHostError> {
    let bridge = DesktopMenuDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register desktop-menu Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(
        desktop_menu_window_options(),
        Arc::new(bridge),
        DesktopMenuShowcaseApp::new,
    )
}
