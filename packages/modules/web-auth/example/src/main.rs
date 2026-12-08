//! CLI entrypoint for the standalone `nativeview-web-auth` desktop Skia showcase.

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
enum WebAuthCliMode {
    Desktop,
    Help,
    HeadlessSmoke {
        screenshot: Option<std::path::PathBuf>,
    },
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn parse_cli(args: impl Iterator<Item = String>) -> Result<WebAuthCliMode, String> {
    let mut mode = WebAuthCliMode::Desktop;
    let mut iter = args;
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "-h" | "--help" => return Ok(WebAuthCliMode::Help),
            "--headless-smoke" => {
                if !matches!(mode, WebAuthCliMode::HeadlessSmoke { .. }) {
                    mode = WebAuthCliMode::HeadlessSmoke { screenshot: None };
                }
            }
            "--screenshot" => {
                let target = iter
                    .next()
                    .ok_or_else(|| "--screenshot requires an output file path".to_owned())?;
                mode = WebAuthCliMode::HeadlessSmoke {
                    screenshot: Some(std::path::PathBuf::from(target)),
                };
            }
            unknown => {
                return Err(format!("unknown web-auth-showcase option: {unknown}"));
            }
        }
    }
    Ok(mode)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    match parse_cli(std::env::args().skip(1))? {
        WebAuthCliMode::Help => {
            println!(
                "Usage: web-auth-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-web-auth showcase (Skia desktop Direct-FFI + isolated headless smoke)."
            );
        }
        WebAuthCliMode::HeadlessSmoke { screenshot } => {
            let report = nativeview_web_auth_showcase::desktop::run_web_auth_smoke(
                screenshot.as_deref(),
            )?;
            println!(
                "web-auth-showcase headless smoke ok: non_blank={} signed_in={} cancelled={} theme_toggled={}",
                report.rendered_non_blank,
                report.sign_in_pixels_distinct,
                report.cancel_pixels_distinct,
                report.theme_pixels_distinct,
            );
        }
        WebAuthCliMode::Desktop => {
            nativeview_web_auth_showcase::desktop::run_web_auth_desktop()?;
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn main() {}
