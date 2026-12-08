//! Native Desktop Skia entry point for `packages/modules/tv/example`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    use std::path::PathBuf;
    use std::process::ExitCode;

    use nativeview_tv_showcase::desktop::{run_tv_desktop, run_tv_smoke};
    let mut args = std::env::args().skip(1);
    let mut headless_smoke = false;
    let mut screenshot: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                let Some(path) = args.next() else {
                    eprintln!("--screenshot requires an output file path");
                    return ExitCode::FAILURE;
                };
                screenshot = Some(PathBuf::from(path));
            }
            other => {
                eprintln!("unknown argument: {other} (expected --headless-smoke or --screenshot <path>)");
                return ExitCode::FAILURE;
            }
        }
    }

    if headless_smoke || screenshot.is_some() {
        match run_tv_smoke(screenshot.as_deref()) {
            Ok(report) => {
                println!("tv-showcase headless smoke passed: {report:?}");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("tv-showcase headless smoke failed: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Err(err) = run_tv_desktop() {
        eprintln!("tv-showcase window failed: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
