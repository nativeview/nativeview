//! Backend-agnostic canonical `AssetManifest` (`assets.manifest.json`, schema v1), HTML
//! preload/script tag generation, brotli size-budget validation, and size table formatting.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use serde::{Deserialize, Serialize};

use crate::font::{
    FontAssetRecord, FontDelivery, FontPreload, format_font_style_tag, is_safe_link_mime,
    render_font_face_css,
};

#[path = "images.rs"]
mod images;

pub use self::images::{ImageVariantRecord, ResponsiveImageRecord};

/// Current schema version of [`AssetManifest`] (`assets.manifest.json`).
pub const ASSET_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Canonical manifest filename written at the root of the packed output directory.
pub const ASSET_MANIFEST_FILENAME: &str = "assets.manifest.json";

/// Metadata for a single content-hashed output asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRecord {
    /// Relative slash-separated path from the output root (e.g. `"assets/app.a1b2c3d4e5f6.js"`).
    pub path: String,
    /// 12-hex `xxh64` content hash of the raw asset bytes.
    pub hash: String,
    /// Uncompressed size in bytes.
    pub raw_bytes: u64,
    /// Precompressed gzip (level 9) size in bytes, when `.gz` sidecar was emitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gz_bytes: Option<u64>,
    /// Precompressed brotli (quality 11) size in bytes, when `.br` sidecar was emitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub br_bytes: Option<u64>,
    /// Optional Subresource Integrity digest (`sha384-...`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
}

/// Precompressed RFC 9842 Compression Dictionary (`.dcb`) delta targeting a prior `.wasm` build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryRecord {
    /// Lowercase hex SHA-256 digest of the prior `.wasm` dictionary binary (64 hex chars).
    pub dict_sha256: String,
    /// Relative slash-separated path from the output root to the `.dcb` delta file
    /// (e.g. `"assets/app.<new_hash>.<dict12>.dcb"`).
    pub dcb_path: String,
    /// Byte length of the `.dcb` delta file.
    pub dcb_bytes: u64,
}

/// Zero-WASM JS fallback assets (`rustc-codegen-js` runtime shim + compiled app fallback script
/// or ESM primary + optional lazy split chunks) loaded exclusively when `WebAssembly` is
/// unavailable (e.g. Safari Lockdown Mode).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsFallbackAssets {
    /// Content-hashed runtime shim (`assets/shim.<12hex>.js`).
    pub shim: AssetRecord,
    /// Content-hashed compiled app fallback script or primary ES module
    /// (`assets/<stem>.fallback.<12hex>.js`).
    pub app: AssetRecord,
    /// Optional content-hashed shared ES module chunk (`assets/shared.<12hex>.js`) holding items
    /// shared across `>= 2` lazy JS split chunks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<AssetRecord>,
    /// Lazy split JS ES module chunks keyed by `chunk_id` (`assets/chunk_<id>.<12hex>.js`),
    /// loaded on demand via `document.__nvHost.loadChunk(chunkId)`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chunks: BTreeMap<String, AssetRecord>,
}

impl JsFallbackAssets {
    /// Returns `true` when this fallback uses ES modules (dynamic ESM split with `shared` or
    /// lazy `chunks`).
    #[must_use]
    pub fn is_esm_split(&self) -> bool {
        !self.chunks.is_empty() || self.shared.is_some()
    }

    /// Iterates over every asset record in this fallback (`shim`, `app`, optional `shared`, and
    /// all lazy `chunks`).
    pub fn all_records(&self) -> impl Iterator<Item = &AssetRecord> {
        [Some(&self.shim), Some(&self.app), self.shared.as_ref()]
            .into_iter()
            .flatten()
            .chain(self.chunks.values())
    }
}

