//! Skia desktop window of the workspace; `--screenshot <out.png>` renders the first frame.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nativeview_backend_skia_desktop::{run_reactive_app, DesktopPreviewOptions};

    let options = DesktopPreviewOptions {
        title: "NativeView Workspace".to_owned(),
        width: 1100.0,
        height: 760.0,
        ..DesktopPreviewOptions::default()
    };
    run_reactive_app(options, || nativeview_router_workspace::workspace(|router| router))?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
