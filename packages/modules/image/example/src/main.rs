//! Runnable desktop Skia entrypoint for `nativeview-example-image-showcase`.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use nativeview_image_showcase::desktop::{run_desktop_window, run_headless_smoke};

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut headless_smoke = false;
        let mut screenshot: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    println!(
                        "Usage: image-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                         Options:\n  \
                         --headless-smoke      Verify all 4 PNG presets, 5 ImageFit modes, sampling, tints, and rounded clip via CPU Skia\n  \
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
                "image-showcase headless smoke OK: presets={} fits={} sampling_diff_px={} tints={} rounded_clip={}",
                report.presets_verified,
                report.fits_verified,
                report.sampling_diff_pixels,
                report.tints_verified,
                report.rounded_clip_verified,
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
