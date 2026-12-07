//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the Haptics showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, OwnedHostOps};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_haptics::{
    box_haptics_host_ops, node_haptic_for, node_haptic_packed, HapticTrigger, MemoryHaptics,
    NvModHapticsHostOps, PressHaptic,
};
use nativeview_tables::TestIdExt;

use crate::app::HapticsShowcaseApp;
use crate::create_haptics_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 540;

/// [`DesktopHostBridge`] wiring pure-spec [`MemoryHaptics`] into Direct-FFI
/// (`NV_MOD_HAPTICS_SERVICE_ID`) for standalone Skia preview without linking OS cores into the
/// app crate (host shells such as `hosts/skia-shell` register OS `NativeHaptics`).
pub struct HapticsDesktopBridge {
    core: Arc<CoreHostServices>,
    haptics: Arc<MemoryHaptics>,
    _haptics_ops: OwnedHostOps<NvModHapticsHostOps>,
}

impl Default for HapticsDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl HapticsDesktopBridge {
    /// Creates a bridge registering [`MemoryHaptics`] in the process Direct-FFI ops table
    /// (automatically unregistered when the bridge drops).
    #[must_use]
    pub fn new() -> Self {
        let haptics = Arc::new(MemoryHaptics::new());
        let ops = box_haptics_host_ops(Arc::clone(&haptics));
        let _ = ops.register_global();
        Self {
            core: CoreHostServices::new(),
            haptics,
            _haptics_ops: ops,
        }
    }

    /// Returns the backing [`MemoryHaptics`] recorder bound to the Direct-FFI ops table.
    #[must_use]
    pub fn haptics(&self) -> &Arc<MemoryHaptics> {
        &self.haptics
    }
}

impl DesktopHostBridge for HapticsDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_haptics_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HapticsSmokeReport {
    pub rendered_non_blank: bool,
    pub mute_pixels_distinct: bool,
    pub switch_toggled: bool,
}

/// Executes a headless CPU-Skia verification pass confirming non-blank paint, mute visual/table
/// transitions, switch C1 toggle haptics, and optional PNG screenshot capture.
pub fn run_haptics_smoke(screenshot_path: Option<&Path>) -> Result<HapticsSmokeReport, String> {
    let mut surface = create_haptics_surface();
    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 16, 27);

    let initial = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "haptics-showcase-root",
        0,
    )?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("haptics showcase root rendered uniform/blank pixels".to_owned());
    }

    press_test_id(&mut surface, "toggle-haptics-enabled")?;
    let muted = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "haptics-showcase-root",
        0,
    )?;
    let pad = surface
        .store()
        .get_by_test_id("haptic-trigger-pad")
        .map_err(|e| format!("missing haptic-trigger-pad: {e}"))?;
    if node_haptic_packed(surface.store(), pad) != 0 {
        return Err("muting haptics did not detach Haptic row on haptic-trigger-pad".to_owned());
    }
    if muted.rgba == initial.rgba {
        return Err("muting haptics produced identical pixels on haptics-showcase-root".to_owned());
    }

    press_test_id(&mut surface, "toggle-haptics-enabled")?;
    press_test_id(&mut surface, "haptic-demo-switch")?;
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "haptics-showcase-root",
        0,
    )?;
    let switch_node = surface
        .store()
        .get_by_test_id("haptic-demo-switch")
        .map_err(|e| format!("missing haptic-demo-switch: {e}"))?;
    let switch_toggled = node_haptic_for(
        surface.store(),
        switch_node,
        HapticTrigger::PressActivate,
    ) == Some(PressHaptic::ToggleOff);
    if !switch_toggled {
        return Err("toggling Switch did not flip Haptic row to ToggleOff".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            haptics_window_options(),
            path.to_path_buf(),
            Arc::new(HapticsDesktopBridge::new()),
            HapticsShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(HapticsSmokeReport {
        rendered_non_blank: true,
        mute_pixels_distinct: true,
        switch_toggled,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Haptics desktop showcase window.
#[must_use]
pub fn haptics_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Haptics Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by OS [`NativeHaptics`].
pub fn run_haptics_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        haptics_window_options(),
        Arc::new(HapticsDesktopBridge::new()),
        HapticsShowcaseApp::new,
    )
}
