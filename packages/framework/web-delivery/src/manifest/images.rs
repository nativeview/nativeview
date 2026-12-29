//! Build-time responsive image variant metadata recorded in [`super::AssetManifest`].

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::{is_safe_srcset_url, resolve_asset_url};

/// Maximum serialized `srcset` length (`64 KiB`).
const MAX_SRCSET_BYTES: usize = 64 * 1024;

/// Single content-hashed responsive image variant emitted at build time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageVariantRecord {
    /// Relative slash-separated path from the output root (e.g. `"assets/hero-640w.a1b2c3d4e5f6.webp"`).
    pub path: String,
    /// 12-hex `xxh64` content hash of the emitted variant bytes.
    pub hash: String,
    /// Intrinsic pixel width of this variant.
    pub width: u32,
    /// Intrinsic pixel height of this variant.
    pub height: u32,
    /// Canonical MIME type (`"image/avif"`, `"image/webp"`, `"image/jpeg"`, `"image/png"`).
    pub mime: String,
    /// Encoded byte length of this variant.
    pub raw_bytes: u64,
}

/// Complete build-time responsive image set registered under [`super::AssetManifest::images`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponsiveImageRecord {
    /// Intrinsic pixel width of the original source image.
    pub intrinsic_width: u32,
    /// Intrinsic pixel height of the original source image.
    pub intrinsic_height: u32,
    /// Canonical MIME type of the original source image (`"image/png"`, `"image/jpeg"`, etc.).
    pub original_mime: String,
    /// Fallback variant path relative to the output root (largest original-format variant).
    pub fallback_path: String,
    /// Emitted width/format variants sorted ascending by `(width, mime)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<ImageVariantRecord>,
}

impl ResponsiveImageRecord {
    /// Returns deduplicated available widths sorted ascending.
    #[must_use]
    pub fn available_widths(&self) -> Vec<u32> {
        let mut widths: Vec<u32> = self.variants.iter().map(|v| v.width).filter(|&w| w > 0).collect();
        widths.sort_unstable();
        widths.dedup();
        widths
    }

    /// Formats a deduplicated HTML `srcset` string for `mime` under `base_prefix`.
    #[must_use]
    pub fn srcset_for_mime(&self, mime: &str, base_prefix: &str) -> String {
        let mut matching: Vec<&ImageVariantRecord> = self
            .variants
            .iter()
            .filter(|v| v.mime.eq_ignore_ascii_case(mime) && v.width > 0)
            .collect();
        matching.sort_by_key(|v| v.width);

        let mut out = String::new();
        let mut last_width: Option<u32> = None;
        let mut desc = String::new();
        for v in matching {
            if last_width == Some(v.width) {
                continue;
            }
            let raw_path = v.path.trim();
            if !is_safe_srcset_url(raw_path) {
                continue;
            }
            let resolved = resolve_asset_url(base_prefix, raw_path);
            if !is_safe_srcset_url(&resolved) {
                continue;
            }
            desc.clear();
            let _ = write!(desc, "{}w", v.width);
            let added = if out.is_empty() { 0 } else { 2 } + resolved.len() + 1 + desc.len();
            if out.len() + added > MAX_SRCSET_BYTES {
                break;
            }
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&resolved);
            out.push(' ');
            out.push_str(&desc);
            last_width = Some(v.width);
        }
        out
    }

    /// Selects the best variant for `requested_width` (snapping to the smallest available width
    /// `>= requested_width`, or clamping to the largest available width without upscaling) and
    /// `preferred_mimes` in preference order.
    #[must_use]
    pub fn select_variant(
        &self,
        requested_width: Option<u32>,
        preferred_mimes: &[&str],
    ) -> Option<&ImageVariantRecord> {
        let widths = self.available_widths();
        if widths.is_empty() {
            return None;
        }
        let target_width = match requested_width {
            Some(req) if req > 0 => widths
                .iter()
                .copied()
                .find(|&w| w >= req)
                .unwrap_or_else(|| widths[widths.len() - 1]),
            _ => widths[widths.len() - 1],
        };
        for &mime in preferred_mimes {
            if let Some(found) = self
                .variants
                .iter()
                .find(|v| v.width == target_width && v.mime.eq_ignore_ascii_case(mime))
            {
                return Some(found);
            }
        }
        self.variants.iter().find(|v| v.width == target_width)
    }
}
