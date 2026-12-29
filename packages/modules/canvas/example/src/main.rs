//! Runnable desktop Skia entrypoint for `nativeview-example-canvas-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use nativeview_backend_skia_desktop::run_showcase_cli;
    use nativeview_canvas_showcase::desktop::{run_desktop_window, run_headless_smoke};

    const USAGE: &str = "Usage: canvas-showcase [--headless-smoke] [--screenshot <path>]\n\n\
        Options:\n  \
        --headless-smoke      Render all 4 scenes headlessly via CPU Skia and verify pixels\n  \
        --screenshot <path>   Write a PNG/PPM screenshot in headless mode";

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        run_showcase_cli(
            USAGE,
            |shot| {
                let r = run_headless_smoke(shot)?;
                Ok::<_, String>(format!(
                    "canvas-showcase headless smoke OK: scenes={} distinct={} final_generation={}",
                    r.scenes_verified, r.distinct_scene_frames, r.final_generation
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