/// Canonical web bundle asset manifest (`assets.manifest.json`, schema v1).
///
/// Designed to be backend-agnostic across `wasm-bindgen` single-entry builds, multi-chunk ESM
/// splits, and zero-WASM JS fallback outputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetManifest {
    pub schema_version: u32,
    /// Primary ES module entry point.
    pub entry: AssetRecord,
    /// Additional JS chunks or secondary entries (preloaded alongside `entry`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chunks: Vec<AssetRecord>,
    /// Optional optimized `.wasm` binary associated with the bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm: Option<AssetRecord>,
    /// Lazy split `.wasm` chunks keyed by `chunk_id` (loaded on demand, never eagerly preloaded).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wasm_chunks: BTreeMap<String, AssetRecord>,
    /// Optional zero-WASM JS fallback bundle (`shim` + compiled `app`), excluded from
    /// `code_records()` and `head_preload_entries()` so WASM browsers never preload or budget it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub js_fallback: Option<JsFallbackAssets>,
    /// Extra content-hashed static assets keyed by logical source path (e.g. `"styles/app.css"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assets: BTreeMap<String, AssetRecord>,
    /// Precompressed RFC 9842 `.dcb` deltas generated against recent prior `.wasm` binaries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dictionaries: Vec<DictionaryRecord>,
    /// First-class web font faces (inlined critical `.woff2` data URIs or content-hashed external files).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<FontAssetRecord>,
    /// Build-time responsive image variants keyed by logical source path (e.g. `"images/hero.png"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, ResponsiveImageRecord>,
}

/// Returned when a bundle's brotli-compressed JS + WASM size exceeds a configured budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetExceeded {
    pub actual_br_bytes: u64,
    pub budget_br_bytes: u64,
}

impl fmt::Display for BudgetExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "brotli bundle size {} bytes exceeds budget {} bytes (+{} bytes)",
            self.actual_br_bytes,
            self.budget_br_bytes,
            self.actual_br_bytes.saturating_sub(self.budget_br_bytes),
        )
    }
}

impl std::error::Error for BudgetExceeded {}

impl AssetManifest {
    /// Current-schema manifest with only `entry` set and every optional section empty.
    ///
    /// Callers that fill a subset of sections use struct-update syntax
    /// (`AssetManifest { wasm: Some(w), ..AssetManifest::new(entry) }`), so adding a section
    /// never breaks them.
    pub fn new(entry: AssetRecord) -> Self {
        Self {
            schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
            entry,
            chunks: Vec::new(),
            wasm: None,
            wasm_chunks: BTreeMap::new(),
            js_fallback: None,
            assets: BTreeMap::new(),
            dictionaries: Vec::new(),
            fonts: Vec::new(),
            images: BTreeMap::new(),
        }
    }

    /// Returns `true` when both a `.wasm` binary and a zero-WASM JS fallback are present (dual
    /// mode: WASM in normal browsers, zero-WASM JS in Lockdown / `--jitless` browsers).
    #[must_use]
    pub fn is_dual_engine(&self) -> bool {
        self.wasm.is_some() && self.js_fallback.is_some()
    }

    /// Iterates over every code asset in the bundle (`entry`, `chunks`, and optional `wasm`).
    pub fn code_records(&self) -> impl Iterator<Item = (&'static str, &AssetRecord)> {
        std::iter::once(("entry", &self.entry))
            .chain(self.chunks.iter().map(|c| ("chunk", c)))
            .chain(self.wasm.iter().map(|w| ("wasm", w)))
    }

    /// Every asset record of the manifest: code, lazy WASM and JS chunks, the JS fallback, static
    /// assets with source maps, and external fonts.
    pub fn asset_records(&self) -> impl Iterator<Item = &AssetRecord> {
        self.code_records()
            .map(|(_, record)| record)
            .chain(self.wasm_chunks.values())
            .chain(self.js_fallback.iter().flat_map(JsFallbackAssets::all_records))
            .chain(self.assets.values())
            .chain(self.external_font_assets())
    }

