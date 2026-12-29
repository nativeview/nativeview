//! Build-time responsive image resizing and format variant generation (original + WebP + optional
//! AVIF), content-hashed with `xxh64`, cached via [`BuildCache`], and registered in
//! [`AssetManifest::images`].

pub mod codec;
#[cfg(test)]
mod tests;
mod tools;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_web_delivery::manifest::{ImageVariantRecord, ResponsiveImageRecord};

use crate::PackError;
use crate::cache::{BuildCache, CacheStats, step_cache_key};
use crate::compress::{content_hash_12, hashed_filename};
use crate::pack::join_rel;
pub use codec::{
    ImageDecodeLimits, RgbaFrame, decode_jpeg, decode_png, encode_jpeg, encode_png,
    resize_box_average,
};
use tools::{encode_avif_via_avifenc, encode_webp_via_cwebp, probe_encoder_fingerprint};

/// Default responsive image breakpoints emitted when `[web.images].widths` is not customized.
pub const DEFAULT_RESPONSIVE_IMAGE_WIDTHS: [u32; 4] = [320, 640, 1024, 1600];

/// Default lossy quality (`1..=100`) used for JPEG/WebP/AVIF variants.
pub const DEFAULT_IMAGE_QUALITY: u8 = 82;

/// One raster image source queued for build-time responsive resizing and format conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageSourceInput {
    /// Logical source path recorded as the key in `AssetManifest::images` (e.g. `"images/hero.png"`).
    pub logical_path: String,
    /// Source file on disk.
    pub source_path: PathBuf,
}

/// Configuration for build-time responsive image generation in [`crate::PackOptions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePipelineConfig {
    /// Target responsive pixel widths (deduplicated, never upscaled beyond intrinsic width).
    pub widths: Vec<u32>,
    /// Emit WebP variants alongside the original format (default `true`).
    pub emit_webp: bool,
    /// Emit AVIF variants when `avifenc` or a custom encoder hook is available (default `true`).
    pub emit_avif: bool,
    /// Lossy encoding quality (`1..=100`, default `82`).
    pub quality: u8,
    /// Hard source file size ceiling in bytes (default `32 MiB`).
    pub max_source_bytes: usize,
    /// Hard single-axis source/output pixel dimension ceiling (default `16_384`).
    pub max_dimension: u32,
    /// Hard total source pixel ceiling (default `64_000_000`).
    pub max_pixels: u64,
    /// Optional explicit `cwebp` binary path (empty disables external `cwebp` probing).
    pub cwebp_bin: Option<String>,
    /// Optional explicit `avifenc` binary path (empty disables external `avifenc` probing).
    pub avifenc_bin: Option<String>,
}

impl Default for ImagePipelineConfig {
    fn default() -> Self {
        Self {
            widths: DEFAULT_RESPONSIVE_IMAGE_WIDTHS.to_vec(),
            emit_webp: true,
            emit_avif: true,
            quality: DEFAULT_IMAGE_QUALITY,
            max_source_bytes: ImageDecodeLimits::default().max_source_bytes,
            max_dimension: ImageDecodeLimits::default().max_dimension,
            max_pixels: ImageDecodeLimits::default().max_pixels,
            cwebp_bin: None,
            avifenc_bin: None,
        }
    }
}

/// Signature for custom build-time image format encoders (`(frame, quality) -> Result<bytes, err>`).
pub type ImageVariantEncoderFn<'a> = &'a (dyn Fn(&RgbaFrame, u8) -> Result<Vec<u8>, String> + Sync);

/// Optional custom encoder overrides for tests or embedders (e.g. in-process AVIF/WebP encoders).
#[derive(Default)]
pub struct ImageVariantEncoders<'a> {
    /// Custom WebP encoder `(frame, quality) -> Result<bytes, err>`.
    pub webp: Option<ImageVariantEncoderFn<'a>>,
    /// Custom AVIF encoder `(frame, quality) -> Result<bytes, err>`.
    pub avif: Option<ImageVariantEncoderFn<'a>>,
    /// Fingerprint tag for custom encoders so `BuildCache` invalidates on encoder change.
    pub custom_fingerprint: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceRasterFormat {
    Png,
    Jpeg,
}

