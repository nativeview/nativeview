//! Packs source font files into web delivery records.

use std::path::PathBuf;

use nativeview_web_delivery::font::{
    DEFAULT_FONT_STYLE, DEFAULT_FONT_WEIGHT, FontAssetRecord, FontDelivery, FontDisplay,
    font_format_for_ext,
};
use nativeview_web_delivery::manifest::AssetRecord;

/// Input specification for a web font face packed by [`crate::pack_web_bundle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontAssetSpec {
    /// CSS `font-family` name (e.g. `"Geist"`).
    pub family: String,
    /// Source font file on disk (e.g. `fonts/geist.woff2`).
    pub source_path: PathBuf,
    /// CSS `font-weight` descriptor (e.g. `"400"`, `"100 900"`).
    pub weight: String,
    /// CSS `font-style` descriptor (e.g. `"normal"`, `"italic"`).
    pub style: String,
    /// Whether this font is critical for first paint.
    pub critical: bool,
    /// Optional explicit `font-display` override (`None` -> `block` when inlined, `optional` when external).
    pub display: Option<FontDisplay>,
    /// Optional CSS `unicode-range` descriptor (e.g. `"U+0000-00FF"`).
    pub unicode_range: Option<String>,
}

impl FontAssetSpec {
    /// Convenience constructor for a critical font face with default weight `"400"` and style `"normal"`.
    pub fn critical(family: impl Into<String>, source_path: PathBuf) -> Self {
        Self {
            family: family.into(),
            source_path,
            weight: DEFAULT_FONT_WEIGHT.to_owned(),
            style: DEFAULT_FONT_STYLE.to_owned(),
            critical: true,
            display: None,
            unicode_range: None,
        }
    }

    /// Convenience constructor for a non-critical font face with default weight `"400"` and style `"normal"`.
    pub fn secondary(family: impl Into<String>, source_path: PathBuf) -> Self {
        Self {
            family: family.into(),
            source_path,
            weight: DEFAULT_FONT_WEIGHT.to_owned(),
            style: DEFAULT_FONT_STYLE.to_owned(),
            critical: false,
            display: None,
            unicode_range: None,
        }
    }
}

/// Packs declared web fonts: critical `.woff2` fonts at or below `inline_font_max_bytes` are
/// base64-inlined into `<style data-nv-fonts>` (`font-display: block` by default, zero preload);
/// larger or non-critical fonts are emitted as content-hashed immutable external files.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_font_assets(
    fonts: &[FontAssetSpec],
    out_dir: &std::path::Path,
    assets_subdir: &str,
    inline_font_max_bytes: usize,
    precompress: bool,
    emit_sri: bool,
    cache: Option<&crate::cache::BuildCache>,
    stats: &mut crate::cache::CacheStats,
) -> Result<Vec<FontAssetRecord>, String> {
    use base64::Engine as _;

    use crate::compress::{
        content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars_cached,
    };

    let mut records = Vec::with_capacity(fonts.len());
    for spec in fonts {
        let bytes = std::fs::read(&spec.source_path).map_err(|e| {
            format!(
                "failed to read font asset {}: {e}",
                spec.source_path.display()
            )
        })?;
        let stem = spec
            .source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("font");
        let ext = spec
            .source_path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let fmt = font_format_for_ext(ext);
        let weight = if spec.weight.trim().is_empty() {
            DEFAULT_FONT_WEIGHT.to_owned()
        } else {
            spec.weight.trim().to_owned()
        };
        let style = if spec.style.trim().is_empty() {
            DEFAULT_FONT_STYLE.to_owned()
        } else {
            spec.style.trim().to_owned()
        };

        let (delivery, display) =
            if spec.critical && fmt.inline_eligible && bytes.len() <= inline_font_max_bytes {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let data_uri = format!("data:{};base64,{b64}", fmt.mime);
                (
                    FontDelivery::Inlined {
                        data_uri,
                        raw_bytes: bytes.len() as u64,
                    },
                    spec.display.unwrap_or(FontDisplay::Block),
                )
            } else {
                let hash = content_hash_12(&bytes);
                let hashed_name = hashed_filename(stem, &hash, ext);
                let rel_path = if assets_subdir.is_empty() {
                    hashed_name
                } else {
                    format!("{assets_subdir}/{hashed_name}")
                };
                let out_path = out_dir.join(&rel_path);
                let sizes = write_asset_with_sidecars_cached(
                    &out_path,
                    &bytes,
                    precompress && !fmt.already_compressed,
                    cache,
                    stats,
                )
                .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
                let integrity = emit_sri.then(|| sri_sha384(&bytes));
                (
                    FontDelivery::External {
                        asset: AssetRecord {
                            path: rel_path,
                            hash,
                            raw_bytes: sizes.raw_bytes,
                            gz_bytes: sizes.gz_bytes,
                            br_bytes: sizes.br_bytes,
                            integrity,
                        },
                    },
                    spec.display.unwrap_or(FontDisplay::Optional),
                )
            };

        records.push(FontAssetRecord {
            family: spec.family.trim().to_owned(),
            weight,
            style,
            critical: spec.critical,
            display,
            unicode_range: spec
                .unicode_range
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            mime: fmt.mime.to_owned(),
            format: fmt.css_format.to_owned(),
            delivery,
        });
    }
    Ok(records)
}
