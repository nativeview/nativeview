//! CLI entrypoint for the standalone `nativeview-linking` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            nativeview_linking_showcase::desktop::run_linking_desktop()?;
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: linking-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-linking showcase (pure-spec Skia desktop preview + headless smoke)."
            );
        }
        [flag] if flag == "--headless-smoke" => {
            let report = nativeview_linking_showcase::desktop::run_linking_smoke(None)?;
            println!(
                "linking-showcase headless smoke ok: non_blank={} opened_https={} blocked_js={} drained={} distinct={}",
                report.rendered_non_blank,
                report.opened_https_url,
                report.blocked_js_url,
                report.drained_pending_url,
                report.state_pixels_distinct
            );
        }
        [flag, out] if flag == "--screenshot" => {
            let path = std::path::Path::new(out);
            let _ = nativeview_linking_showcase::desktop::run_linking_smoke(Some(path))?;
            println!("wrote linking showcase screenshot to {}", path.display());
        }
        other => {
            return Err(format!("unsupported arguments: {other:?}").into());
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
