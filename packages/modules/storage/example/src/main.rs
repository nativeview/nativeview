//! CLI entrypoint for the standalone `nativeview-storage` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut data_dir: Option<std::path::PathBuf> = None;
    let mut smoke = false;
    let mut screenshot: Option<std::path::PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: storage-showcase [--data-dir <dir>] [--headless-smoke] [--screenshot <out.png>]\n\
                     Interactive nativeview-storage showcase (NativeStorage WAL on desktop + temp-dir headless smoke)."
                );
                return Ok(());
            }
            "--data-dir" => {
                let raw = args
                    .next()
                    .ok_or("--data-dir requires a directory path argument")?;
                data_dir = Some(std::path::PathBuf::from(raw));
            }
            "--headless-smoke" => {
                smoke = true;
            }
            "--screenshot" => {
                let raw = args
                    .next()
                    .ok_or("--screenshot requires an output image path")?;
                screenshot = Some(std::path::PathBuf::from(raw));
                smoke = true;
            }
            bad => {
                return Err(format!("unrecognized storage-showcase argument: {bad}").into());
            }
        }
    }

    if smoke {
        let report =
            nativeview_storage_showcase::desktop::run_storage_smoke(screenshot.as_deref())?;
        println!(
            "storage-showcase headless smoke ok: non_blank={} write={} reopen={} clear={}",
            report.rendered_non_blank,
            report.write_pixels_distinct,
            report.persisted_across_reopen,
            report.clear_pixels_distinct,
        );
        return Ok(());
    }

    nativeview_storage_showcase::desktop::run_storage_desktop(data_dir)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
