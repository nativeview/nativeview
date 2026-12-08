//! Desktop binary entrypoint for the standalone `nativeview-share` showcase.

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut smoke = false;
    let mut screenshot: Option<std::path::PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--smoke" => smoke = true,
            "--screenshot" => {
                if let Some(p) = args.next() {
                    screenshot = Some(std::path::PathBuf::from(p));
                    smoke = true;
                }
            }
            _ => {}
        }
    }
    if smoke {
        let report =
            nativeview_share_showcase::desktop::run_share_smoke(screenshot.as_deref())
                .map_err(std::io::Error::other)?;
        println!("share smoke passed: {report:?}");
        return Ok(());
    }
    nativeview_share_showcase::desktop::run_share_desktop()?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn main() {}