impl SourceRasterFormat {
    fn detect(path: &Path, bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
            return Ok(Self::Png);
        }
        if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
            return Ok(Self::Jpeg);
        }
        Err(format!(
            "unsupported or unrecognized raster image format for '{}' (expected PNG or JPEG)",
            path.display()
        ))
    }

    const fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    const fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

fn validate_logical_image_path(logical: &str) -> Result<String, PackError> {
    let trimmed = logical.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains('\\')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7F)
    {
        return Err(PackError::Message(format!(
            "invalid image logical_path '{logical}'"
        )));
    }
    if trimmed.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..") {
        return Err(PackError::Message(format!(
            "image logical_path '{logical}' must not contain empty, '.', or '..' segments"
        )));
    }
    Ok(trimmed.to_owned())
}

/// Computes sorted, deduplicated target widths strictly `<= intrinsic_width` (never upscaling).
#[must_use]
pub fn compute_target_widths(configured: &[u32], intrinsic_width: u32) -> Vec<u32> {
    if intrinsic_width == 0 {
        return Vec::new();
    }
    let mut out: Vec<u32> = configured
        .iter()
        .copied()
        .filter(|&w| w > 0 && w <= intrinsic_width)
        .collect();
    if out.is_empty() || !out.contains(&intrinsic_width) {
        out.push(intrinsic_width);
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Computes aspect-ratio-preserving height for `target_w` given `(src_w, src_h)`.
#[must_use]
pub fn scaled_height_for_width(src_w: u32, src_h: u32, target_w: u32) -> u32 {
    if src_w == 0 || src_h == 0 || target_w == 0 {
        return 1;
    }
    if target_w == src_w {
        return src_h;
    }
    let num = u64::from(src_h) * u64::from(target_w) + u64::from(src_w) / 2;
    (num / u64::from(src_w)).max(1) as u32
}

/// Packs responsive image variants for all `images` into `out_dir/assets_subdir`, consulting
/// `cache` to avoid re-encoding unchanged inputs, and returns the map registered in
/// `AssetManifest::images`.
#[allow(clippy::too_many_arguments)]
pub fn pack_image_assets(
    images: &[ImageSourceInput],
    out_dir: &Path,
    assets_subdir: &str,
    config: &ImagePipelineConfig,
    encoders: Option<&ImageVariantEncoders<'_>>,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
    warnings: &mut Vec<String>,
) -> Result<BTreeMap<String, ResponsiveImageRecord>, PackError> {
    if images.is_empty() {
        return Ok(BTreeMap::new());
    }

    let limits = ImageDecodeLimits {
        max_source_bytes: config.max_source_bytes,
        max_dimension: config.max_dimension,
        max_pixels: config.max_pixels,
    };
    let quality = config.quality.clamp(1, 100);
    let custom_webp = encoders.and_then(|e| e.webp);
    let custom_avif = encoders.and_then(|e| e.avif);
    let custom_fp = encoders.map_or("", |e| e.custom_fingerprint);

    let cwebp_bin = match config.cwebp_bin.as_deref() {
        Some("") => None,
        Some(custom) => Some(custom),
        None => Some("cwebp"),
    };
    let cwebp_fp = if config.emit_webp && custom_webp.is_none() {
        cwebp_bin.and_then(probe_encoder_fingerprint)
    } else {
        None
    };

    let avifenc_bin = match config.avifenc_bin.as_deref() {
        Some("") => None,
        Some(custom) => Some(custom),
        None => Some("avifenc"),
    };
    let avifenc_fp = if config.emit_avif && custom_avif.is_none() {
        avifenc_bin.and_then(probe_encoder_fingerprint)
    } else {
        None
    };

    let mut webp_missing_warned = false;
    let mut avif_missing_warned = false;
    let mut records = BTreeMap::new();

    for src in images {
        let logical = validate_logical_image_path(&src.logical_path)?;
        let meta = fs::metadata(&src.source_path).map_err(|e| {
            PackError::Message(format!(
                "failed to stat image '{}': {e}",
                src.source_path.display()
            ))
        })?;
        if meta.len() > limits.max_source_bytes as u64 {
            return Err(PackError::Message(format!(
                "image '{}' size {} exceeds max_source_bytes {}",
                src.source_path.display(),
                meta.len(),
                limits.max_source_bytes
            )));
        }
        let source_bytes = fs::read(&src.source_path).map_err(|e| {
            PackError::Message(format!(
                "failed to read image '{}': {e}",
                src.source_path.display()
            ))
        })?;
        let src_fmt = SourceRasterFormat::detect(&src.source_path, &source_bytes)
            .map_err(PackError::Message)?;
        let decoded = match src_fmt {
            SourceRasterFormat::Png => decode_png(&source_bytes, limits),
            SourceRasterFormat::Jpeg => decode_jpeg(&source_bytes, limits),
        }
        .map_err(|e| {
            PackError::Message(format!(
                "failed to decode image '{}': {e}",
                src.source_path.display()
            ))
        })?;

        let target_widths = compute_target_widths(&config.widths, decoded.width);
        let stem = sanitize_stem(
            src.source_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("image"),
        );

        let mut variants = Vec::new();
        let mut fallback_path = String::new();

        for &w in &target_widths {
            let h = scaled_height_for_width(decoded.width, decoded.height, w);
            let mut resized: Option<RgbaFrame> = None;
            let mut cached_png_for_tools: Option<Vec<u8>> = None;

            // 1. Original format variant (PNG or JPEG).
            let orig_fp = format!("v1|orig|fmt={}|w={w}|h={h}|q={quality}", src_fmt.ext());
            let orig_bytes = cached_or_encode(cache, stats, &source_bytes, &orig_fp, || {
                let frame = get_or_resize(&decoded, &mut resized, w, h)?;
                match src_fmt {
                    SourceRasterFormat::Png => encode_png(frame),
                    SourceRasterFormat::Jpeg => encode_jpeg(frame, quality),
                }
            })
            .map_err(PackError::Message)?;
            if src_fmt == SourceRasterFormat::Png {
                cached_png_for_tools = Some(orig_bytes.clone());
            }
            let orig_rec = write_variant_file(
                out_dir,
                assets_subdir,
                &stem,
                w,
                h,
                src_fmt.ext(),
                src_fmt.mime(),
                &orig_bytes,
            )?;
            fallback_path = orig_rec.path.clone();
            variants.push(orig_rec);

            // 2. WebP variant (custom encoder or `cwebp`; never emits bloated uncompressed 4-BPP VP8L).
            if config.emit_webp {
                if let Some(enc) = custom_webp {
                    let webp_fp = format!("v1|webp|w={w}|h={h}|q={quality}|eng=custom:{custom_fp}");
                    let webp_bytes = cached_or_encode(cache, stats, &source_bytes, &webp_fp, || {
                        let frame = get_or_resize(&decoded, &mut resized, w, h)?;
                        enc(frame, quality)
                    })
                    .map_err(PackError::Message)?;
                    variants.push(write_variant_file(
                        out_dir,
                        assets_subdir,
                        &stem,
                        w,
                        h,
                        "webp",
                        "image/webp",
                        &webp_bytes,
                    )?);
                } else if let (Some(bin), Some(ref fp)) = (cwebp_bin, cwebp_fp.as_ref()) {
                    let webp_fp = format!("v1|webp|w={w}|h={h}|q={quality}|eng=cwebp:{fp}");
                    let webp_res = cached_or_encode(cache, stats, &source_bytes, &webp_fp, || {
                        let frame = get_or_resize(&decoded, &mut resized, w, h)?;
                        let png_in = match cached_png_for_tools {
                            Some(ref bytes) => bytes.clone(),
                            None => {
                                let encoded = encode_png(frame)?;
                                cached_png_for_tools = Some(encoded.clone());
                                encoded
                            }
                        };
                        encode_webp_via_cwebp(bin, &png_in, quality)
                            .ok_or_else(|| "cwebp failed to emit WebP".to_owned())
                    });
                    // Size guard: only emit WebP when it genuinely shrinks vs the original format.
                    if let Ok(webp_bytes) = webp_res
                        && webp_bytes.len() < orig_bytes.len()
                    {
                        variants.push(write_variant_file(
                            out_dir,
                            assets_subdir,
                            &stem,
                            w,
                            h,
                            "webp",
                            "image/webp",
                            &webp_bytes,
                        )?);
                    }
                } else if !webp_missing_warned {
                    webp_missing_warned = true;
                    warnings.push(
                        "cwebp not found on PATH; skipping build-time WebP variants (original format emitted)"
                            .to_owned(),
                    );
                }
            }

            // 3. Optional AVIF variant (custom encoder or `avifenc` when installed; size-guarded).
            if config.emit_avif {
                if let Some(enc) = custom_avif {
                    let avif_fp = format!("v1|avif|w={w}|h={h}|q={quality}|eng=custom:{custom_fp}");
                    let avif_bytes = cached_or_encode(cache, stats, &source_bytes, &avif_fp, || {
                        let frame = get_or_resize(&decoded, &mut resized, w, h)?;
                        enc(frame, quality)
                    })
                    .map_err(PackError::Message)?;
                    variants.push(write_variant_file(
                        out_dir,
                        assets_subdir,
                        &stem,
                        w,
                        h,
                        "avif",
                        "image/avif",
                        &avif_bytes,
                    )?);
                } else if let (Some(bin), Some(ref fp)) = (avifenc_bin, avifenc_fp.as_ref()) {
                    let avif_fp = format!("v1|avif|w={w}|h={h}|q={quality}|eng=avifenc:{fp}");
                    let avif_res = cached_or_encode(cache, stats, &source_bytes, &avif_fp, || {
                        let frame = get_or_resize(&decoded, &mut resized, w, h)?;
                        let png_in = match cached_png_for_tools {
                            Some(ref bytes) => bytes.clone(),
                            None => {
                                let encoded = encode_png(frame)?;
                                cached_png_for_tools = Some(encoded.clone());
                                encoded
                            }
                        };
                        encode_avif_via_avifenc(bin, &png_in, quality)
                            .ok_or_else(|| "avifenc failed to emit AVIF".to_owned())
                    });
                    if let Ok(avif_bytes) = avif_res
                        && avif_bytes.len() < orig_bytes.len()
                    {
                        variants.push(write_variant_file(
                            out_dir,
                            assets_subdir,
                            &stem,
                            w,
                            h,
                            "avif",
                            "image/avif",
                            &avif_bytes,
                        )?);
                    }
                } else if !avif_missing_warned {
                    avif_missing_warned = true;
                    warnings.push(
                        "avifenc not found on PATH; skipping build-time AVIF variants (original format emitted)"
                            .to_owned(),
                    );
                }
            }
        }

        variants.sort_by(|a, b| a.width.cmp(&b.width).then_with(|| a.mime.cmp(&b.mime)));
        records.insert(
            logical,
            ResponsiveImageRecord {
                intrinsic_width: decoded.width,
                intrinsic_height: decoded.height,
                original_mime: src_fmt.mime().to_owned(),
                fallback_path,
                variants,
            },
        );
    }

    Ok(records)
}

fn get_or_resize<'a>(
    decoded: &RgbaFrame,
    slot: &'a mut Option<RgbaFrame>,
    w: u32,
    h: u32,
) -> Result<&'a RgbaFrame, String> {
    if slot.is_none() {
        *slot = Some(resize_box_average(decoded, w, h)?);
    }
    slot.as_ref()
        .ok_or_else(|| "internal resize slot empty".to_owned())
}

