//! Runnable desktop Skia entrypoint for `nativeview-example-shader-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use nativeview_backend_skia_desktop::run_showcase_cli;
    use nativeview_shader_showcase::desktop::{run_desktop_window, run_headless_smoke};

    const USAGE: &str = "Usage: shader-showcase [--headless-smoke] [--screenshot <path>]\n\n\
        Options:\n  \
        --headless-smoke      Render all 6 shader modes headlessly via CPU Skia\n  \
        --screenshot <path>   Write a PNG/PPM screenshot in headless mode";

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        run_showcase_cli(
            USAGE,
            |shot| {
                let r = run_headless_smoke(shot)?;
                Ok::<_, String>(format!(
                    "shader-showcase headless smoke OK: modes={} distinct={}",
                    r.modes_verified, r.distinct_mode_frames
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
