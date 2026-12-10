//! Standalone desktop Skia entrypoint for the zero-permission media-picker showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;
    use std::sync::Arc;

    use nativeview_backend_skia_desktop::{
        render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
        CoreHostServices, DesktopHostBridge, DesktopPreviewOptions, ShellSkiaBackend,
    };
    use nativeview_media_picker_showcase::MediaPickerShowcaseApp;
    use nativeview_motion_skia::MotionDriver;

    struct ShowcaseBridge {
        core: Arc<CoreHostServices>,
    }

    impl DesktopHostBridge for ShowcaseBridge {
        fn core_services(&self) -> &Arc<CoreHostServices> {
            &self.core
        }

        fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
            backend.register_frame_hook(MotionDriver::new());
        }
    }

    let opts = DesktopPreviewOptions {
        title: "NativeView Media Picker Showcase".to_owned(),
        width: 480.0,
        height: 780.0,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    };

    let bridge = Arc::new(ShowcaseBridge {
        core: CoreHostServices::new(),
    });

    let mut args = std::env::args().skip(1);
    if let Some(arg) = args.next() {
        if arg == "--screenshot" {
            let path = PathBuf::from(args.next().ok_or("--screenshot requires an output PNG path")?);
            render_reactive_headless_screenshot_with_bridge(
                opts,
                path.clone(),
                bridge,
                MediaPickerShowcaseApp::new,
            )?;
            println!("wrote media-picker showcase screenshot to {}", path.display());
            return Ok(());
        }
    }

    run_reactive_app_with_bridge(opts, bridge, MediaPickerShowcaseApp::new)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
