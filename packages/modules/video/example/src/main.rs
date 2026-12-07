//! CLI entrypoint for the standalone `nativeview-video` desktop Skia showcase.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            nativeview_video_showcase::desktop::run_video_desktop()?;
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: video-showcase [--headless-smoke] [--screenshot <out.png>]\n\
                 Interactive nativeview-video showcase (pure-spec Skia desktop preview + headless smoke)."
            );
        }
        [flag] if flag == "--headless-smoke" => {
            let report = nativeview_video_showcase::desktop::run_video_smoke(None)?;
            println!(
                "video-showcase headless smoke ok: non_blank={} inspector_diff={} playback_controls={} invalid_rejected={} closed={} push_events={}",
                report.rendered_non_blank,
                report.inspector_pixels_distinct,
                report.playback_controls_ok,
                report.invalid_inputs_rejected,
                report.session_closed_cleanly,
                report.push_events_delivered
            );
        }
        [flag, out] if flag == "--screenshot" => {
            let path = std::path::Path::new(out);
            let _ = nativeview_video_showcase::desktop::run_video_smoke(Some(path))?;
            println!("wrote video showcase screenshot to {}", path.display());
        }
        other => {
            return Err(format!("unsupported arguments: {other:?}").into());
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
