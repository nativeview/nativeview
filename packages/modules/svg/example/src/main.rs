//! Runnable desktop Skia entrypoint for `nativeview-example-svg-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use nativeview_backend_skia_desktop::run_showcase_cli;
    use nativeview_svg_showcase::desktop::{run_desktop_window, run_headless_smoke};

    const USAGE: &str = "Usage: svg-showcase [--headless-smoke] [--screenshot <path>]\n\n\
        Options:\n  \
        --headless-smoke      Render all 4 scenes + tint + RTL mirror headlessly via CPU Skia\n  \
        --screenshot <path>   Write a PNG/PPM screenshot in headless mode";

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        run_showcase_cli(
            USAGE,
            |shot| {
                let r = run_headless_smoke(shot)?;
                Ok::<_, String>(format!(
                    "svg-showcase headless smoke OK: scenes={} distinct={} rtl_mirrored={}",
                    r.scenes_verified, r.distinct_scene_frames, r.rtl_mirrored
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
