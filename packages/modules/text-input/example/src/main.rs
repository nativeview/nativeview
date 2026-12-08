//! CLI entrypoint for the standalone `nativeview-text-input` Skia desktop showcase.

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
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                let path = args
                    .next()
                    .ok_or_else(|| std::io::Error::other("--screenshot requires a file path"))?;
                screenshot = Some(PathBuf::from(path));
            }
            other => {
                return Err(std::io::Error::other(format!("unknown argument: {other}")).into());
            }
        }
    }

    if headless_smoke {
        let report =
            nativeview_text_input_showcase::desktop::run_headless_smoke(screenshot.as_deref())?;
        println!(
            "PASS: text-input Skia headless smoke (presets={}, secure_diff={}, spans_diff={}, events_ok={})",
            report.presets_verified,
            report.secure_mask_diff_pixels,
            report.spans_diff_pixels,
            report.events_verified
        );
        return Ok(());
    }

    nativeview_text_input_showcase::desktop::run_window()?;
    Ok(())
}
