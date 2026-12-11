//! Deterministic build-time splash screen artwork rasterization (`.svg` and `.png`) and Apple
//! asset packaging (`Assets.xcassets` + `actool` for iOS, `Contents/Resources/` for macOS).

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

use nativeview_cli::manifest::{
    SplashSection, IOS_SPLASH_COLOR_NAME, IOS_SPLASH_IMAGE_NAME, MACOS_SPLASH_DARK_IMAGE_NAME,
    WINDOWS_LOGOS,
};
use nativeview_image::cache::{decode_png, encode_rgba_png};
use serde_json::json;
use tiny_skia::{BlendMode, FilterQuality, Pixmap, PixmapPaint, Transform};

pub(crate) use super::android::splash::{
    generate_android_splash_res, sync_android_splash_res,
};
#[cfg(test)]
pub(crate) use super::android::splash::{
    render_android_colors_xml, render_android_layer_xml, render_android_styles_v31_xml,
    render_android_styles_xml, ANDROID_SPLASH_DENSITIES,
};
use super::svg_raster::{render_usvg_group, rgba_to_premul_pixmap};

/// Supported splash artwork source formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplashImageFormat {
    Svg,
    Png,
}

impl SplashImageFormat {
    pub(crate) fn from_path(path: &Path) -> Result<Self, String> {
        match path.extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case("svg") => Ok(Self::Svg),
            Some(e) if e.eq_ignore_ascii_case("png") => Ok(Self::Png),
            _ => Err(format!(
                "unsupported splash image format for '{}' (expected .svg or .png)",
                path.display()
            )),
        }
    }
}

/// Deterministic rasterized RGBA PNG artifact with its exact pixel dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RasterizedPng {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

/// Android 12+ SplashScreen default icon viewport size (288dp canvas, 192dp circular safe zone).
const ANDROID_ADAPTIVE_BASE_DP: f32 = 288.0;
/// Inverse of Android 12+'s circular safe-zone diameter ratio (`288 / 192 = 240 / 160 = 1.5`).
const ANDROID_SAFE_CIRCLE_INV_RATIO: f32 = 1.5;

enum LoadedSplashSource {
    Svg(Box<usvg::Tree>),
    Png(Pixmap),
}

impl LoadedSplashSource {
    fn load(bytes: &[u8], format: SplashImageFormat) -> Result<Self, String> {
        match format {
            SplashImageFormat::Svg => {
                let opt = usvg::Options::default();
                let tree = usvg::Tree::from_data(bytes, &opt, &usvg::Resolvers::default())
                    .map_err(|e| format!("failed to parse splash SVG: {e}"))?;
                Ok(Self::Svg(Box::new(tree)))
            }
            SplashImageFormat::Png => {
                let decoded = decode_png(bytes)
                    .map_err(|e| format!("failed to decode splash PNG: {e}"))?;
                let pixmap = rgba_to_premul_pixmap(decoded.width(), decoded.height(), decoded.rgba())?;
                Ok(Self::Png(pixmap))
            }
        }
    }

    fn size(&self) -> (f32, f32) {
        match self {
            Self::Svg(tree) => {
                let s = tree.size();
                (s.width(), s.height())
            }
            Self::Png(pm) => (pm.width() as f32, pm.height() as f32),
        }
    }

    fn render_into(
        &self,
        dst: &mut Pixmap,
        offset_x: f32,
        offset_y: f32,
        draw_w: f32,
        draw_h: f32,
    ) {
        let (src_w, src_h) = self.size();
        let sx = draw_w / src_w;
        let sy = draw_h / src_h;
        let ts = Transform::from_row(sx, 0.0, 0.0, sy, offset_x, offset_y);
        match self {
            Self::Svg(tree) => render_usvg_group(tree.root(), ts, dst),
            Self::Png(src_pm) => {
                let paint = PixmapPaint {
                    opacity: 1.0,
                    blend_mode: BlendMode::SourceOver,
                    quality: FilterQuality::Bicubic,
                };
                dst.draw_pixmap(0, 0, src_pm.as_ref(), &paint, ts, None);
            }
        }
    }
}

fn encode_pixmap_png(pixmap: &Pixmap) -> Result<RasterizedPng, String> {
    let w = pixmap.width();
    let h = pixmap.height();
    let mut straight = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for px in pixmap.pixels() {
        let a = px.alpha();
        if a == 0 {
            straight.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            straight.extend_from_slice(&[px.red(), px.green(), px.blue(), 255]);
        } else {
            let a16 = u16::from(a);
            let half = a16 / 2;
            let unpremul = |c: u8| ((u16::from(c) * 255 + half) / a16).min(255) as u8;
            straight.extend_from_slice(&[
                unpremul(px.red()),
                unpremul(px.green()),
                unpremul(px.blue()),
                a,
            ]);
        }
    }
    let bytes = encode_rgba_png(w, h, &straight)
        .map_err(|e| format!("failed to encode splash PNG ({w}x{h}): {e}"))?;
    Ok(RasterizedPng { width: w, height: h, bytes })
}

