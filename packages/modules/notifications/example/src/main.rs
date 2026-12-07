//! CLI entrypoint for the standalone `nativeview-notifications` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
enum NotificationsCliMode {
    Desktop,
    Help,
    HeadlessSmoke {
        screenshot: Option<std::path::PathBuf>,
    },
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_notifications_cli(
    args: impl Iterator<Item = String>,
) -> Result<NotificationsCliMode, String> {
    let mut mode = NotificationsCliMode::Desktop;
    let mut iter = args;
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "-h" | "--help" => return Ok(NotificationsCliMode::Help),
            "--headless-smoke" => {
                if !matches!(mode, NotificationsCliMode::HeadlessSmoke { .. }) {
                    mode = NotificationsCliMode::HeadlessSmoke { screenshot: None };
                }
            }
            "--screenshot" => {
                let target = iter
                    .next()
                    .ok_or_else(|| "--screenshot requires an output file path".to_owned())?;
                mode = NotificationsCliMode::HeadlessSmoke {
                    screenshot: Some(std::path::PathBuf::from(target)),
                };
            }
            unknown => {
                return Err(format!("unknown notifications-showcase option: {unknown}"));
            }
        }
    }
    Ok(mode)
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    match parse_notifications_cli(std::env::args().skip(1))? {
        NotificationsCliMode::Help => {
            println!(
                "Usage: notifications-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-notifications showcase (Skia desktop Direct-FFI + isolated headless smoke)."
            );
        }
        NotificationsCliMode::HeadlessSmoke { screenshot } => {
            let report = nativeview_notifications_showcase::desktop::run_notifications_smoke(
                screenshot.as_deref(),
            )?;
            println!(
                "notifications-showcase headless smoke ok: non_blank={} posted={} polled={} cleared={}",
                report.rendered_non_blank,
                report.post_pixels_distinct,
                report.poll_pixels_distinct,
                report.clear_pixels_distinct,
            );
        }
        NotificationsCliMode::Desktop => {
            nativeview_notifications_showcase::desktop::run_notifications_desktop()?;
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
