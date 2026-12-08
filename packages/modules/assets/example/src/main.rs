//! CLI entrypoint for the standalone `nativeview-assets` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::path::PathBuf;

    let mut headless_smoke = false;
    let mut screenshot: Option<PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                headless_smoke = true;
                screenshot = args.next().map(PathBuf::from);
            }
            _ => {}
        }
    }

    if headless_smoke {
        if let Err(err) = nativeview_assets_showcase::desktop::run_headless_smoke(
            screenshot.as_deref(),
        ) {
            eprintln!("FAIL: {err}");
            std::process::exit(1);
        }
        println!("PASS: assets Skia headless smoke test");
        return;
    }

    if let Err(err) = nativeview_assets_showcase::desktop::run_window() {
        eprintln!("window error: {err}");
        std::process::exit(1);
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
