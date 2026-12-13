//! Compile and stage Apple package artwork before signing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

use nativeview_cli::manifest::{
    AppSection, IOS_SPLASH_COLOR_NAME, IOS_SPLASH_IMAGE_NAME, MACOS_ICON_FILE,
    MACOS_SPLASH_DARK_IMAGE_NAME, SplashSection,
};
use serde_json::json;

use super::macos_bundle::run_checked;
use crate::build::artwork::{Artwork, Image, transparent_1x1_png};

fn xcassets_srgb_color(hex: &str, dark: bool) -> Result<serde_json::Value, String> {
    let (r, g, b) = SplashSection::parse_hex_rgb(hex)
        .ok_or_else(|| format!("invalid splash hex color '{hex}'"))?;
    let mut entry = json!({
        "color": {
            "color-space": "srgb",
            "components": {
                "alpha": "1.000",
                "blue": format!("{:.6}", f64::from(b) / 255.0),
                "green": format!("{:.6}", f64::from(g) / 255.0),
                "red": format!("{:.6}", f64::from(r) / 255.0),
            }
        },
        "idiom": "universal"
    });
    if dark {
        entry["appearances"] = json!([{ "appearance": "luminosity", "value": "dark" }]);
    }
    Ok(entry)
}

/// Generates an iOS `Assets.xcassets` directory containing `NvSplashBackground.colorset` and
/// (when configured) `NvSplashImage.imageset` with `@1x`, `@2x`, and `@3x` PNGs.
pub(crate) fn generate_ios_xcassets(
    manifest_dir: &Path,
    splash: &SplashSection,
    xcassets_dir: &Path,
) -> Result<(), String> {
    if xcassets_dir.exists() {
        fs::remove_dir_all(xcassets_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", xcassets_dir.display()))?;
    }
    fs::create_dir_all(xcassets_dir)
        .map_err(|e| format!("failed to create '{}': {e}", xcassets_dir.display()))?;

    let root_contents = json!({ "info": { "author": "xcode", "version": 1 } });
    write_pretty_json(&xcassets_dir.join("Contents.json"), &root_contents)?;

    let mut artwork = Artwork::new(manifest_dir);
    let colorset_dir = xcassets_dir.join(format!("{IOS_SPLASH_COLOR_NAME}.colorset"));
    fs::create_dir_all(&colorset_dir)
        .map_err(|e| format!("failed to create '{}': {e}", colorset_dir.display()))?;
    let mut colors = vec![xcassets_srgb_color(&splash.background, false)?];
    if let Some(dark_bg) = &splash.dark_background {
        colors.push(xcassets_srgb_color(dark_bg, true)?);
    }
    write_pretty_json(
        &colorset_dir.join("Contents.json"),
        &json!({ "colors": colors, "info": { "author": "xcode", "version": 1 } }),
    )?;

    if splash.has_any_image() {
        let imageset_dir = xcassets_dir.join(format!("{IOS_SPLASH_IMAGE_NAME}.imageset"));
        fs::create_dir_all(&imageset_dir)
            .map_err(|e| format!("failed to create '{}': {e}", imageset_dir.display()))?;
        let mut images = Vec::new();
        if let Some(light_rel) = &splash.image {
            let source = artwork.image(light_rel)?;
            for (suffix, scale) in [("1x", 1.0_f32), ("2x", 2.0_f32), ("3x", 3.0_f32)] {
                let png = source.splash(splash.image_width, scale)?;
                let filename = format!("splash@{suffix}.png");
                fs::write(imageset_dir.join(&filename), &png.bytes)
                    .map_err(|e| format!("failed to write '{filename}': {e}"))?;
                images.push(json!({ "filename": filename, "idiom": "universal", "scale": suffix }));
            }
        } else {
            fs::write(imageset_dir.join("splash@1x.png"), transparent_1x1_png()?)
                .map_err(|e| format!("failed to write splash fallback PNG: {e}"))?;
            images
                .push(json!({ "filename": "splash@1x.png", "idiom": "universal", "scale": "1x" }));
        }
        if let Some(dark_rel) = &splash.dark_image {
            let source = artwork.image(dark_rel)?;
            for (suffix, scale) in [("1x", 1.0_f32), ("2x", 2.0_f32), ("3x", 3.0_f32)] {
                let png = source.splash(splash.image_width, scale)?;
                let filename = format!("splash-dark@{suffix}.png");
                fs::write(imageset_dir.join(&filename), &png.bytes)
                    .map_err(|e| format!("failed to write '{filename}': {e}"))?;
                images.push(json!({
                    "appearances": [{ "appearance": "luminosity", "value": "dark" }],
                    "filename": filename,
                    "idiom": "universal",
                    "scale": suffix
                }));
            }
        }
        write_pretty_json(
            &imageset_dir.join("Contents.json"),
            &json!({ "images": images, "info": { "author": "xcode", "version": 1 } }),
        )?;
    }
    Ok(())
}

/// Compiles `xcassets_dir` with `xcrun actool` into `<app_bundle_dir>/Assets.car`.
pub(crate) fn compile_ios_xcassets(
    xcassets_dir: &Path,
    app_bundle_dir: &Path,
    platform: &str,
    min_ios: &str,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        let partial_plist = app_bundle_dir.join(".nv-actool-partial.plist");
        let output = Command::new("xcrun")
            .args(["actool", "--compile"])
            .arg(app_bundle_dir)
            .args([
                "--platform",
                platform,
                "--minimum-deployment-target",
                min_ios,
                "--output-partial-info-plist",
            ])
            .arg(&partial_plist)
            .arg(xcassets_dir)
            .output()
            .map_err(|e| format!("failed to invoke `xcrun actool`: {e}"))?;
        let _ = fs::remove_file(&partial_plist);
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(format!(
                "`xcrun actool` exited with {}:\n{stdout}{stderr}",
                output.status
            ));
        }
        let assets_car = app_bundle_dir.join("Assets.car");
        if !assets_car.is_file() {
            return Err(format!(
                "`xcrun actool` did not produce '{}'",
                assets_car.display()
            ));
        }
        Ok(assets_car)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (xcassets_dir, app_bundle_dir, platform, min_ios);
        Err(
            "iOS asset catalog compilation (`xcrun actool`) requires macOS with Xcode installed"
                .to_owned(),
        )
    }
}

