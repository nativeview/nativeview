//! Runnable desktop Skia entrypoint for `nativeview-example-inspector-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use nativeview_inspector_showcase::desktop::{run_desktop_window, run_headless_smoke};

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless_smoke = false;
        let mut screenshot: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!(
                        "Usage: inspector-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                         Options:\n  \
                         --headless-smoke      Verify SkiaInspector PaintLayer pixel divergence, box edges, warnings, and heat tracking via CPU Skia\n  \
                         --screenshot <path>   Write a PNG screenshot in headless mode with live inspector overlays"
                    );
                    return Ok(());
                }
                "--headless-smoke" => headless_smoke = true,
                "--screenshot" => {
                    let next = args.next().ok_or("--screenshot requires a path argument")?;
                    screenshot = Some(PathBuf::from(next));
                    headless_smoke = true;
                }
                other => return Err(format!("unknown argument `{other}` (try --help)").into()),
            }
        }

        if headless_smoke {
            let report = run_headless_smoke(screenshot.as_deref())?;
            println!(
                "inspector-showcase headless smoke OK: overlay_diff_px={} box_edges_ok={} stacking_z={:?} overflow_clip={} churn_recompose={} active_flashes={}",
                report.overlay_diff_pixels,
                report.box_edges_verified,
                report.stacking_z_index,
                report.overflow_clip_detected,
                report.churn_recompose_count,
                report.active_flashes_after_churn,
            );
            return Ok(());
        }

        run_desktop_window()?;
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
