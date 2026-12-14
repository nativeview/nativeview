//! First-class web font asset metadata, CSS `@font-face` rendering, and preload descriptors.
//!
//! Available under the lightweight `manifest` feature so `nativeview-web-pack`, `nativeview-ssr`,
//! and `nativeview-cli` share a single source of truth without pulling in `oxc` or compression.

use std::fmt::{self, Write as _};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::manifest::{AssetRecord, contains_header_control_chars, escape_attr, resolve_asset_url};

/// Default maximum raw size (32 KiB) for inlining critical `.woff2` fonts directly into
/// `<style data-nv-fonts>` as `data:font/woff2;base64,...`.
pub const DEFAULT_INLINE_FONT_MAX_BYTES: usize = 32 * 1024;

/// Default CSS `font-weight` descriptor when omitted.
pub const DEFAULT_FONT_WEIGHT: &str = "400";

/// Default CSS `font-style` descriptor when omitted.
pub const DEFAULT_FONT_STYLE: &str = "normal";

/// CSS `font-display` strategy for an emitted `@font-face` rule.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontDisplay {
    Auto,
    Block,
    Swap,
    Fallback,
    #[default]
    Optional,
}

impl FontDisplay {
    /// Parses a CSS `font-display` keyword (`auto`, `block`, `swap`, `fallback`, `optional`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("block") {
            Ok(Self::Block)
        } else if trimmed.eq_ignore_ascii_case("swap") {
            Ok(Self::Swap)
        } else if trimmed.eq_ignore_ascii_case("fallback") {
            Ok(Self::Fallback)
        } else if trimmed.eq_ignore_ascii_case("optional") {
            Ok(Self::Optional)
        } else {
            Err(format!(
                "invalid font-display '{trimmed}' (expected one of: auto, block, swap, fallback, optional)"
            ))
        }
    }

    /// Canonical lowercase CSS keyword.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Block => "block",
            Self::Swap => "swap",
            Self::Fallback => "fallback",
            Self::Optional => "optional",
        }
    }
}

impl fmt::Display for FontDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Resolved web font container format metadata derived from file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontFormatInfo {
    /// MIME type for `<link rel="preload" type="...">` and `data:` URIs.
    pub mime: &'static str,
    /// CSS `@font-face` `format("...")` identifier.
    pub css_format: &'static str,
    /// Whether this format is already internally compressed (e.g. `.woff2`, `.woff`) so `.br`/`.gz`
    /// sidecars should be skipped.
    pub already_compressed: bool,
    /// Whether small critical fonts of this format are eligible for `data:` URI inlining.
    pub inline_eligible: bool,
}

/// Resolves MIME type and CSS format metadata from a font file extension (case-insensitive).
#[must_use]
pub fn font_format_for_ext(ext: &str) -> FontFormatInfo {
    let clean = ext.trim().trim_start_matches('.');
    if clean.eq_ignore_ascii_case("woff2") {
        FontFormatInfo {
            mime: "font/woff2",
            css_format: "woff2",
            already_compressed: true,
            inline_eligible: true,
        }
    } else if clean.eq_ignore_ascii_case("woff") {
        FontFormatInfo {
            mime: "font/woff",
            css_format: "woff",
            already_compressed: true,
            inline_eligible: false,
        }
    } else if clean.eq_ignore_ascii_case("ttf") {
        FontFormatInfo {
            mime: "font/ttf",
            css_format: "truetype",
            already_compressed: false,
            inline_eligible: false,
        }
    } else if clean.eq_ignore_ascii_case("otf") {
        FontFormatInfo {
            mime: "font/otf",
            css_format: "opentype",
            already_compressed: false,
            inline_eligible: false,
        }
    } else {
        FontFormatInfo {
            mime: "application/octet-stream",
            css_format: "woff2",
            already_compressed: false,
            inline_eligible: false,
        }
    }
}

/// Delivery mode for a packed font entry in [`crate::manifest::AssetManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum FontDelivery {
    /// Small critical `.woff2` font base64-inlined directly into `<style data-nv-fonts>`.
    Inlined {
        /// Complete `data:font/woff2;base64,...` URI.
        data_uri: String,
        /// Original raw font size in bytes before base64 encoding.
        raw_bytes: u64,
    },
    /// Content-hashed external font file emitted under `<assets_subdir>/<stem>.<hash>.<ext>`.
    External {
        /// Hashed asset metadata.
        asset: AssetRecord,
    },
}

fn default_font_weight() -> String {
    DEFAULT_FONT_WEIGHT.to_owned()
}

fn default_font_style() -> String {
    DEFAULT_FONT_STYLE.to_owned()
}

/// Canonical manifest record for a packed web font face.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontAssetRecord {
    /// CSS `font-family` name (e.g. `"Geist"`).
    pub family: String,
    /// CSS `font-weight` descriptor (e.g. `"400"`, `"100 900"`).
    #[serde(default = "default_font_weight")]
    pub weight: String,
    /// CSS `font-style` descriptor (e.g. `"normal"`, `"italic"`).
    #[serde(default = "default_font_style")]
    pub style: String,
    /// Whether this font is critical for first paint.
    #[serde(default)]
    pub critical: bool,
    /// Effective CSS `font-display` value (`block` for inlined critical fonts, `optional` default
    /// for external fonts, unless explicitly overridden).
    #[serde(default)]
    pub display: FontDisplay,
    /// Optional CSS `unicode-range` descriptor (e.g. `"U+0000-00FF"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unicode_range: Option<String>,
    /// Font MIME type (e.g. `"font/woff2"`).
    pub mime: String,
    /// CSS `@font-face` `format(...)` token (e.g. `"woff2"`).
    pub format: String,
    /// Inlined data URI or content-hashed external asset record.
    pub delivery: FontDelivery,
}

