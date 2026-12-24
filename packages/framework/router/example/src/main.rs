//! Skia desktop window of the workspace; `--screenshot <out.png>` renders its first frame to a file
//! instead, without a window.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nativeview_backend_skia_desktop::{
        render_reactive_headless_screenshot_with_bridge, run_reactive_app, DesktopPreviewOptions,
        MinimalDesktopHostBridge,
    };

    let options = DesktopPreviewOptions {
        title: "NativeView Workspace".to_owned(),
        width: 1100.0,
        height: 760.0,
        ..DesktopPreviewOptions::default()
    };
    let app = || nativeview_router_workspace::workspace(|router| router);
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => run_reactive_app(options, app)?,
        [flag, file] if flag == "--screenshot" => {
            render_reactive_headless_screenshot_with_bridge(options, file.into(), MinimalDesktopHostBridge::new(), app)?;
        }
        _ => return Err("usage: router-workspace [--screenshot <out.png>]".into()),
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