fn cached_or_encode(
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
    source_bytes: &[u8],
    fingerprint: &str,
    encode: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    if let Some(c) = cache {
        let key = step_cache_key("img", source_bytes, fingerprint);
        if let Some(hit) = c.get("img", &key) {
            stats.image_hits += 1;
            return Ok(hit);
        }
        stats.image_misses += 1;
        let fresh = encode()?;
        let _ = c.put("img", &key, &fresh);
        return Ok(fresh);
    }
    encode()
}

#[allow(clippy::too_many_arguments)]
fn write_variant_file(
    out_dir: &Path,
    assets_subdir: &str,
    stem: &str,
    width: u32,
    height: u32,
    ext: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<ImageVariantRecord, PackError> {
    let hash = content_hash_12(bytes);
    let filename = hashed_filename(&format!("{stem}-{width}w"), &hash, ext);
    let rel_path = join_rel(assets_subdir, &filename);
    let out_path = out_dir.join(&rel_path);
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            PackError::Message(format!("failed to create '{}': {e}", parent.display()))
        })?;
    }
    crate::cache::write_if_changed(&out_path, bytes)
        .map_err(|e| PackError::Message(format!("failed to write '{}': {e}", out_path.display())))?;
    Ok(ImageVariantRecord {
        path: rel_path,
        hash,
        width,
        height,
        mime: mime.to_owned(),
        raw_bytes: bytes.len() as u64,
    })
}

fn sanitize_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "image".to_owned()
    } else {
        trimmed.to_owned()
    }
}
