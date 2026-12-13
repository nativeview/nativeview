//! Shared build-time image loading and rasterization for icons and launch screens.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_cli::manifest::{AppSection, NvManifest};
use nativeview_image::cache::{decode_png, encode_rgb_png, encode_rgba_png};
use nativeview_resources::{AssetBytes, DEFAULT_MAX_ASSET_BYTES, read_contained_file};
use tiny_skia::{BlendMode, FilterQuality, Pixmap, PixmapPaint, Transform};

use super::svg_raster::{render_usvg_group, rgba_to_premul_pixmap};

mod desktop;
pub(crate) use desktop::{linux_icon_png, write_windows_logos};

/// Read a file once per package, even when the icon and splash use the same path.
/// Keep decoding lazy so a macOS dev cache hit only reads the source bytes.
pub(crate) struct Artwork<'a> {
    root: &'a Path,
    files: BTreeMap<String, Source>,
}

struct Source {
    bytes: AssetBytes,
    decoded: OnceCell<Result<Image, String>>,
}

impl<'a> Artwork<'a> {
    pub(crate) fn new(root: &'a Path) -> Self {
        Self {
            root: NvManifest::app_dir_for(root),
            files: BTreeMap::new(),
        }
    }

    fn source(&mut self, rel: &str) -> Result<&Source, String> {
        match self.files.entry(rel.to_owned()) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                // Manifest paths are literal filenames. The asset reader accepts URL paths.
                let payload = read_contained_file(
                    self.root,
                    &rel.replace('%', "%25"),
                    DEFAULT_MAX_ASSET_BYTES,
                )
                .map_err(|e| format!("failed to read app artwork '{rel}': {e}"))?;
                Ok(entry.insert(Source {
                    bytes: payload.bytes,
                    decoded: OnceCell::new(),
                }))
            }
        }
    }

    /// Web launch images are served directly from their original source bytes.
    pub(crate) fn bytes(&mut self, rel: &str) -> Result<&[u8], String> {
        Ok(&self.source(rel)?.bytes)
    }

    pub(crate) fn image(&mut self, rel: &str) -> Result<&Image, String> {
        let source = self.source(rel)?;
        source
            .decoded
            .get_or_init(|| Image::decode(&source.bytes, ImageFormat::from_path(Path::new(rel))?))
            .as_ref()
            .map_err(|e| format!("invalid app artwork '{rel}': {e}"))
    }

    /// Keep roles distinct when the user swaps files or changes only their contents.
    pub(crate) fn append_stamp(
        &mut self,
        app: &AppSection,
        stamp: &mut Vec<u8>,
    ) -> Result<(), String> {
        let splash = app.splash.as_ref();
        for path in [
            app.icon.as_deref(),
            splash.and_then(|s| s.image.as_deref()),
            splash.and_then(|s| s.dark_image.as_deref()),
        ] {
            if let Some(rel) = path {
                let source = self.source(rel)?;
                stamp.extend_from_slice(rel.as_bytes());
                stamp.push(0);
                stamp.extend_from_slice(&nativeview_abi::xxh64(&source.bytes, 0).to_le_bytes());
            } else {
                stamp.push(0);
            }
        }
        Ok(())
    }
}

/// Cached outputs have fixed filenames in one managed subdirectory. Refuse
/// symlinks before updating or pruning them in a reused build directory.
pub(crate) fn check_resource_path(path: &Path) -> Result<(), String> {
    if path.is_symlink() || path.parent().is_some_and(Path::is_symlink) {
        return Err(format!(
            "refusing to update symlinked resource '{}'",
            path.display()
        ));
    }
    Ok(())
}

/// Supported package artwork source formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageFormat {
    Svg,
    Png,
}

