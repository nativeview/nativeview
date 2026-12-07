//! Desktop Skia window runner and headless CPU-Skia smoke verifier wiring pure-spec
//! `MemorySystemEnv` into Direct-FFI (`OwnedHostOps<NvModSystemEnvHostOps>`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, ColorScheme, ContrastLevel, FrameId, NvDirectHostEnv, NvModStatus,
    OwnedHostOps, SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_system_env::{
    box_system_env_host_ops, MemorySystemEnv, NvModSystemEnvHostOps, TextDirection,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};

use crate::app::system_env_showcase_with_memory;
use crate::create_system_env_surface_with_memory;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 700;

/// Returns a Direct-FFI host environment bound to the process global ops table.
#[must_use]
pub fn system_env_direct_host_env() -> NvDirectHostEnv {
    NvDirectHostEnv {
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        get_host_ops: Some(get_direct_host_ops),
        ..NvDirectHostEnv::EMPTY
    }
}

/// Pure-spec [`DesktopHostBridge`] registering [`MemorySystemEnv`] into the process Direct-FFI
/// ops table (`NV_MOD_SYSTEM_ENV_SERVICE_ID = 0x0014`) and unregistering cleanly on drop.
pub struct SystemEnvDesktopBridge {
    core: Arc<CoreHostServices>,
    backend: Arc<MemorySystemEnv>,
    registration_status: NvModStatus,
    _env_ops: OwnedHostOps<NvModSystemEnvHostOps>,
}

impl Default for SystemEnvDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemEnvDesktopBridge {
    /// Creates a pure-spec bridge backed by a fresh [`MemorySystemEnv`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_backend(Arc::new(MemorySystemEnv::new()))
    }

    /// Creates a bridge backed by an explicit [`MemorySystemEnv`] instance.
    #[must_use]
    pub fn with_backend(backend: Arc<MemorySystemEnv>) -> Self {
        let ops = box_system_env_host_ops(Arc::clone(&backend));
        let registration_status = ops.register_global();
        Self {
            core: CoreHostServices::new(),
            backend,
            registration_status,
            _env_ops: ops,
        }
    }

    /// Returns the status returned by `OwnedHostOps::register_global()`.
    #[must_use]
    pub const fn registration_status(&self) -> NvModStatus {
        self.registration_status
    }

    /// Returns the underlying [`MemorySystemEnv`] backend.
    #[must_use]
    pub fn backend(&self) -> &Arc<MemorySystemEnv> {
        &self.backend
    }
}

impl DesktopHostBridge for SystemEnvDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_system_env_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemEnvSmokeReport {
    pub rendered_non_blank: bool,
    pub dark_preset_distinct: bool,
    pub high_contrast_rtl_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass driving [`crate::app::SystemEnvShowcaseApp`]
/// over [`SystemEnvDesktopBridge`] + [`system_env_direct_host_env`], confirming non-blank paint
/// and pixel-distinct Light -> Dark -> High-Contrast + RTL transitions.
pub fn run_system_env_smoke(
    screenshot_path: Option<&Path>,
) -> Result<SystemEnvSmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;
    {
        let bridge = SystemEnvDesktopBridge::new();
        if bridge.registration_status() != NvModStatus::Ok {
            return Err(format!(
                "SystemEnvDesktopBridge register_global failed: {:?}",
                bridge.registration_status()
            ));
        }

        let mut app = ReactiveRuntimeApp::new(create_system_env_surface_with_memory(Arc::clone(
            bridge.backend(),
        )));
        let _ = app.bind_direct_host_sync(Some(system_env_direct_host_env()));

        let mut skia = SkiaBackend::new();
        let initial = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "system-env-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&initial.rgba) {
            return Err("system-env showcase root rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "preset-theme-dark")?;
        let after_dark = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "system-env-showcase-root",
            0,
        )?;
        if bridge.backend().theme().color_scheme != Some(ColorScheme::Dark) {
            return Err("pressing preset-theme-dark did not mutate MemorySystemEnv".to_owned());
        }
        if after_dark.rgba == initial.rgba {
            return Err("switching to dark preset produced identical Skia pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "preset-theme-high-contrast")?;
        press_test_id(app.surface_mut(), "preset-locale-ar")?;
        let after_hc_rtl = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "system-env-showcase-root",
            0,
        )?;
        if bridge.backend().theme().contrast != ContrastLevel::High
            || bridge.backend().locale().text_direction != TextDirection::Rtl
        {
            return Err("high-contrast + RTL presets did not update MemorySystemEnv".to_owned());
        }
        if after_hc_rtl.rgba == after_dark.rgba {
            return Err("switching to high-contrast + RTL produced identical Skia pixels".to_owned());
        }

        let _ = app.bind_direct_host_sync(None);
    }

    if let Some(path) = screenshot_path {
        let shot_bridge = Arc::new(SystemEnvDesktopBridge::new());
        let shot_memory = Arc::clone(shot_bridge.backend());
        render_reactive_headless_screenshot_with_bridge(
            system_env_window_options(),
            path.to_path_buf(),
            shot_bridge,
            move || system_env_showcase_with_memory(Some(shot_memory)),
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SystemEnvSmokeReport {
        rendered_non_blank: true,
        dark_preset_distinct: true,
        high_contrast_rtl_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive System Env desktop showcase window.
#[must_use]
pub fn system_env_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView System Env Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`SystemEnvDesktopBridge`].
pub fn run_system_env_desktop() -> Result<(), DesktopHostError> {
    let bridge = Arc::new(SystemEnvDesktopBridge::new());
    let memory = Arc::clone(bridge.backend());
    run_reactive_app_with_bridge(system_env_window_options(), bridge, move || {
        system_env_showcase_with_memory(Some(memory))
    })
}