/// Rasterizes an `.svg` or `.png` splash source at `logical_width * scale` pixels while
/// preserving its intrinsic aspect ratio.
pub(crate) fn rasterize_splash_image(
    bytes: &[u8],
    format: SplashImageFormat,
    logical_width: u32,
    scale: f32,
) -> Result<RasterizedPng, String> {
    if logical_width == 0 || !scale.is_finite() || scale <= 0.0 {
        return Err(format!("invalid splash rasterization size width={logical_width} scale={scale}"));
    }
    let src = LoadedSplashSource::load(bytes, format)?;
    let (src_w, src_h) = src.size();
    let target_w = ((logical_width as f32) * scale).round().max(1.0) as u32;
    let target_h = ((logical_width as f32) * (src_h / src_w) * scale).round().max(1.0) as u32;
    let mut pm = Pixmap::new(target_w, target_h)
        .ok_or_else(|| format!("splash output dimensions out of range: {target_w}x{target_h}"))?;
    src.render_into(&mut pm, 0.0, 0.0, target_w as f32, target_h as f32);
    encode_pixmap_png(&pm)
}

/// Rasterizes an `.svg` or `.png` splash source onto a transparent square Android 12+ adaptive
/// splash icon canvas so the logo renders at `logical_width` dp and sits strictly inside the
/// OS circular mask safe zone (`2/3` of canvas side) without corner clipping.
pub(crate) fn rasterize_android_splash_icon(
    bytes: &[u8],
    format: SplashImageFormat,
    logical_width: u32,
    scale: f32,
) -> Result<RasterizedPng, String> {
    if logical_width == 0 || !scale.is_finite() || scale <= 0.0 {
        return Err(format!("invalid android splash size width={logical_width} scale={scale}"));
    }
    let src = LoadedSplashSource::load(bytes, format)?;
    let (src_w, src_h) = src.size();
    let logo_w_dp = logical_width as f32;
    let logo_h_dp = logo_w_dp * (src_h / src_w);
    let diag_dp = logo_w_dp.hypot(logo_h_dp);
    let canvas_dp = (diag_dp * ANDROID_SAFE_CIRCLE_INV_RATIO).ceil().max(ANDROID_ADAPTIVE_BASE_DP);

    let canvas_px = (canvas_dp * scale).round().max(1.0) as u32;
    let draw_w = (logo_w_dp * scale).max(1.0);
    let draw_h = (logo_h_dp * scale).max(1.0);
    let offset_x = ((canvas_px as f32) - draw_w) * 0.5;
    let offset_y = ((canvas_px as f32) - draw_h) * 0.5;

    let mut pm = Pixmap::new(canvas_px, canvas_px)
        .ok_or_else(|| format!("android splash canvas out of range: {canvas_px}x{canvas_px}"))?;
    src.render_into(&mut pm, offset_x, offset_y, draw_w, draw_h);
    encode_pixmap_png(&pm)
}

/// Encodes a deterministic 1×1 transparent RGBA PNG (used as a light-mode fallback when only
/// `dark_image` is configured).
pub(crate) fn transparent_1x1_png() -> Result<Vec<u8>, String> {
    encode_rgba_png(1, 1, &[0, 0, 0, 0])
        .map_err(|e| format!("failed to encode 1x1 transparent PNG: {e}"))
}

/// Writes the [`WINDOWS_LOGOS`] PNGs that `Package.appxmanifest` references into `package_dir`:
/// the `[app.splash]` image centered on the splash background, a plain square in that
/// background without an image, or a transparent square without `[app.splash]`.
pub(crate) fn write_windows_logos(
    manifest_dir: &Path,
    splash: Option<&SplashSection>,
    package_dir: &Path,
) -> Result<(), String> {
    let source = match splash.and_then(|s| s.image.as_deref()) {
        Some(rel) => {
            let (bytes, format) = read_splash_asset(manifest_dir, rel)?;
            Some(LoadedSplashSource::load(&bytes, format)?)
        }
        None => None,
    };
    let background = splash
        .map(|s| {
            SplashSection::parse_hex_rgb(&s.background)
                .ok_or_else(|| format!("invalid splash hex color '{}'", s.background))
        })
        .transpose()?;
    for (rel, side) in WINDOWS_LOGOS {
        let mut pm = Pixmap::new(*side, *side)
            .ok_or_else(|| format!("Windows logo size out of range: {side}"))?;
        if let Some((r, g, b)) = background {
            pm.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        }
        if let Some(src) = &source {
            // The logo fills 3/4 of the tile, like the Visual Studio MSIX templates.
            let (w, h) = src.size();
            let scale = (*side as f32 * 0.75) / w.max(h);
            let (dw, dh) = (w * scale, h * scale);
            let side = *side as f32;
            src.render_into(&mut pm, (side - dw) * 0.5, (side - dh) * 0.5, dw, dh);
        }
        let png = encode_pixmap_png(&pm)?;
        let path = package_dir.join(rel.replace('\\', "/"));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&path, &png.bytes)
            .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    }
    Ok(())
}

