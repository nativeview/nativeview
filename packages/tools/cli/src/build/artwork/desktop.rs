//! Native package logos shared by desktop app and Companion builds.

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{AppSection, SplashSection, WINDOWS_LOGOS};
use tiny_skia::Pixmap;

use super::{Artwork, check_resource_path, encode_pixmap_png};

/// Linux AppDir uses the hicolor 256x256 application icon directory.
pub(crate) fn linux_icon_png(manifest_dir: &Path, app: &AppSection) -> Result<Vec<u8>, String> {
    let mut artwork = Artwork::new(manifest_dir);
    if let Some(rel) = &app.icon {
        return artwork.image(rel)?.icon(256);
    }
    if let Some(rel) = app.splash.as_ref().and_then(|s| s.image.as_deref())
        && artwork.root.join(rel).is_file()
    {
        return Ok(artwork.image(rel)?.splash(256, 1.0)?.bytes);
    }
    let solid_rgba = [0x0B, 0x0F, 0x19, 0xFF].repeat(64 * 64);
    nativeview_image::cache::encode_rgba_png(64, 64, &solid_rgba)
        .map_err(|e| format!("failed to encode fallback icon PNG: {e}"))
}

/// Writes the [`WINDOWS_LOGOS`] PNGs that `Package.appxmanifest` references into `package_dir`:
/// the app icon, or the `[app.splash]` image centered on the splash background, a plain square in that
/// background without an image, or a transparent square without `[app.splash]`.
pub(crate) fn write_windows_logos(
    manifest_dir: &Path,
    app: &AppSection,
    package_dir: &Path,
) -> Result<(), String> {
    let mut artwork = Artwork::new(manifest_dir);
    let splash = app.splash.as_ref();
    let source = app
        .icon
        .as_deref()
        .or_else(|| splash.and_then(|s| s.image.as_deref()))
        .map(|rel| artwork.image(rel))
        .transpose()?;
    let background = splash
        .map(|s| {
            SplashSection::parse_hex_rgb(&s.background)
                .ok_or_else(|| format!("invalid splash hex color '{}'", s.background))
        })
        .transpose()?;
    for (rel, side) in WINDOWS_LOGOS {
        let mut pm = Pixmap::new(*side, *side)
            .ok_or_else(|| format!("Windows logo size out of range: {side}"))?;
        if app.icon.is_none()
            && let Some((r, g, b)) = background
        {
            pm.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        }
        if let Some(src) = &source {
            // Keep the existing 3/4 inset for the splash fallback only.
            src.render_square(&mut pm, if app.icon.is_some() { 1.0 } else { 0.75 });
        }
        let png = encode_pixmap_png(&pm)?;
        let path = package_dir.join(rel.replace('\\', "/"));
        check_resource_path(&path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&path, &png.bytes)
            .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    }
    Ok(())
}
