//! Runnable desktop Skia entrypoint for `nativeview-example-gauge-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use nativeview_gauge_showcase::desktop::{run_desktop_window, run_headless_smoke};

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless_smoke = false;
        let mut screenshot: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!(
                        "Usage: gauge-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                         Options:\n  \
                         --headless-smoke      Verify Linear & Circular gauge pixels across fill regions, tints, inherited gold, thermal range, and capacity styles via CPU Skia\n  \
                         --screenshot <path>   Write a PNG/PPM screenshot in headless mode"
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
                "gauge-showcase headless smoke OK: steps={} tint_verified={} inherited_verified={} range_verified={} capacity_verified={}",
                report.steps_verified,
                report.tint_verified,
                report.inherited_verified,
                report.range_verified,
                report.capacity_verified,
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