impl ImageFormat {
    pub(crate) fn from_path(path: &Path) -> Result<Self, String> {
        match path.extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case("svg") => Ok(Self::Svg),
            Some(e) if e.eq_ignore_ascii_case("png") => Ok(Self::Png),
            _ => Err(format!(
                "unsupported artwork format for '{}' (expected .svg or .png)",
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

pub(crate) enum Image {
    Svg(Box<usvg::Tree>),
    Png(Pixmap),
}

impl Image {
    pub(crate) fn decode(bytes: &[u8], format: ImageFormat) -> Result<Self, String> {
        match format {
            ImageFormat::Svg => {
                // usvg otherwise resolves image hrefs against the build process's cwd,
                // including absolute paths. Only embedded images belong in a package.
                let external = AtomicBool::new(false);
                let mut resolvers = usvg::Resolvers::default();
                resolvers.image_href.resolve_string = Box::new(|_, _, _| {
                    external.store(true, Ordering::Relaxed);
                    None
                });
                let svg =
                    std::str::from_utf8(bytes).map_err(|e| format!("invalid UTF-8 SVG: {e}"))?;
                let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &resolvers)
                    .map_err(|e| format!("failed to parse SVG: {e}"))?;
                if external.load(Ordering::Relaxed) {
                    return Err(
                        "SVG references an external image, embed it as a data URI".to_owned()
                    );
                }
                Ok(Self::Svg(Box::new(tree)))
            }
            ImageFormat::Png => {
                let decoded =
                    decode_png(bytes).map_err(|e| format!("failed to decode PNG: {e}"))?;
                let pixmap =
                    rgba_to_premul_pixmap(decoded.width(), decoded.height(), decoded.rgba())?;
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

    /// Fit artwork inside a square, preserving the original aspect ratio and centering.
    fn render_square(&self, dst: &mut Pixmap, coverage: f32) {
        let side = dst.width() as f32;
        let (w, h) = self.size();
        let scale = side * coverage / w.max(h);
        let (dw, dh) = (w * scale, h * scale);
        self.render_into(dst, (side - dw) * 0.5, (side - dh) * 0.5, dw, dh);
    }

    fn icon_pixels(&self, side: u32, background: tiny_skia::Color) -> Result<Pixmap, String> {
        let mut pm = Pixmap::new(side, side).ok_or_else(|| format!("invalid icon size: {side}"))?;
        pm.fill(background);
        self.render_square(&mut pm, 1.0);
        Ok(pm)
    }

    pub(crate) fn icon(&self, side: u32) -> Result<Vec<u8>, String> {
        let pm = self.icon_pixels(side, tiny_skia::Color::TRANSPARENT)?;
        Ok(encode_pixmap_png(&pm)?.bytes)
    }

    /// The iOS App Store icon must have no alpha channel, even if every pixel is opaque.
    pub(crate) fn opaque_icon(&self, side: u32) -> Result<Vec<u8>, String> {
        let pm = self.icon_pixels(side, tiny_skia::Color::WHITE)?;
        let mut rgb = Vec::with_capacity(pm.pixels().len() * 3);
        for px in pm.pixels() {
            rgb.extend_from_slice(&[px.red(), px.green(), px.blue()]);
        }
        encode_rgb_png(side, side, &rgb).map_err(|e| format!("failed to encode app icon: {e}"))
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
        .map_err(|e| format!("failed to encode PNG ({w}x{h}): {e}"))?;
    Ok(RasterizedPng {
        width: w,
        height: h,
        bytes,
    })
}

impl Image {
    /// Rasterizes an `.svg` or `.png` splash source at `logical_width * scale` pixels while
    /// preserving its intrinsic aspect ratio.
    pub(crate) fn splash(&self, logical_width: u32, scale: f32) -> Result<RasterizedPng, String> {
        if logical_width == 0 || !scale.is_finite() || scale <= 0.0 {
            return Err(format!(
                "invalid splash rasterization size width={logical_width} scale={scale}"
            ));
        }
        let (src_w, src_h) = self.size();
        let target_w = ((logical_width as f32) * scale).round().max(1.0) as u32;
        let target_h = ((logical_width as f32) * (src_h / src_w) * scale)
            .round()
            .max(1.0) as u32;
        let mut pm = Pixmap::new(target_w, target_h).ok_or_else(|| {
            format!("splash output dimensions out of range: {target_w}x{target_h}")
        })?;
        self.render_into(&mut pm, 0.0, 0.0, target_w as f32, target_h as f32);
        encode_pixmap_png(&pm)
    }

    /// Rasterizes an `.svg` or `.png` splash source onto a transparent square Android 12+ adaptive
    /// splash icon canvas so the logo renders at `logical_width` dp and sits strictly inside the
    /// OS circular mask safe zone (`2/3` of canvas side) without corner clipping.
    pub(crate) fn android_splash(
        &self,
        logical_width: u32,
        scale: f32,
    ) -> Result<RasterizedPng, String> {
        if logical_width == 0 || !scale.is_finite() || scale <= 0.0 {
            return Err(format!(
                "invalid android splash size width={logical_width} scale={scale}"
            ));
        }
        let (src_w, src_h) = self.size();
        let logo_w_dp = logical_width as f32;
        let logo_h_dp = logo_w_dp * (src_h / src_w);
        let diag_dp = logo_w_dp.hypot(logo_h_dp);
        let canvas_dp = (diag_dp * ANDROID_SAFE_CIRCLE_INV_RATIO)
            .ceil()
            .max(ANDROID_ADAPTIVE_BASE_DP);

        let canvas_px = (canvas_dp * scale).round().max(1.0) as u32;
        let draw_w = (logo_w_dp * scale).max(1.0);
        let draw_h = (logo_h_dp * scale).max(1.0);
        let offset_x = ((canvas_px as f32) - draw_w) * 0.5;
        let offset_y = ((canvas_px as f32) - draw_h) * 0.5;

        let mut pm = Pixmap::new(canvas_px, canvas_px).ok_or_else(|| {
            format!("android splash canvas out of range: {canvas_px}x{canvas_px}")
        })?;
        self.render_into(&mut pm, offset_x, offset_y, draw_w, draw_h);
        encode_pixmap_png(&pm)
    }
}

/// Encodes a deterministic 1×1 transparent RGBA PNG (used as a light-mode fallback when only
/// `dark_image` is configured).
pub(crate) fn transparent_1x1_png() -> Result<Vec<u8>, String> {
    encode_rgba_png(1, 1, &[0, 0, 0, 0])
        .map_err(|e| format!("failed to encode 1x1 transparent PNG: {e}"))
}

#[cfg(test)]
mod tests;
