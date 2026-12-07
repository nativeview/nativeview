//! CLI entrypoint for the standalone `nativeview-desktop-menu` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut smoke = false;
    let mut screenshot: Option<std::path::PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: desktop-menu-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                     Interactive pure-spec nativeview-desktop-menu showcase (MemoryDesktopMenu over Direct-FFI)."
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
                return Err(format!("unrecognized desktop-menu-showcase argument: {bad}").into());
            }
        }
    }

    if smoke {
        let report = nativeview_desktop_menu_showcase::desktop::run_desktop_menu_smoke(
            screenshot.as_deref(),
        )?;
        println!(
            "desktop-menu-showcase headless smoke ok: non_blank={} menu={} tray={} remove={}",
            report.rendered_non_blank,
            report.menu_pixels_distinct,
            report.tray_pixels_distinct,
            report.tray_removed_distinct,
        );
        return Ok(());
    }

    nativeview_desktop_menu_showcase::desktop::run_desktop_menu_desktop()?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
