//! Declarative `[web.images]` build-time responsive image resizing & format conversion section
//! of `nativeview.toml`.

use nativeview_web_pack::image_pipeline::{DEFAULT_IMAGE_QUALITY, DEFAULT_RESPONSIVE_IMAGE_WIDTHS};
use serde::Deserialize;

use crate::manifest::validate::validate_rel_asset_path;
use crate::manifest::ManifestError;

/// `[web.images]` build-time responsive image resizing & format conversion config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebImagesSection {
    /// Responsive widths to emit (never upscaling past intrinsic width).
    pub widths: Vec<u32>,
    /// Emit WebP variants (default `true`).
    pub emit_webp: bool,
    /// Emit AVIF variants when encoder/tool is available (default `true`).
    pub emit_avif: bool,
    /// Lossy quality (`1..=100`, default `82`).
    pub quality: u8,
    /// Declared relative source image paths to resize and register in `assets.manifest.json`.
    pub sources: Vec<String>,
}

impl Default for WebImagesSection {
    fn default() -> Self {
        Self {
            widths: DEFAULT_RESPONSIVE_IMAGE_WIDTHS.to_vec(),
            emit_webp: true,
            emit_avif: true,
            quality: DEFAULT_IMAGE_QUALITY,
            sources: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebImagesSection {
    widths: Option<Vec<u32>>,
    formats: Option<Vec<String>>,
    quality: Option<u8>,
    #[serde(default)]
    sources: Vec<String>,
}

pub(super) fn parse_web_images_section(
    raw: Option<RawWebImagesSection>,
) -> Result<Option<WebImagesSection>, ManifestError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let widths = match raw.widths {
        Some(list) => {
            if list.is_empty() {
                return Err(ManifestError::InvalidField {
                    field: "web.images.widths",
                    reason: "must contain at least one positive width".to_owned(),
                });
            }
            let mut clean = Vec::with_capacity(list.len());
            for w in list {
                if w == 0 || w > 16_384 {
                    return Err(ManifestError::InvalidField {
                        field: "web.images.widths",
                        reason: format!("width {w} out of range 1..=16384"),
                    });
                }
                clean.push(w);
            }
            clean.sort_unstable();
            clean.dedup();
            clean
        }
        None => DEFAULT_RESPONSIVE_IMAGE_WIDTHS.to_vec(),
    };
    let (emit_webp, emit_avif) = match raw.formats {
        Some(fmts) => {
            let mut webp = false;
            let mut avif = false;
            for f in fmts {
                let t = f.trim();
                if t.eq_ignore_ascii_case("webp") {
                    webp = true;
                } else if t.eq_ignore_ascii_case("avif") {
                    avif = true;
                } else {
                    return Err(ManifestError::InvalidField {
                        field: "web.images.formats",
                        reason: format!(
                            "unsupported image target format '{f}' (expected 'webp' or 'avif')"
                        ),
                    });
                }
            }
            (webp, avif)
        }
        None => (true, true),
    };
    let quality = raw.quality.unwrap_or(DEFAULT_IMAGE_QUALITY);
    if !(1..=100).contains(&quality) {
        return Err(ManifestError::InvalidField {
            field: "web.images.quality",
            reason: format!("quality {quality} out of range 1..=100"),
        });
    }
    let mut sources = Vec::with_capacity(raw.sources.len());
    for s in raw.sources {
        let clean = validate_rel_asset_path("web.images.sources", &s)?;
        if !sources.contains(&clean) {
            sources.push(clean);
        }
    }
    Ok(Some(WebImagesSection {
        widths,
        emit_webp,
        emit_avif,
        quality,
        sources,
    }))
}
