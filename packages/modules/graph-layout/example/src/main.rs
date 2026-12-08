//! CLI entrypoint for the standalone `nativeview-graph-layout` Skia desktop showcase.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::PathBuf;

    let mut headless_smoke = false;
    let mut screenshot: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: graph-layout-showcase [--headless-smoke] [--screenshot <path>]\n\n\
                     Options:\n  \
                     --headless-smoke      Verify CPU-Skia pixels across presets, Overview/Focus modes, hops, and shortest path\n  \
                     --screenshot <path>   Write a PNG screenshot in headless mode"
                );
                return Ok(());
            }
            "--headless-smoke" => headless_smoke = true,
            "--screenshot" => {
                let path = args
                    .next()
                    .ok_or_else(|| std::io::Error::other("--screenshot requires a file path"))?;
                screenshot = Some(PathBuf::from(path));
                headless_smoke = true;
            }
            other => {
                return Err(std::io::Error::other(format!("unknown argument: {other}")).into());
            }
        }
    }

    if headless_smoke {
        let report =
            nativeview_graph_layout_showcase::desktop::run_headless_smoke(screenshot.as_deref())?;
        println!(
            "PASS: graph-layout Skia headless smoke (presets={}, overview_vs_focus_diff={}, path_diff={}, hops_diff={}, bare_vs_svg_diff={})",
            report.presets_verified,
            report.overview_vs_focus_diff_pixels,
            report.shortest_path_diff_pixels,
            report.hops_diff_pixels,
            report.bare_vs_svg_diff_pixels,
        );
        return Ok(());
    }

    nativeview_graph_layout_showcase::desktop::run_desktop_window()?;
    Ok(())
}
