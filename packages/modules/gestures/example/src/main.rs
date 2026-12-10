//! `gestures-showcase`: the Gesture Lab in a Skia desktop window, or a headless render.

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nativeview_gestures_showcase::desktop;

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => desktop::run_desktop()?,
        [flag] if flag == "--help" || flag == "-h" => println!(
            "Usage: gestures-showcase [--screenshot <out.png>]\n\
             Opens the nativeview-gestures Gesture Lab in a Skia window, or renders it to a PNG."
        ),
        [flag, out] if flag == "--screenshot" => {
            let path = std::path::Path::new(out);
            desktop::write_screenshot(path)?;
            println!("wrote {}", path.display());
        }
        other => return Err(format!("unsupported arguments: {other:?}").into()),
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn main() {}
