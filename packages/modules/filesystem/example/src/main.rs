//! Desktop binary entrypoint for the standalone `nativeview-filesystem` showcase.

use std::path::PathBuf;
use std::process::ExitCode;

use nativeview_filesystem_showcase::desktop::{run_filesystem_desktop, run_filesystem_smoke};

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
        match run_filesystem_smoke(screenshot.as_deref()) {
            Ok(report)
                if report.rendered_non_blank
                    && report.path_pixels_distinct
                    && report.pick_pixels_distinct
                    && report.save_pixels_distinct =>
            {
                println!("filesystem-showcase headless smoke passed: {report:?}");
                ExitCode::SUCCESS
            }
            Ok(report) => {
                eprintln!("filesystem-showcase headless smoke assertion failed: {report:?}");
                ExitCode::FAILURE
            }
            Err(err) => {
                eprintln!("filesystem-showcase headless smoke error: {err}");
                ExitCode::FAILURE
            }
        }
    } else {
        match run_filesystem_desktop() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("filesystem-showcase desktop error: {err}");
                ExitCode::FAILURE
            }
        }
    }
}
