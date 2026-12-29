//! Runnable desktop Skia entrypoint for `nativeview-example-date-text-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use nativeview_backend_skia_desktop::run_showcase_cli;
    use nativeview_date_text_showcase::desktop::{run_desktop_window, run_headless_smoke};

    const USAGE: &str = "Usage: date-text-showcase [--headless-smoke] [--screenshot <path>]\n\n\
        Options:\n  \
        --headless-smoke      Render all 6 DateTextMode variants + presets headlessly via CPU Skia\n  \
        --screenshot <path>   Write a PNG/PPM screenshot in headless mode";

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        run_showcase_cli(
            USAGE,
            |shot| {
                let r = run_headless_smoke(shot)?;
                Ok::<_, String>(format!(
                    "date-text-showcase headless smoke OK: modes={} distinct={} presets={} nudge_verified={} epoch_switched={}",
                    r.modes_verified, r.distinct_mode_frames, r.presets_verified, r.nudge_verified, r.epoch_switched,
                ))
            },
            run_desktop_window,
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
