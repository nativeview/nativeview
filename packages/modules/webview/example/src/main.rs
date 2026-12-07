//! CLI entrypoint for the standalone `nativeview-webview` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            nativeview_webview_showcase::desktop::run_webview_desktop()?;
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: webview-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-webview showcase (pure-spec Skia desktop preview + headless smoke)."
            );
        }
        [flag] if flag == "--headless-smoke" => {
            let report = nativeview_webview_showcase::desktop::run_webview_smoke(None)?;
            println!(
                "webview-showcase headless smoke ok: non_blank={} inspector_diff={} session_lifecycle={} blocked_rejected={} eval_ok={} push_events={}",
                report.rendered_non_blank,
                report.inspector_pixels_distinct,
                report.session_lifecycle_ok,
                report.blocked_urls_rejected,
                report.eval_script_ok,
                report.push_events_delivered
            );
        }
        [flag, out] if flag == "--screenshot" => {
            let path = std::path::Path::new(out);
            let _ = nativeview_webview_showcase::desktop::run_webview_smoke(Some(path))?;
            println!("wrote webview showcase screenshot to {}", path.display());
        }
        other => {
            return Err(format!("unsupported arguments: {other:?}").into());
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