    /// Path of every file that the manifest names, relative to the output root. A path repeats when
    /// two entries have the same content. `.br` and `.gz` files are not listed: they belong to
    /// records with [`AssetRecord::br_bytes`] and [`AssetRecord::gz_bytes`].
    pub fn file_paths(&self) -> impl Iterator<Item = &str> {
        let deltas = self.dictionaries.iter().map(|delta| delta.dcb_path.as_str());
        let images = self.images.values().flat_map(|image| {
            let variants = image.variants.iter().map(|variant| variant.path.as_str());
            variants.chain([image.fallback_path.as_str()])
        });
        self.asset_records().map(|record| record.path.as_str()).chain(deltas).chain(images)
    }

    /// Total uncompressed bytes across `entry`, `chunks`, and optional `wasm`.
    pub fn total_code_raw_bytes(&self) -> u64 {
        self.code_records().map(|(_, r)| r.raw_bytes).sum()
    }

    /// Total gzip bytes across `entry`, `chunks`, and optional `wasm` (if all have `.gz` sizes).
    pub fn total_code_gz_bytes(&self) -> Option<u64> {
        self.code_records().try_fold(0u64, |acc, (_, r)| Some(acc + r.gz_bytes?))
    }

    /// Total brotli bytes across `entry`, `chunks`, and optional `wasm` (if all have `.br` sizes).
    pub fn total_code_br_bytes(&self) -> Option<u64> {
        self.code_records().try_fold(0u64, |acc, (_, r)| Some(acc + r.br_bytes?))
    }

    /// Validates that the combined JS + WASM brotli size fits within `budget_bytes`.
    ///
    /// Returns `Ok(actual_br_bytes)` on pass. Falls back to `total_code_raw_bytes()` only if
    /// precompression was disabled.
    pub fn check_brotli_budget(&self, budget_bytes: u64) -> Result<u64, BudgetExceeded> {
        let actual = self
            .total_code_br_bytes()
            .unwrap_or_else(|| self.total_code_raw_bytes());
        if actual > budget_bytes {
            Err(BudgetExceeded {
                actual_br_bytes: actual,
                budget_br_bytes: budget_bytes,
            })
        } else {
            Ok(actual)
        }
    }

