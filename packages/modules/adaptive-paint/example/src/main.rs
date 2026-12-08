//! Runnable desktop Skia entrypoint for `nativeview-example-adaptive-paint-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use nativeview_adaptive_paint_showcase::desktop::{run_desktop_window, run_headless_smoke};

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless_smoke = false;
        let mut screenshot: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!(
                        "Usage: adaptive-paint-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                         Options:\n  \
                         --headless-smoke      Verify CPU-Skia Light/Dark divergence and sparse AdaptivePaint rows\n  \
                         --screenshot <path>   Write a PNG screenshot in headless mode"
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
                "adaptive-paint-showcase headless smoke OK: adaptive_rows={} fixed_rows=0 canvas_diff_px={} brand_diff_px={} fixed_invariant={}",
                report.adaptive_row_count,
                report.canvas_diff_pixels,
                report.brand_diff_pixels,
                report.fixed_card_invariant,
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
