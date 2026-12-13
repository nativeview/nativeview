//! Hosting adapter configuration generators (`_headers` for Cloudflare Pages / Netlify,
//! `vercel.json` for Vercel, and informational guidance for static / custom server deployments).

use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::manifest::{AssetManifest, resolve_asset_url};

/// `Cache-Control` header for content-hashed immutable assets under `/assets/*`.
pub const IMMUTABLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// `Cache-Control` header for HTML entry documents and unhashed manifest files.
pub const REVALIDATE_CACHE_CONTROL: &str = "public, max-age=0, must-revalidate";

/// `Vary` header value when RFC 9842 Compression Dictionaries are enabled alongside `.br`/`.gz`.
pub const VARY_ENCODING_AND_DICTIONARY: &str = "Accept-Encoding, Available-Dictionary";

/// `Vary` header value when only standard `Accept-Encoding` negotiation is used.
pub const VARY_ENCODING_ONLY: &str = "Accept-Encoding";

/// Target deployment platform adapter for static/edge hosting config generation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostingAdapter {
    /// Generic static host (GitHub Pages, S3 without custom rules): emits no platform file.
    #[default]
    Static,
    /// Cloudflare Pages (`_headers`).
    Cloudflare,
    /// Netlify (`_headers`).
    Netlify,
    /// Vercel (`vercel.json`).
    Vercel,
    /// Self-hosted / custom HTTP server (`nv serve --release` or `nativeview-ssr`).
    Server,
}

impl HostingAdapter {
    /// Parses a lowercase/case-insensitive adapter name (`static`, `cloudflare`, `netlify`, `vercel`, `server`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("static") {
            Ok(Self::Static)
        } else if trimmed.eq_ignore_ascii_case("cloudflare") {
            Ok(Self::Cloudflare)
        } else if trimmed.eq_ignore_ascii_case("netlify") {
            Ok(Self::Netlify)
        } else if trimmed.eq_ignore_ascii_case("vercel") {
            Ok(Self::Vercel)
        } else if trimmed.eq_ignore_ascii_case("server") {
            Ok(Self::Server)
        } else {
            Err(format!(
                "invalid hosting adapter '{trimmed}' (expected one of: static, cloudflare, netlify, vercel, server)"
            ))
        }
    }

    /// Returns the canonical lowercase adapter spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Cloudflare => "cloudflare",
            Self::Netlify => "netlify",
            Self::Vercel => "vercel",
            Self::Server => "server",
        }
    }
}

impl fmt::Display for HostingAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Options controlling generated hosting header rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingConfigOptions {
    /// Public URL base path (default `"/"`).
    pub base_path: String,
    /// Relative subdirectory inside `out_dir` holding content-hashed assets (default `"assets"`).
    pub assets_subdir: String,
    /// HTML routes that receive `max-age=0, must-revalidate` and `Link` Early Hints headers.
    pub html_routes: Vec<String>,
    /// Emit RFC 9842 `Use-As-Dictionary` and `Vary: Accept-Encoding, Available-Dictionary` rules.
    pub enable_dictionaries: bool,
}

impl Default for HostingConfigOptions {
    fn default() -> Self {
        Self {
            base_path: "/".to_owned(),
            assets_subdir: "assets".to_owned(),
            html_routes: vec!["/".to_owned(), "/index.html".to_owned()],
            enable_dictionaries: true,
        }
    }
}

/// Result returned by [`emit_hosting_config`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingConfigOutcome {
    pub adapter: HostingAdapter,
    /// Configuration files written under `out_dir` (e.g. `_headers` or `vercel.json`).
    pub written_files: Vec<PathBuf>,
    /// Optional one-line informational note (non-empty for `Static` and `Server`).
    pub note: Option<String>,
}

/// Emits platform-specific HTTP caching, Early Hints `Link`, and RFC 9842 Compression Dictionary
/// configuration into `out_dir` for `adapter`.
pub fn emit_hosting_config(
    out_dir: &Path,
    manifest: &AssetManifest,
    adapter: HostingAdapter,
    opts: &HostingConfigOptions,
) -> Result<HostingConfigOutcome, String> {
    match adapter {
        HostingAdapter::Cloudflare | HostingAdapter::Netlify => {
            fs::create_dir_all(out_dir)
                .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
            let path = out_dir.join("_headers");
            let content = render_headers_file(manifest, opts);
            fs::write(&path, content)
                .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
            Ok(HostingConfigOutcome {
                adapter,
                written_files: vec![path],
                note: None,
            })
        }
        HostingAdapter::Vercel => {
            fs::create_dir_all(out_dir)
                .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
            let path = out_dir.join("vercel.json");
            let content = render_vercel_json(manifest, opts)?;
            fs::write(&path, content)
                .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
            Ok(HostingConfigOutcome {
                adapter,
                written_files: vec![path],
                note: None,
            })
        }
        HostingAdapter::Static => Ok(HostingConfigOutcome {
            adapter,
            written_files: Vec::new(),
            note: Some(
                "static host adapter: no custom header config emitted; host lacks automatic immutable Cache-Control and precompressed .br negotiation unless configured externally".to_owned(),
            ),
        }),
        HostingAdapter::Server => Ok(HostingConfigOutcome {
            adapter,
            written_files: Vec::new(),
            note: Some(
                "server adapter: serve output via `nv serve --release` or `nativeview-ssr` using assets.manifest.json for immutable caching, Link Early Hints, and .dcb/.br/.gz negotiation".to_owned(),
            ),
        }),
    }
}