    /// Generates `<link rel="modulepreload">` tags for `entry` + `chunks` and
    /// `<link rel="preload" as="fetch" crossorigin>` for `wasm` (when present).
    ///
    /// `base_prefix` controls URL formatting:
    /// - `""` or `"/"` -> `"/assets/..."`
    /// - `"/nv"` -> `"/nv/assets/..."`
    /// - `"."` or `"./"` -> `"./assets/..."`
    pub fn head_preload_tags(&self, base_prefix: &str) -> String {
        self.head_preload_entries(base_prefix, true)
            .into_iter()
            .map(|(_, _, tag)| tag)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Returns `(raw_href, escaped_href, link_tag_html)` tuples for preload links in order.
    /// When `include_non_critical` is `false`, secondary chunks and external fonts are omitted.
    ///
    /// In dual-engine mode (`wasm` + `js_fallback`), static `<link rel="preload">` tags for
    /// `.wasm` and WASM-only entry chunks are omitted so Lockdown Mode (`--jitless`) browsers
    /// never fetch `.wasm` via the HTML preload scanner; [`crate::boot_plan::WebBootPlan`] gates
    /// them behind a runtime `typeof WebAssembly === "object"` check instead.
    pub(crate) fn head_preload_entries(
        &self,
        base_prefix: &str,
        include_non_critical: bool,
    ) -> Vec<(String, String, String)> {
        let mut entries = Vec::with_capacity(
            1 + self.chunks.len() + usize::from(self.wasm.is_some()) + self.fonts.len(),
        );
        entries.push(format_modulepreload(base_prefix, &self.entry));
        if !self.is_dual_engine() {
            if include_non_critical {
                for chunk in &self.chunks {
                    entries.push(format_modulepreload(base_prefix, chunk));
                }
            }
            if let Some(wasm) = &self.wasm {
                entries.push(format_wasm_preload(base_prefix, wasm));
            }
        }
        if include_non_critical {
            for preload in self.font_preloads(base_prefix) {
                let escaped = escape_attr(&preload.href);
                let tag = preload.to_link_tag();
                entries.push((preload.href, escaped, tag));
            }
        }
        entries
    }

    /// Returns high-priority preload descriptors for every critical external font in `self.fonts`.
    ///
    /// Inlined fonts and non-critical external fonts are intentionally excluded.
    pub fn font_preloads(&self, base_prefix: &str) -> Vec<FontPreload> {
        self.fonts
            .iter()
            .filter(|f| f.needs_critical_preload())
            .filter_map(|f| {
                let asset = f.external_asset()?;
                Some(FontPreload {
                    href: resolve_asset_url(base_prefix, &asset.path),
                    mime: f.mime.clone(),
                })
            })
            .collect()
    }

    /// Iterates over every external content-hashed font [`AssetRecord`] in `self.fonts`.
    pub fn external_font_assets(&self) -> impl Iterator<Item = &AssetRecord> {
        self.fonts.iter().filter_map(FontAssetRecord::external_asset)
    }

    /// Renders compact `@font-face` CSS rules for every font in `self.fonts` under `base_prefix`,
    /// or `None` when `self.fonts` is empty.
    #[must_use]
    pub fn font_face_css(&self, base_prefix: &str) -> Option<String> {
        render_font_face_css(&self.fonts, base_prefix)
    }

    /// Renders `<style data-nv-fonts>...</style>` (with optional CSP `nonce`) for all fonts in
    /// `self.fonts`, or `None` when `self.fonts` is empty.
    #[must_use]
    pub fn font_style_tag(&self, base_prefix: &str, style_nonce: Option<&str>) -> Option<String> {
        let css = self.font_face_css(base_prefix)?;
        Some(format_font_style_tag(&css, style_nonce))
    }

    /// Generates `<script type="module" src="..."></script>` for `entry`.
    pub fn entry_script_tag(&self, base_prefix: &str) -> String {
        let href = resolve_asset_url(base_prefix, &self.entry.path);
        match &self.entry.integrity {
            Some(sri) => format!(
                "<script type=\"module\" src=\"{}\" integrity=\"{}\" crossorigin=\"anonymous\"></script>",
                escape_attr(&href),
                escape_attr(sri),
            ),
            None => format!("<script type=\"module\" src=\"{}\"></script>", escape_attr(&href)),
        }
    }

    /// Resolves the public URL of `self.entry.path` under `base_prefix`.
    pub fn entry_url(&self, base_prefix: &str) -> String {
        resolve_asset_url(base_prefix, &self.entry.path)
    }

    /// Resolves the public URL of `self.wasm.path` under `base_prefix`, if present.
    pub fn wasm_url(&self, base_prefix: &str) -> Option<String> {
        self.wasm
            .as_ref()
            .map(|w| resolve_asset_url(base_prefix, &w.path))
    }

    /// Formats an RFC 8288 `Link` header suitable for HTTP `103 Early Hints` and HTML responses:
    ///
    /// `</assets/app.<h>.js>; rel=modulepreload; crossorigin, </assets/app.<h>.wasm>; rel=preload; as=fetch; crossorigin`
    ///
    /// Rejects any entry whose resolved URI contains ASCII control characters (`< 0x20` / `0x7f`)
    /// and percent-encodes `<`, `>`, and spaces inside RFC 8288 `<target-URI>`.
    pub fn early_hints_link_header(&self, base_path: &str) -> String {
        self.early_hints_link_header_filtered(base_path, true)
    }

    pub(crate) fn early_hints_link_header_filtered(
        &self,
        base_path: &str,
        include_non_critical: bool,
    ) -> String {
        let mut entries = Vec::with_capacity(1 + self.chunks.len() + usize::from(self.wasm.is_some()));
        if let Some(uri) = format_link_target_uri(base_path, &self.entry.path) {
            entries.push(format!("<{uri}>; rel=modulepreload; crossorigin"));
        }
        if !self.is_dual_engine() {
            if include_non_critical {
                for chunk in &self.chunks {
                    if let Some(uri) = format_link_target_uri(base_path, &chunk.path) {
                        entries.push(format!("<{uri}>; rel=modulepreload; crossorigin"));
                    }
                }
            }
            if let Some(wasm) = &self.wasm
                && let Some(uri) = format_link_target_uri(base_path, &wasm.path)
            {
                entries.push(format!("<{uri}>; rel=preload; as=fetch; crossorigin"));
            }
        }
        if include_non_critical {
            for font in self.fonts.iter().filter(|f| f.needs_critical_preload()) {
                if let Some(asset) = font.external_asset()
                    && is_safe_link_mime(&font.mime)
                    && let Some(uri) = format_link_target_uri(base_path, &asset.path)
                {
                    entries.push(format!(
                        "<{uri}>; rel=preload; as=font; type={}; crossorigin; fetchpriority=high",
                        font.mime
                    ));
                }
            }
        }
        entries.join(", ")
    }

    /// Returns the RFC 9842 `Use-As-Dictionary` `match` URLPattern for this bundle's `.wasm`
    /// binary (e.g. `"/assets/app.*.wasm"`), or `None` when the bundle has no `.wasm`.
    ///
    /// Always normalizes `base_path` to a root-relative path starting with `/`.
    pub fn wasm_dictionary_match_pattern(&self, base_path: &str) -> Option<String> {
        let wasm = self.wasm.as_ref()?;
        let rel = wasm.path.trim_start_matches('/');
        let (dir, filename) = match rel.rsplit_once('/') {
            Some((d, f)) => (d, f),
            None => ("", rel),
        };
        let without_ext = filename.strip_suffix(".wasm").unwrap_or(filename);
        let stem = without_ext
            .strip_suffix(&format!(".{}", wasm.hash))
            .unwrap_or(without_ext);
        let pattern_rel = if dir.is_empty() {
            format!("{stem}.*.wasm")
        } else {
            format!("{dir}/{stem}.*.wasm")
        };
        Some(resolve_root_asset_url(base_path, &pattern_rel))
    }

    /// Returns the RFC 9842 `Use-As-Dictionary` header value for this bundle's `.wasm` asset:
    /// `match="/assets/<stem>.*.wasm", id="<hash>"`.
    ///
    /// Escapes `\` and `"` per RFC 8941 §3.3.3 and returns `None` if `pattern` or `hash`
    /// contains ASCII control characters (`< 0x20` / `0x7f`).
    pub fn use_as_dictionary_header(&self, base_path: &str) -> Option<String> {
        let wasm = self.wasm.as_ref()?;
        let pattern = self.wasm_dictionary_match_pattern(base_path)?;
        let escaped_pattern = escape_rfc8941_string(&pattern)?;
        let escaped_id = escape_rfc8941_string(&wasm.hash)?;
        Some(format!("match=\"{escaped_pattern}\", id=\"{escaped_id}\""))
    }

    /// Looks up a precompressed `.dcb` dictionary record by lowercase/case-insensitive SHA-256 hex.
    pub fn find_dictionary(&self, dict_sha256: &str) -> Option<&DictionaryRecord> {
        self.dictionaries
            .iter()
            .find(|d| d.dict_sha256.eq_ignore_ascii_case(dict_sha256))
    }

    /// Formats a factual multi-column size summary table (raw / gzip / brotli + optional budget).
    pub fn format_size_table(&self, budget_bytes: Option<u64>) -> String {
        let mut rows: Vec<(String, &AssetRecord)> = Vec::new();
        rows.push((self.entry.path.clone(), &self.entry));
        for chunk in &self.chunks {
            rows.push((chunk.path.clone(), chunk));
        }
        if let Some(wasm) = &self.wasm {
            rows.push((wasm.path.clone(), wasm));
        }
        for record in self.wasm_chunks.values() {
            rows.push((record.path.clone(), record));
        }
        if let Some(fb) = &self.js_fallback {
            rows.push((fb.shim.path.clone(), &fb.shim));
            rows.push((fb.app.path.clone(), &fb.app));
            if let Some(shared) = &fb.shared {
                rows.push((shared.path.clone(), shared));
            }
            for chunk in fb.chunks.values() {
                rows.push((chunk.path.clone(), chunk));
            }
        }
        for record in self.assets.values() {
            rows.push((record.path.clone(), record));
        }
        let mut inlined_font_rows: Vec<(String, u64)> = Vec::new();
        for font in &self.fonts {
            match &font.delivery {
                FontDelivery::External { asset } => rows.push((asset.path.clone(), asset)),
                FontDelivery::Inlined { raw_bytes, .. } => {
                    inlined_font_rows.push((format!("inline:font({})", font.family), *raw_bytes));
                }
            }
        }
        let mut image_rows: Vec<(String, u64)> = Vec::new();
        for img in self.images.values() {
            for v in &img.variants {
                image_rows.push((v.path.clone(), v.raw_bytes));
            }
        }

        let name_width = rows
            .iter()
            .map(|(p, _)| p.len())
            .chain(inlined_font_rows.iter().map(|(label, _)| label.len()))
            .chain(image_rows.iter().map(|(path, _)| path.len()))
            .max()
            .unwrap_or(12)
            .max("Asset".len());

        let mut out = String::new();
        let _ = writeln!(
            out,
            "{:<width$}  {:>10}  {:>10}  {:>10}",
            "Asset",
            "Raw",
            "Gzip",
            "Brotli",
            width = name_width,
        );
        for (path, rec) in &rows {
            let _ = writeln!(
                out,
                "{:<width$}  {:>10}  {:>10}  {:>10}",
                path,
                fmt_bytes(rec.raw_bytes),
                rec.gz_bytes.map(fmt_bytes).unwrap_or_else(|| "-".to_owned()),
                rec.br_bytes.map(fmt_bytes).unwrap_or_else(|| "-".to_owned()),
                width = name_width,
            );
        }
        for (label, raw_bytes) in &inlined_font_rows {
            let _ = writeln!(
                out,
                "{:<width$}  {:>10}  {:>10}  {:>10}",
                label,
                fmt_bytes(*raw_bytes),
                "-",
                "-",
                width = name_width,
            );
        }
        for (path, raw_bytes) in &image_rows {
            let _ = writeln!(
                out,
                "{:<width$}  {:>10}  {:>10}  {:>10}",
                path,
                fmt_bytes(*raw_bytes),
                "-",
                "-",
                width = name_width,
            );
        }
        let total_raw = self.total_code_raw_bytes();
        let total_gz = self.total_code_gz_bytes();
        let total_br = self.total_code_br_bytes();
        let _ = writeln!(
            out,
            "{:<width$}  {:>10}  {:>10}  {:>10}",
            "Total (JS+WASM)",
            fmt_bytes(total_raw),
            total_gz.map(fmt_bytes).unwrap_or_else(|| "-".to_owned()),
            total_br.map(fmt_bytes).unwrap_or_else(|| "-".to_owned()),
            width = name_width,
        );
        if let Some(budget) = budget_bytes {
            let actual = total_br.unwrap_or(total_raw);
            let status = if actual <= budget { "PASS" } else { "OVER BUDGET" };
            let _ = writeln!(
                out,
                "Brotli budget: {} / {} [{}]",
                fmt_bytes(actual),
                fmt_bytes(budget),
                status,
            );
        }
        out
    }
}

#[path = "url.rs"]
mod url_helpers;

pub(crate) use self::url_helpers::{
    escape_attr, escape_rfc8941_string, fmt_bytes, format_link_target_uri, format_modulepreload,
    format_modulepreload_tag, format_wasm_preload, format_wasm_preload_tag,
};
pub use self::url_helpers::{
    contains_header_control_chars, is_safe_srcset_url, normalize_root_base_path,
    resolve_asset_url, resolve_root_asset_url, validate_same_origin_web_path,
};

#[cfg(test)]
mod tests;
