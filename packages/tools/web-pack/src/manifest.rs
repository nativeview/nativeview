//! Backend-agnostic canonical `AssetManifest` (`assets.manifest.json`, schema v1), HTML
//! preload/script tag generation, brotli size-budget validation, and size table formatting.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use serde::{Deserialize, Serialize};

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

/// Canonical web bundle asset manifest (`assets.manifest.json`, schema v1).
///
/// Designed to be backend-agnostic across `wasm-bindgen` single-entry builds, multi-chunk ESM
/// splits, and future `mires` / JS-only outputs.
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
    /// Extra content-hashed static assets keyed by logical source path (e.g. `"styles/app.css"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assets: BTreeMap<String, AssetRecord>,
    /// Precompressed RFC 9842 `.dcb` deltas generated against recent prior `.wasm` binaries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dictionaries: Vec<DictionaryRecord>,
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
    /// Serializes the manifest as pretty-printed JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }

    /// Parses an [`AssetManifest`] from JSON text.
    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }

    /// Iterates over every code asset in the bundle (`entry`, `chunks`, and optional `wasm`).
    pub fn code_records(&self) -> impl Iterator<Item = (&'static str, &AssetRecord)> {
        std::iter::once(("entry", &self.entry))
            .chain(self.chunks.iter().map(|c| ("chunk", c)))
            .chain(self.wasm.iter().map(|w| ("wasm", w)))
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
        self.head_preload_entries(base_prefix)
            .into_iter()
            .map(|(_, _, tag)| tag)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Returns `(raw_href, escaped_href, link_tag_html)` tuples for every preload link in order.
    pub(crate) fn head_preload_entries(&self, base_prefix: &str) -> Vec<(String, String, String)> {
        let mut entries = Vec::with_capacity(1 + self.chunks.len() + usize::from(self.wasm.is_some()));
        entries.push(format_modulepreload(base_prefix, &self.entry));
        for chunk in &self.chunks {
            entries.push(format_modulepreload(base_prefix, chunk));
        }
        if let Some(wasm) = &self.wasm {
            entries.push(format_wasm_preload(base_prefix, wasm));
        }
        entries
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
    pub fn early_hints_link_header(&self, base_path: &str) -> String {
        let mut entries = Vec::with_capacity(1 + self.chunks.len() + usize::from(self.wasm.is_some()));
        let entry_url = resolve_asset_url(base_path, &self.entry.path);
        entries.push(format!("<{entry_url}>; rel=modulepreload; crossorigin"));
        for chunk in &self.chunks {
            let chunk_url = resolve_asset_url(base_path, &chunk.path);
            entries.push(format!("<{chunk_url}>; rel=modulepreload; crossorigin"));
        }
        if let Some(wasm) = &self.wasm {
            let wasm_url = resolve_asset_url(base_path, &wasm.path);
            entries.push(format!("<{wasm_url}>; rel=preload; as=fetch; crossorigin"));
        }
        entries.join(", ")
    }

    /// Returns the RFC 9842 `Use-As-Dictionary` `match` URLPattern for this bundle's `.wasm`
    /// binary (e.g. `"/assets/app.*.wasm"`), or `None` when the bundle has no `.wasm`.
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
        Some(resolve_asset_url(base_path, &pattern_rel))
    }

    /// Returns the RFC 9842 `Use-As-Dictionary` header value for this bundle's `.wasm` asset:
    /// `match="/assets/<stem>.*.wasm", id="<hash>"`.
    pub fn use_as_dictionary_header(&self, base_path: &str) -> Option<String> {
        let wasm = self.wasm.as_ref()?;
        let pattern = self.wasm_dictionary_match_pattern(base_path)?;
        Some(format!("match=\"{pattern}\", id=\"{}\"", wasm.hash))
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
        for record in self.assets.values() {
            rows.push((record.path.clone(), record));
        }

        let name_width = rows
            .iter()
            .map(|(p, _)| p.len())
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

/// Joins `base_prefix` with a slash-separated relative asset path (`"assets/app.abc123.js"`).
pub fn resolve_asset_url(base_prefix: &str, rel_path: &str) -> String {
    let rel = rel_path.trim_start_matches('/');
    let trimmed = base_prefix.trim();
    if trimmed.is_empty() || trimmed == "/" {
        format!("/{rel}")
    } else if trimmed == "." || trimmed == "./" {
        format!("./{rel}")
    } else {
        format!("{}/{rel}", trimmed.trim_end_matches('/'))
    }
}

fn format_modulepreload(base_prefix: &str, record: &AssetRecord) -> (String, String, String) {
    let href = resolve_asset_url(base_prefix, &record.path);
    let escaped = escape_attr(&href);
    let tag = match &record.integrity {
        Some(sri) => format!(
            "<link rel=\"modulepreload\" href=\"{escaped}\" integrity=\"{}\" crossorigin=\"anonymous\">",
            escape_attr(sri),
        ),
        None => format!("<link rel=\"modulepreload\" href=\"{escaped}\">"),
    };
    (href, escaped, tag)
}

fn format_wasm_preload(base_prefix: &str, record: &AssetRecord) -> (String, String, String) {
    let href = resolve_asset_url(base_prefix, &record.path);
    let escaped = escape_attr(&href);
    let tag = match &record.integrity {
        Some(sri) => format!(
            "<link rel=\"preload\" href=\"{escaped}\" as=\"fetch\" integrity=\"{}\" crossorigin>",
            escape_attr(sri),
        ),
        None => format!("<link rel=\"preload\" href=\"{escaped}\" as=\"fetch\" crossorigin>"),
    };
    (href, escaped, tag)
}

fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn fmt_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    }
}
