//! CLI entrypoint for the standalone `nativeview-gpu-canvas` Skia desktop showcase.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;

    let mut headless_smoke = false;
    let mut screenshot: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: gpu-canvas-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                     Options:\n  \
                     --headless-smoke      Verify CPU-Skia + GpuSurfaceSkiaSystem pixels across presets, O(1) pan/zoom, and picking\n  \
                     --screenshot <path>   Write a PNG screenshot in headless mode"
                );
                return Ok(());
            }
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                let path = args
                    .next()
                    .ok_or_else(|| std::io::Error::other("--screenshot requires a file path"))?;
                screenshot = Some(PathBuf::from(path));
                headless_smoke = true;
            }
            other => {
                return Err(std::io::Error::other(format!("unknown argument: {other}")).into());
            }
        }
    }

    if headless_smoke {
        let report =
            nativeview_gpu_canvas_showcase::desktop::run_headless_smoke(screenshot.as_deref())?;
        println!(
            "PASS: gpu-canvas Skia headless smoke (backend={}, presets={}, bare_vs_gpu_diff={}, zoom_diff={}, pan_diff={}, geo_gen_const={}, geo_uploads={}/{})",
            report.renderer_kind,
            report.presets_verified,
            report.bare_vs_gpu_diff_pixels,
            report.zoom_diff_pixels,
            report.pan_diff_pixels,
            report.geometry_gen_unchanged_on_camera_move,
            report.gpu_geometry_uploads,
            report.gpu_frames_rendered,
        );
        return Ok(());
    }

    nativeview_gpu_canvas_showcase::desktop::run_desktop_window()?;
    Ok(())
}