impl FontAssetRecord {
    /// Returns the external [`AssetRecord`] if this font is delivered externally.
    #[must_use]
    pub fn external_asset(&self) -> Option<&AssetRecord> {
        match &self.delivery {
            FontDelivery::External { asset } => Some(asset),
            FontDelivery::Inlined { .. } => None,
        }
    }

    /// Returns `true` when this font is base64-inlined into `<style data-nv-fonts>`.
    #[must_use]
    pub fn is_inlined(&self) -> bool {
        matches!(self.delivery, FontDelivery::Inlined { .. })
    }

    /// Returns `true` when this font should emit a high-priority `<link rel="preload">` and HTTP
    /// `103 Early Hints` `Link:` entry (critical + external; inlined and non-critical fonts do not).
    #[must_use]
    pub fn needs_critical_preload(&self) -> bool {
        self.critical && matches!(self.delivery, FontDelivery::External { .. })
    }
}

/// Resolved external font preload descriptor shared by `web-pack` HTML injection and `nativeview-ssr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontPreload {
    /// Public URL of the content-hashed external font file.
    pub href: String,
    /// MIME type (e.g. `"font/woff2"`).
    pub mime: String,
}

impl FontPreload {
    /// Formats `<link rel="preload" href="..." as="font" type="..." crossorigin fetchpriority="high">`.
    #[must_use]
    pub fn to_link_tag(&self) -> String {
        let escaped_href = escape_attr(&self.href);
        let escaped_mime = escape_attr(&self.mime);
        format!(
            "<link rel=\"preload\" href=\"{escaped_href}\" as=\"font\" type=\"{escaped_mime}\" crossorigin fetchpriority=\"high\">"
        )
    }
}

/// Formats compact `@font-face` CSS rules for all `fonts` under `base_prefix`.
/// Returns `None` when `fonts` is empty.
#[must_use]
pub fn render_font_face_css(fonts: &[FontAssetRecord], base_prefix: &str) -> Option<String> {
    if fonts.is_empty() {
        return None;
    }
    let mut css = String::new();
    for font in fonts {
        let src_url = match &font.delivery {
            FontDelivery::Inlined { data_uri, .. } => data_uri.clone(),
            FontDelivery::External { asset } => resolve_asset_url(base_prefix, &asset.path),
        };
        let family = escape_css_string(&font.family);
        let style = sanitize_css_descriptor(&font.style, DEFAULT_FONT_STYLE);
        let weight = sanitize_css_descriptor(&font.weight, DEFAULT_FONT_WEIGHT);
        let display = font.display.as_str();
        let url = escape_css_string(&src_url);
        let format = escape_css_string(&font.format);
        let _ = write!(
            css,
            "@font-face{{font-family:\"{family}\";font-style:{style};font-weight:{weight};font-display:{display};src:url(\"{url}\") format(\"{format}\");"
        );
        if let Some(range) = font.unicode_range.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let clean_range = sanitize_css_descriptor(range, "");
            if !clean_range.is_empty() {
                let _ = write!(css, "unicode-range:{clean_range};");
            }
        }
        css.push('}');
    }
    Some(css)
}

/// Wraps rendered `@font-face` CSS inside `<style data-nv-fonts>` (with optional CSP `nonce`).
#[must_use]
pub fn format_font_style_tag(css: &str, style_nonce: Option<&str>) -> String {
    let safe_css = neutralize_style_close(css);
    match style_nonce.map(str::trim).filter(|s| !s.is_empty()) {
        Some(nonce) => format!(
            "<style nonce=\"{}\" data-nv-fonts>{safe_css}</style>",
            escape_attr(nonce)
        ),
        None => format!("<style data-nv-fonts>{safe_css}</style>"),
    }
}

/// Validates that a MIME type token is safe to place in an RFC 8288 `Link` header parameter.
#[must_use]
pub(crate) fn is_safe_link_mime(mime: &str) -> bool {
    !mime.is_empty()
        && !contains_header_control_chars(mime)
        && !mime.contains([';', ',', ' ', '"', '<', '>'])
}

fn escape_css_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\a "),
            '\r' => {}
            '<' => out.push_str("\\3c "),
            '>' => out.push_str("\\3e "),
            _ => out.push(ch),
        }
    }
    out
}

fn sanitize_css_descriptor(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    let clean: String = trimmed
        .chars()
        .filter(|&c| !matches!(c, ';' | '{' | '}' | '<' | '>' | '\r' | '\n' | '\0'))
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        fallback.to_owned()
    } else {
        clean.to_owned()
    }
}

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
#[cfg(feature = "bundle")]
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
            format!("failed to read font asset {}: {e}", spec.source_path.display())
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

        let (delivery, display) = if spec.critical
            && fmt.inline_eligible
            && bytes.len() <= inline_font_max_bytes
        {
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

fn neutralize_style_close(css: &str) -> String {
    // Prevent `</style` breakout inside HTML `<style>` elements (case-insensitive).
    let mut out = String::with_capacity(css.len());
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'/'
        {
            out.push_str("<\\/");
            i += 2;
        } else {
            let ch = css[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}