/// Renders a Cloudflare Pages / Netlify `_headers` file for `manifest`.
#[must_use]
pub fn render_headers_file(manifest: &AssetManifest, opts: &HostingConfigOptions) -> String {
    let mut out = String::new();
    let vary = vary_header(opts);
    let assets_glob = assets_glob_pattern(&opts.base_path, &opts.assets_subdir, "*");

    let _ = writeln!(out, "{assets_glob}");
    let _ = writeln!(out, "  Cache-Control: {IMMUTABLE_CACHE_CONTROL}");
    let _ = writeln!(out, "  Vary: {vary}");

    if opts.enable_dictionaries
        && let Some(wasm) = &manifest.wasm
        && let Some(use_as_dict) = manifest.use_as_dictionary_header(&opts.base_path)
    {
        let wasm_url = resolve_asset_url(&opts.base_path, &wasm.path);
        out.push('\n');
        let _ = writeln!(out, "{wasm_url}");
        let _ = writeln!(out, "  Use-As-Dictionary: {use_as_dict}");
        let _ = writeln!(out, "  Vary: {VARY_ENCODING_AND_DICTIONARY}");
    }

    let early_hints = manifest.early_hints_link_header(&opts.base_path);
    for route in effective_html_routes(&opts.html_routes) {
        let route_path = normalize_route(&opts.base_path, &route);
        out.push('\n');
        let _ = writeln!(out, "{route_path}");
        let _ = writeln!(out, "  Cache-Control: {REVALIDATE_CACHE_CONTROL}");
        if !early_hints.is_empty() {
            let _ = writeln!(out, "  Link: {early_hints}");
        }
    }

    out
}

/// Renders a Vercel `vercel.json` configuration document with equivalent `headers` rules.
pub fn render_vercel_json(
    manifest: &AssetManifest,
    opts: &HostingConfigOptions,
) -> Result<String, String> {
    let vary = vary_header(opts);
    let assets_source = assets_glob_pattern(&opts.base_path, &opts.assets_subdir, "(.*)");

    let mut rules: Vec<Value> = vec![json!({
        "source": assets_source,
        "headers": [
            { "key": "Cache-Control", "value": IMMUTABLE_CACHE_CONTROL },
            { "key": "Vary", "value": vary }
        ]
    })];

    if opts.enable_dictionaries
        && let Some(wasm) = &manifest.wasm
        && let Some(use_as_dict) = manifest.use_as_dictionary_header(&opts.base_path)
    {
        let wasm_url = resolve_asset_url(&opts.base_path, &wasm.path);
        rules.push(json!({
            "source": wasm_url,
            "headers": [
                { "key": "Use-As-Dictionary", "value": use_as_dict },
                { "key": "Vary", "value": VARY_ENCODING_AND_DICTIONARY }
            ]
        }));
    }

    let early_hints = manifest.early_hints_link_header(&opts.base_path);
    for route in effective_html_routes(&opts.html_routes) {
        let route_path = normalize_route(&opts.base_path, &route);
        let mut headers = vec![json!({
            "key": "Cache-Control",
            "value": REVALIDATE_CACHE_CONTROL
        })];
        if !early_hints.is_empty() {
            headers.push(json!({
                "key": "Link",
                "value": early_hints
            }));
        }
        rules.push(json!({
            "source": route_path,
            "headers": headers
        }));
    }

    let doc = json!({ "headers": rules });
    let mut text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("failed to serialize vercel.json: {e}"))?;
    text.push('\n');
    Ok(text)
}

fn vary_header(opts: &HostingConfigOptions) -> &'static str {
    if opts.enable_dictionaries {
        VARY_ENCODING_AND_DICTIONARY
    } else {
        VARY_ENCODING_ONLY
    }
}

fn assets_glob_pattern(base_path: &str, assets_subdir: &str, wildcard: &str) -> String {
    let subdir = assets_subdir.trim_matches('/');
    let rel = if subdir.is_empty() {
        wildcard.to_owned()
    } else {
        format!("{subdir}/{wildcard}")
    };
    resolve_asset_url(base_path, &rel)
}

fn effective_html_routes(routes: &[String]) -> Vec<String> {
    if routes.is_empty() {
        vec!["/".to_owned(), "/index.html".to_owned()]
    } else {
        routes.to_vec()
    }
}

