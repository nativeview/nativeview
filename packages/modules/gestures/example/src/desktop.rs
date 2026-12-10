//! Skia desktop window and headless PNG render of the Gesture Lab, with the gesture engine
//! (`RuntimeGestureEngine`) installed on every backend the window creates.

use std::path::Path;
use std::sync::Arc;

use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions, ShellSkiaBackend,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
use nativeview_gestures::{GestureTable, RuntimeGestureEngine};
use nativeview_store::NvTable;

use crate::app::GestureShowcaseApp;

/// Default window width (logical px).
pub const WINDOW_WIDTH: u32 = 1180;
/// Default window height (logical px).
pub const WINDOW_HEIGHT: u32 = 900;

/// [`DesktopHostBridge`] that installs the gesture engine on each Skia backend.
pub struct GesturesDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for GesturesDesktopBridge {
    fn default() -> Self {
        Self { core: CoreHostServices::new() }
    }
}

impl DesktopHostBridge for GesturesDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        let _ = GestureTable::slot();
        backend.set_gesture_engine(Box::new(RuntimeGestureEngine::new()));
    }
}

/// Window options of the desktop showcase.
#[must_use]
pub fn window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Gesture Lab".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Opens the interactive window.
pub fn run_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(window_options(), Arc::new(GesturesDesktopBridge::default()), GestureShowcaseApp::new)
}

/// Renders the first frame of the window to a PNG at `path` (CPU Skia, no window).
pub fn write_screenshot(path: &Path) -> Result<(), DesktopHostError> {
    render_reactive_headless_screenshot_with_bridge(
        window_options(),
        path.to_path_buf(),
        Arc::new(GesturesDesktopBridge::default()),
        GestureShowcaseApp::new,
    )
}
