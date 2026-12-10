//! Desktop binary entrypoint for the standalone Cove `nativeview-splash` showcase.

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut smoke = false;
    let mut splash_png: Option<std::path::PathBuf> = None;
    let mut home_png: Option<std::path::PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => smoke = true,
            "--screenshot-splash" => {
                if let Some(p) = args.next() {
                    splash_png = Some(std::path::PathBuf::from(p));
                    smoke = true;
                }
            }
            "--screenshot-home" => {
                if let Some(p) = args.next() {
                    home_png = Some(std::path::PathBuf::from(p));
                    smoke = true;
                }
            }
            _ => {}
        }
    }

    if smoke {
        let report = nativeview_splash_showcase::desktop::run_splash_smoke(
            splash_png.as_deref(),
            home_png.as_deref(),
        )
        .map_err(std::io::Error::other)?;
        println!("splash smoke passed: {report:?}");
        return Ok(());
    }

    nativeview_splash_showcase::desktop::run_splash_desktop()?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn main() {}
