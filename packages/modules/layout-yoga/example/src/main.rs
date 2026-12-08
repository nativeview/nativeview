//! CLI entrypoint for the standalone `nativeview-layout-yoga` Skia desktop showcase.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;

    let mut headless_smoke = false;
    let mut screenshot: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: layout-yoga-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                     Options:\n  \
                     --headless-smoke      Verify CPU-Skia pixels across all 4 presets and Taffy-vs-Yoga parity\n  \
                     --screenshot <path>   Write a PNG screenshot in headless mode"
                );
                return Ok(());
            }
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                let path = args
                    .next()
                    .ok_or_else(|| std::io::Error::other("--screenshot requires a file path"))?;
                screenshot = Some(PathBuf::from(path));
                headless_smoke = true;
            }
            other => {
                return Err(std::io::Error::other(format!("unknown argument: {other}")).into());
            }
        }
    }

    if headless_smoke {
        let report =
            nativeview_layout_yoga_showcase::desktop::run_headless_smoke(screenshot.as_deref())?;
        let delta_summary = match report.worst_max_delta_px {
            Some(d) => format!("{d:.2}px"),
            None => "unavailable".to_owned(),
        };
        println!(
            "PASS: layout-yoga Skia headless smoke (presets={}, min_preset_diff={}, yoga_available={}, worst_max_delta={delta_summary})",
            report.presets_verified, report.min_preset_diff_pixels, report.yoga_available,
        );
        return Ok(());
    }

    nativeview_layout_yoga_showcase::desktop::run_desktop_window()?;
    Ok(())
}
