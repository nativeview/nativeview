//! CLI entrypoint for the standalone `nativeview-scroll-physics` Skia desktop showcase.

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
            nativeview_scroll_physics_showcase::desktop::run_headless_smoke(screenshot.as_deref())?;
        println!(
            "PASS: scroll-physics Skia headless smoke (profiles={}, snaps={}, profile_diff={}, fling_diff={}, overscroll_diff={}, live_scroll_y={:.1})",
            report.profiles_verified,
            report.snaps_verified,
            report.profile_switch_diff_pixels,
            report.fling_snap_diff_pixels,
            report.overscroll_diff_pixels,
            report.live_scroll_offset_y,
        );
        return Ok(());
    }

    nativeview_scroll_physics_showcase::desktop::run_window()?;
    Ok(())
}
