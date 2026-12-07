//! CLI entrypoint for the standalone `nativeview-clipboard` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
enum ClipboardCliMode {
    Desktop,
    Help,
    HeadlessSmoke { screenshot: Option<std::path::PathBuf> },
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_clipboard_cli(
    args: impl Iterator<Item = String>,
) -> Result<ClipboardCliMode, String> {
    let mut mode = ClipboardCliMode::Desktop;
    let mut iter = args;
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "-h" | "--help" => return Ok(ClipboardCliMode::Help),
            "--headless-smoke" => {
                if !matches!(mode, ClipboardCliMode::HeadlessSmoke { .. }) {
                    mode = ClipboardCliMode::HeadlessSmoke { screenshot: None };
                }
            }
            "--screenshot" => {
                let target = iter
                    .next()
                    .ok_or_else(|| "--screenshot requires an output file path".to_owned())?;
                mode = ClipboardCliMode::HeadlessSmoke {
                    screenshot: Some(std::path::PathBuf::from(target)),
                };
            }
            unknown => {
                return Err(format!("unknown clipboard-showcase option: {unknown}"));
            }
        }
    }
    Ok(mode)
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    match parse_clipboard_cli(std::env::args().skip(1))? {
        ClipboardCliMode::Help => {
            println!(
                "Usage: clipboard-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-clipboard showcase (Skia desktop Direct-FFI + isolated headless smoke)."
            );
        }
        ClipboardCliMode::HeadlessSmoke { screenshot } => {
            let report =
                nativeview_clipboard_showcase::desktop::run_clipboard_smoke(screenshot.as_deref())?;
            println!(
                "clipboard-showcase headless smoke ok: non_blank={} text={} rich={} clear={}",
                report.rendered_non_blank,
                report.text_write_distinct,
                report.rich_write_distinct,
                report.clear_distinct,
            );
        }
        ClipboardCliMode::Desktop => {
            nativeview_clipboard_showcase::desktop::run_clipboard_desktop()?;
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
