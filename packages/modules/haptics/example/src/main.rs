//! CLI entrypoint for the standalone `nativeview-haptics` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            nativeview_haptics_showcase::desktop::run_haptics_desktop()?;
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: haptics-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-haptics showcase (pure-spec Skia desktop preview + headless smoke)."
            );
        }
        [flag] if flag == "--headless-smoke" => {
            let report = nativeview_haptics_showcase::desktop::run_haptics_smoke(None)?;
            println!(
                "haptics-showcase headless smoke ok: non_blank={} mute_distinct={} switch_toggled={}",
                report.rendered_non_blank, report.mute_pixels_distinct, report.switch_toggled
            );
        }
        [flag, out] if flag == "--screenshot" => {
            let path = std::path::Path::new(out);
            let _ = nativeview_haptics_showcase::desktop::run_haptics_smoke(Some(path))?;
            println!("wrote haptics showcase screenshot to {}", path.display());
        }
        other => {
            return Err(format!("unsupported arguments: {other:?}").into());
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
