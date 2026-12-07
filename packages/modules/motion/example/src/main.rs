//! CLI entrypoint for the standalone `nativeview-motion` desktop Skia showcase.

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
                    .ok_or("--screenshot requires an output PNG path")?;
                screenshot = Some(PathBuf::from(path));
            }
            "--help" | "-h" => {
                println!(
                    "Usage: motion-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                     Interactive nativeview-motion showcase (Skia desktop + headless smoke verifier)."
                );
                return Ok(());
            }
            other => {
                return Err(format!("unknown argument: {other}").into());
            }
        }
    }

    if let Some(path) = screenshot {
        nativeview_motion_showcase::desktop::render_screenshot(&path)?;
        println!("wrote motion showcase screenshot to {}", path.display());
        return Ok(());
    }
    if headless_smoke {
        let report = nativeview_motion_showcase::desktop::run_headless_smoke()?;
        println!(
            "motion-showcase headless smoke ok: presets={} mid_flight_distinct={} reduced_snapped={} settled_idle={}",
            report.presets_verified,
            report.mid_flight_distinct,
            report.reduced_motion_snapped,
            report.settled_idle
        );
        return Ok(());
    }

    nativeview_motion_showcase::desktop::run_desktop()?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
