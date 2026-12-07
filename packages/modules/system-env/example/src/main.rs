//! CLI entrypoint for the standalone `nativeview-system-env` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut smoke = false;
    let mut screenshot: Option<std::path::PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: system-env-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                     Interactive pure-spec nativeview-system-env showcase (MemorySystemEnv over Direct-FFI on desktop)."
                );
                return Ok(());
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
                return Err(format!("unrecognized system-env-showcase argument: {bad}").into());
            }
        }
    }

    if smoke {
        let report =
            nativeview_system_env_showcase::desktop::run_system_env_smoke(screenshot.as_deref())?;
        println!(
            "system-env-showcase headless smoke ok: non_blank={} dark={} high_contrast_rtl={}",
            report.rendered_non_blank,
            report.dark_preset_distinct,
            report.high_contrast_rtl_distinct,
        );
        return Ok(());
    }

    nativeview_system_env_showcase::desktop::run_system_env_desktop()?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
