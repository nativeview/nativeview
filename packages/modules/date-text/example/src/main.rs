//! Runnable desktop Skia entrypoint for `nativeview-example-date-text-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use nativeview_date_text_showcase::desktop::{run_desktop_window, run_headless_smoke};

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless_smoke = false;
        let mut screenshot: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!(
                        "Usage: date-text-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                         Options:\n  \
                         --headless-smoke      Render all 6 DateTextMode variants + presets headlessly via CPU Skia\n  \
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
                "date-text-showcase headless smoke OK: modes={} distinct={} presets={} nudge_verified={} epoch_switched={}",
                report.modes_verified,
                report.distinct_mode_frames,
                report.presets_verified,
                report.nudge_verified,
                report.epoch_switched,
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
