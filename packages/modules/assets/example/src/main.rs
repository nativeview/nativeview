//! CLI entrypoint for the standalone `nativeview-assets` desktop Skia showcase.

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
                    "Usage: assets-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                     Options:\n  \
                     --headless-smoke      Verify BundleAssetSource containment and CPU-Skia PNG decoding\n  \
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
                return Err(std::io::Error::other(format!(
                    "unknown argument `{other}` (try --help)"
                ))
                .into());
            }
        }
    }

    if headless_smoke {
        nativeview_assets_showcase::desktop::run_headless_smoke(screenshot.as_deref())?;
        println!("PASS: assets Skia headless smoke test");
        return Ok(());
    }

    nativeview_assets_showcase::desktop::run_window()?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
