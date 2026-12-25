//! Runnable desktop Skia entrypoint for `nativeview-example-gauge-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use nativeview_gauge_showcase::desktop::{
        capture_dials, run_desktop_window, run_dials_window, run_headless_smoke,
    };

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless_smoke = false;
        let mut screenshot: Option<PathBuf> = None;
        let (mut dials, mut dark) = (false, false);
        let mut dial_frames: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!(
                        "Usage: gauge-showcase [--dials [--dark] [--frames <dir>]] [--headless-smoke] [--screenshot <path>]\n\n\
                         Options:\n  \
                         --dials               Open the self-playing dial gallery\n  \
                         --dark                Dial gallery in the dark theme\n  \
                         --frames <dir>        Write dial gallery frames as PNGs instead of opening a window\n  \
                         --headless-smoke      Verify Linear & Circular gauge pixels across fill regions, tints, inherited gold, thermal range, and capacity styles via CPU Skia\n  \
                         --screenshot <path>   Write a PNG/PPM screenshot in headless mode"
                    );
                    return Ok(());
                }
                "--dials" => dials = true,
                "--dark" => dark = true,
                "--frames" => {
                    let next = args.next().ok_or("--frames requires a directory")?;
                    dial_frames = Some(PathBuf::from(next));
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

        if let Some(dir) = dial_frames {
            capture_dials(&dir, dark, &[500, 1_500, 1_620, 1_800, 3_100, 4_400, 6_000, 7_400, 8_300])?;
            return Ok(());
        }
        if dials {
            run_dials_window(dark)?;
            return Ok(());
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