fn normalize_route(base_path: &str, route: &str) -> String {
    let base = base_path.trim().trim_end_matches('/');
    let clean_route = route.trim();
    if base.is_empty() || base == "/" || base == "." {
        if clean_route.starts_with('/') {
            clean_route.to_owned()
        } else {
            format!("/{clean_route}")
        }
    } else if clean_route == "/" || clean_route.is_empty() {
        format!("{base}/")
    } else {
        format!("{base}/{}", clean_route.trim_start_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetRecord};

    fn sample_manifest() -> AssetManifest {
        AssetManifest {
            schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
            entry: AssetRecord {
                path: "assets/app.112233445566.js".to_owned(),
                hash: "112233445566".to_owned(),
                raw_bytes: 1024,
                gz_bytes: Some(512),
                br_bytes: Some(400),
                integrity: None,
            },
            chunks: Vec::new(),
            wasm: Some(AssetRecord {
                path: "assets/app.aabbccddeeff.wasm".to_owned(),
                hash: "aabbccddeeff".to_owned(),
                raw_bytes: 4096,
                gz_bytes: Some(2048),
                br_bytes: Some(1600),
                integrity: None,
            }),
            assets: BTreeMap::new(),
            dictionaries: Vec::new(),
        }
    }

    #[test]
    fn cloudflare_and_netlify_emit_headers_with_immutable_dictionary_and_early_hints() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let manifest = sample_manifest();
        let opts = HostingConfigOptions::default();

        for adapter in [HostingAdapter::Cloudflare, HostingAdapter::Netlify] {
            let out = tmp.path().join(adapter.as_str());
            let outcome = emit_hosting_config(&out, &manifest, adapter, &opts).expect("emit");
            assert_eq!(outcome.written_files, vec![out.join("_headers")]);
            assert!(outcome.note.is_none());

            let headers = fs::read_to_string(out.join("_headers")).expect("read _headers");
            assert!(headers.contains("/assets/*\n  Cache-Control: public, max-age=31536000, immutable\n  Vary: Accept-Encoding, Available-Dictionary"));
            assert!(headers.contains("/assets/app.aabbccddeeff.wasm\n  Use-As-Dictionary: match=\"/assets/app.*.wasm\", id=\"aabbccddeeff\"\n  Vary: Accept-Encoding, Available-Dictionary"));
            assert!(headers.contains("/\n  Cache-Control: public, max-age=0, must-revalidate\n  Link: </assets/app.112233445566.js>; rel=modulepreload; crossorigin, </assets/app.aabbccddeeff.wasm>; rel=preload; as=fetch; crossorigin"));
            assert!(headers.contains("/index.html\n  Cache-Control: public, max-age=0, must-revalidate"));
        }
    }

    #[test]
    fn vercel_emits_equivalent_json_rules() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let manifest = sample_manifest();
        let opts = HostingConfigOptions::default();

        let outcome =
            emit_hosting_config(tmp.path(), &manifest, HostingAdapter::Vercel, &opts).expect("emit");
        assert_eq!(outcome.written_files, vec![tmp.path().join("vercel.json")]);
        assert!(outcome.note.is_none());

        let raw = fs::read_to_string(tmp.path().join("vercel.json")).expect("read vercel.json");
        let doc: Value = serde_json::from_str(&raw).expect("valid json");
        let rules = doc["headers"].as_array().expect("headers array");
        assert_eq!(rules.len(), 4);
        assert_eq!(rules[0]["source"].as_str(), Some("/assets/(.*)"));
        assert_eq!(rules[0]["headers"][0]["value"].as_str(), Some(IMMUTABLE_CACHE_CONTROL));
        assert_eq!(rules[1]["source"].as_str(), Some("/assets/app.aabbccddeeff.wasm"));
        assert_eq!(rules[1]["headers"][0]["key"].as_str(), Some("Use-As-Dictionary"));
        assert_eq!(
            rules[1]["headers"][0]["value"].as_str(),
            Some("match=\"/assets/app.*.wasm\", id=\"aabbccddeeff\"")
        );
        assert_eq!(rules[2]["source"].as_str(), Some("/"));
        assert_eq!(rules[2]["headers"][1]["key"].as_str(), Some("Link"));
        assert!(
            rules[2]["headers"][1]["value"]
                .as_str()
                .expect("link")
                .contains("rel=modulepreload; crossorigin")
        );
    }

    #[test]
    fn static_adapter_writes_no_files_and_returns_informational_note() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let manifest = sample_manifest();
        let outcome = emit_hosting_config(
            tmp.path(),
            &manifest,
            HostingAdapter::Static,
            &HostingConfigOptions::default(),
        )
        .expect("static emit");
        assert!(outcome.written_files.is_empty());
        assert!(!tmp.path().join("_headers").exists());
        assert!(!tmp.path().join("vercel.json").exists());
        let note = outcome.note.expect("informational note");
        assert!(note.contains("immutable"));
        assert!(note.contains(".br"));
    }
}