/// Generates a temporary `Assets.xcassets` and compiles it into `<app_bundle_dir>/Assets.car`.
pub(crate) fn stage_ios_splash_assets_car(
    manifest_dir: &Path,
    splash: &SplashSection,
    app_bundle_dir: &Path,
    platform: &str,
    min_ios: &str,
) -> Result<PathBuf, String> {
    let temp_xcassets = app_bundle_dir
        .parent()
        .unwrap_or(app_bundle_dir)
        .join(format!(
            ".nv-splash-xcassets-{}.xcassets",
            std::process::id()
        ));
    generate_ios_xcassets(manifest_dir, splash, &temp_xcassets)?;
    let result = compile_ios_xcassets(&temp_xcassets, app_bundle_dir, platform, min_ios);
    let _ = fs::remove_dir_all(&temp_xcassets);
    result
}

// ---------------------------------------------------------------------------
// macOS Contents/Resources/ staging + cache stamp
// ---------------------------------------------------------------------------

/// Stage the compiled icon and any standard and Retina launch images before signing.
pub(crate) fn stage_macos_resources(
    artwork: &mut Artwork<'_>,
    app: &AppSection,
    resources_dir: &Path,
) -> Result<(), String> {
    if app.icon.is_none()
        && !app
            .splash
            .as_ref()
            .is_some_and(SplashSection::has_any_image)
    {
        return Ok(());
    }
    fs::create_dir_all(resources_dir)
        .map_err(|e| format!("failed to create '{}': {e}", resources_dir.display()))?;
    if let Some(rel) = &app.icon {
        write_macos_icon(artwork.image(rel)?, resources_dir)?;
    }
    let Some(splash) = &app.splash else {
        return Ok(());
    };
    for (rel_opt, stem) in [
        (splash.image.as_deref(), IOS_SPLASH_IMAGE_NAME),
        (splash.dark_image.as_deref(), MACOS_SPLASH_DARK_IMAGE_NAME),
    ] {
        let Some(rel) = rel_opt else { continue };
        let source = artwork.image(rel)?;
        for (suffix, scale) in [("", 1.0_f32), ("@2x", 2.0_f32)] {
            let png = source.splash(splash.image_width, scale)?;
            let out = resources_dir.join(format!("{stem}{suffix}.png"));
            fs::write(&out, &png.bytes)
                .map_err(|e| format!("failed to write '{}': {e}", out.display()))?;
        }
    }
    Ok(())
}

fn write_pretty_json(path: &Path, val: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(val)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize JSON for '{}': {e}", path.display()))?;
    fs::write(path, text).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

/// iconutil requires ten named slots but only seven distinct pixel sizes.
fn write_macos_icon(source: &Image, resources: &Path) -> Result<(), String> {
    let iconset = resources.join("AppIcon.iconset");
    fs::create_dir(&iconset)
        .map_err(|e| format!("failed to create '{}': {e}", iconset.display()))?;
    let mut sizes = BTreeMap::new();
    for points in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let side = points * scale;
            let file = iconset.join(format!("icon_{points}x{points}{suffix}.png"));
            if let Some(existing) = sizes.get(&side) {
                fs::copy(existing, &file)
                    .map_err(|e| format!("failed to copy '{}': {e}", file.display()))?;
            } else {
                fs::write(&file, source.icon(side)?)
                    .map_err(|e| format!("failed to write '{}': {e}", file.display()))?;
                sizes.insert(side, file);
            }
        }
    }
    let output = resources.join(MACOS_ICON_FILE);
    run_checked(
        "iconutil",
        &[
            "-c".to_owned(),
            "icns".to_owned(),
            "-o".to_owned(),
            output.display().to_string(),
            iconset.display().to_string(),
        ],
    )?;
    fs::remove_dir_all(&iconset)
        .map_err(|e| format!("failed to remove '{}': {e}", iconset.display()))?;
    if !output.is_file() {
        return Err(format!("iconutil did not produce '{}'", output.display()));
    }
    Ok(())
}
