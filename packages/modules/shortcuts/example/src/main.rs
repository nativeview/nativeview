//! Desktop entrypoint for the standalone `nativeview-shortcuts` Skia showcase.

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
                let Some(path) = args.next() else {
                    eprintln!("--screenshot requires a file path");
                    std::process::exit(2);
                };
                screenshot = Some(PathBuf::from(path));
                headless_smoke = true;
            }
            "--help" | "-h" => {
                println!(
                    "shortcuts-showcase [--headless-smoke] [--screenshot <path>]\n  \
                     Runs the interactive Skia desktop window, or deterministic headless smoke checks."
                );
                return;
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    if headless_smoke {
        if let Err(err) =
            nativeview_shortcuts_showcase::desktop::run_headless_smoke(screenshot.as_deref())
        {
            eprintln!("headless smoke failed: {err}");
            std::process::exit(1);
        }
        println!("PASS: shortcuts Skia headless smoke test");
        return;
    }

    if let Err(err) = nativeview_shortcuts_showcase::desktop::run_window() {
        eprintln!("desktop host failed: {err}");
        std::process::exit(1);
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
