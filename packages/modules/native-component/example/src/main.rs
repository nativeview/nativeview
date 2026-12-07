//! CLI entrypoint for the standalone `nativeview-native-component` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            nativeview_example_native_component::desktop::run_native_component_desktop()?;
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: native-component-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-native-component RN import showcase (Skia desktop + headless smoke)."
            );
        }
        [flag] if flag == "--headless-smoke" => {
            let report =
                nativeview_example_native_component::desktop::run_native_component_smoke(None)?;
            println!(
                "native-component-showcase headless smoke ok: non_blank={} card_diff={} placeholder_ok={} events_ok={}",
                report.rendered_non_blank,
                report.card_pixels_distinct,
                report.placeholder_pixels_ok,
                report.events_roundtrip_ok
            );
        }
        [flag, out] if flag == "--screenshot" => {
            let path = std::path::Path::new(out);
            let _ = nativeview_example_native_component::desktop::run_native_component_smoke(Some(
                path,
            ))?;
            println!(
                "wrote native-component showcase screenshot to {}",
                path.display()
            );
        }
        other => {
            return Err(format!("unsupported arguments: {other:?}").into());
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