pub(crate) fn read_splash_asset(
    manifest_dir: &Path,
    rel: &str,
) -> Result<(Vec<u8>, SplashImageFormat), String> {
    let path = manifest_dir.join(rel);
    let format = SplashImageFormat::from_path(&path)?;
    let bytes = fs::read(&path)
        .map_err(|e| format!("failed to read splash asset '{}': {e}", path.display()))?;
    Ok((bytes, format))
}

// ---------------------------------------------------------------------------
// iOS Assets.xcassets + actool compilation
// ---------------------------------------------------------------------------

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
            let (raw, fmt) = read_splash_asset(manifest_dir, light_rel)?;
            for (suffix, scale) in [("1x", 1.0_f32), ("2x", 2.0_f32), ("3x", 3.0_f32)] {
                let png = rasterize_splash_image(&raw, fmt, splash.image_width, scale)?;
                let filename = format!("splash@{suffix}.png");
                fs::write(imageset_dir.join(&filename), &png.bytes)
                    .map_err(|e| format!("failed to write '{filename}': {e}"))?;
                images.push(json!({ "filename": filename, "idiom": "universal", "scale": suffix }));
            }
        } else {
            fs::write(imageset_dir.join("splash@1x.png"), transparent_1x1_png()?)
                .map_err(|e| format!("failed to write splash fallback PNG: {e}"))?;
            images.push(json!({ "filename": "splash@1x.png", "idiom": "universal", "scale": "1x" }));
        }
        if let Some(dark_rel) = &splash.dark_image {
            let (raw, fmt) = read_splash_asset(manifest_dir, dark_rel)?;
            for (suffix, scale) in [("1x", 1.0_f32), ("2x", 2.0_f32), ("3x", 3.0_f32)] {
                let png = rasterize_splash_image(&raw, fmt, splash.image_width, scale)?;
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
            .args(["--platform", platform, "--minimum-deployment-target", min_ios, "--output-partial-info-plist"])
            .arg(&partial_plist)
            .arg(xcassets_dir)
            .output()
            .map_err(|e| format!("failed to invoke `xcrun actool`: {e}"))?;
        let _ = fs::remove_file(&partial_plist);
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(format!("`xcrun actool` exited with {}:\n{stdout}{stderr}", output.status));
        }
        let assets_car = app_bundle_dir.join("Assets.car");
        if !assets_car.is_file() {
            return Err(format!("`xcrun actool` did not produce '{}'", assets_car.display()));
        }
        Ok(assets_car)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (xcassets_dir, app_bundle_dir, platform, min_ios);
        Err("iOS asset catalog compilation (`xcrun actool`) requires macOS with Xcode installed".to_owned())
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
        .join(format!(".nv-splash-xcassets-{}.xcassets", std::process::id()));
    generate_ios_xcassets(manifest_dir, splash, &temp_xcassets)?;
    let result = compile_ios_xcassets(&temp_xcassets, app_bundle_dir, platform, min_ios);
    let _ = fs::remove_dir_all(&temp_xcassets);
    result
}

// ---------------------------------------------------------------------------
// macOS Contents/Resources/ staging + cache stamp
// ---------------------------------------------------------------------------

/// Rasterizes `[app.splash]` image assets into `<resources_dir>` (`Contents/Resources/`) at
/// `@1x` and `@2x` so AppKit's `NSImage(named: "NvSplashImage")` loads crisp Retina artwork.
pub(crate) fn stage_macos_splash_resources(
    manifest_dir: &Path,
    splash: &SplashSection,
    resources_dir: &Path,
) -> Result<(), String> {
    if !splash.has_any_image() {
        return Ok(());
    }
    fs::create_dir_all(resources_dir)
        .map_err(|e| format!("failed to create '{}': {e}", resources_dir.display()))?;
    for (rel_opt, stem) in [
        (splash.image.as_deref(), IOS_SPLASH_IMAGE_NAME),
        (splash.dark_image.as_deref(), MACOS_SPLASH_DARK_IMAGE_NAME),
    ] {
        let Some(rel) = rel_opt else { continue };
        let (raw, fmt) = read_splash_asset(manifest_dir, rel)?;
        for (suffix, scale) in [("", 1.0_f32), ("@2x", 2.0_f32)] {
            let png = rasterize_splash_image(&raw, fmt, splash.image_width, scale)?;
            let out = resources_dir.join(format!("{stem}{suffix}.png"));
            fs::write(&out, &png.bytes)
                .map_err(|e| format!("failed to write '{}': {e}", out.display()))?;
        }
    }
    Ok(())
}

/// Returns deterministic bytes of configured splash image sources for macOS dev bundle caching.
pub(crate) fn hash_macos_splash_assets(
    manifest_dir: &Path,
    splash: &SplashSection,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    for rel_opt in [splash.image.as_deref(), splash.dark_image.as_deref()] {
        if let Some(rel) = rel_opt {
            let (raw, _) = read_splash_asset(manifest_dir, rel)?;
            buf.push(1);
            buf.extend_from_slice(&(raw.len() as u64).to_le_bytes());
            buf.extend_from_slice(&raw);
        } else {
            buf.push(0);
        }
    }
    Ok(buf)
}

fn write_pretty_json(path: &Path, val: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(val)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize JSON for '{}': {e}", path.display()))?;
    fs::write(path, text).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}
