//! Desktop binary entrypoint for the standalone `nativeview-secure-store` showcase.

use std::path::PathBuf;
use std::process::ExitCode;

use nativeview_secure_store_showcase::desktop::{
    run_secure_store_desktop, run_secure_store_smoke,
};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut headless_smoke = false;
    let mut screenshot: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                let Some(path) = args.next() else {
                    eprintln!("--screenshot requires a destination PNG path");
                    return ExitCode::FAILURE;
                };
                screenshot = Some(PathBuf::from(path));
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::FAILURE;
            }
        }
    }

    if headless_smoke || screenshot.is_some() {
        match run_secure_store_smoke(screenshot.as_deref()) {
            Ok(report)
                if report.rendered_non_blank
                    && report.set_get_pixels_distinct
                    && report.reveal_pixels_distinct
                    && report.delete_pixels_distinct =>
            {
                println!("secure-store-showcase headless smoke passed: {report:?}");
                ExitCode::SUCCESS
            }
            Ok(report) => {
                eprintln!("secure-store-showcase headless smoke assertion failed: {report:?}");
                ExitCode::FAILURE
            }
            Err(err) => {
                eprintln!("secure-store-showcase headless smoke error: {err}");
                ExitCode::FAILURE
            }
        }
    } else {
        match run_secure_store_desktop() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("secure-store-showcase desktop error: {err}");
                ExitCode::FAILURE
            }
        }
    }
}
