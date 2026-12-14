//! Hosting adapter configuration generators (`_headers` for Cloudflare Pages / Netlify,
//! `vercel.json` for Vercel, and informational guidance for static / custom server deployments).

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::manifest::{
    AssetManifest, contains_header_control_chars, normalize_root_base_path, resolve_root_asset_url,
};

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
    let subdir = opts.assets_subdir.trim_matches('/');
    let mut wrote_block = false;
    let mut push_block = |out: &mut String, path: &str, headers: &[(&str, &str)]| {
        if contains_header_control_chars(path)
            || headers
                .iter()
                .any(|(k, v)| contains_header_control_chars(k) || contains_header_control_chars(v))
        {
            return;
        }
        if wrote_block {
            out.push('\n');
        }
        wrote_block = true;
        let _ = writeln!(out, "{path}");
        for (k, v) in headers {
            let _ = writeln!(out, "  {k}: {v}");
        }
    };

    let wasm_url = manifest
        .wasm
        .as_ref()
        .map(|w| resolve_root_asset_url(&opts.base_path, &w.path));
    let use_as_dict = opts
        .enable_dictionaries
        .then(|| manifest.use_as_dictionary_header(&opts.base_path))
        .flatten();

    if subdir.is_empty() {
        // Emit per-hashed-file rules so HTML and `assets.manifest.json` never receive `immutable`.
        for rel in manifest_hashed_asset_paths(manifest) {
            let url = resolve_root_asset_url(&opts.base_path, rel);
            if wasm_url.as_deref() == Some(url.as_str()) {
                let mut hdrs = vec![("Cache-Control", IMMUTABLE_CACHE_CONTROL)];
                if let Some(ref uad) = use_as_dict {
                    hdrs.push(("Use-As-Dictionary", uad.as_str()));
                }
                hdrs.push(("Vary", vary_header(opts)));
                push_block(&mut out, &url, &hdrs);
            } else {
                push_block(
                    &mut out,
                    &url,
                    &[
                        ("Cache-Control", IMMUTABLE_CACHE_CONTROL),
                        ("Vary", VARY_ENCODING_ONLY),
                    ],
                );
            }
        }
    } else {
        let vary = vary_header(opts);
        let assets_glob = assets_glob_pattern(&opts.base_path, subdir, "*");
        push_block(
            &mut out,
            &assets_glob,
            &[("Cache-Control", IMMUTABLE_CACHE_CONTROL), ("Vary", vary)],
        );

        if let (Some(url), Some(uad)) = (wasm_url.as_deref(), use_as_dict.as_deref()) {
            let wasm_under_subdir = manifest
                .wasm
                .as_ref()
                .is_some_and(|w| is_under_subdir(&w.path, subdir));
            if wasm_under_subdir {
                // `/assets/*` already emits `Cache-Control` and `Vary`; avoid duplicate `Vary` lines.
                push_block(&mut out, url, &[("Use-As-Dictionary", uad)]);
            } else {
                push_block(
                    &mut out,
                    url,
                    &[
                        ("Cache-Control", IMMUTABLE_CACHE_CONTROL),
                        ("Use-As-Dictionary", uad),
                        ("Vary", VARY_ENCODING_AND_DICTIONARY),
                    ],
                );
            }
        }
    }

    let early_hints = manifest.early_hints_link_header(&opts.base_path);
    for route in effective_html_routes(&opts.html_routes) {
        let route_path = normalize_route(&opts.base_path, &route);
        let mut hdrs = vec![("Cache-Control", REVALIDATE_CACHE_CONTROL)];
        if !early_hints.is_empty() {
            hdrs.push(("Link", early_hints.as_str()));
        }
        push_block(&mut out, &route_path, &hdrs);
    }

    out
}

/// Renders a Vercel `vercel.json` configuration document with equivalent `headers` rules.
pub fn render_vercel_json(
    manifest: &AssetManifest,
    opts: &HostingConfigOptions,
) -> Result<String, String> {
    if contains_header_control_chars(&opts.base_path)
        || contains_header_control_chars(&opts.assets_subdir)
    {
        return Err("hosting config base_path/assets_subdir contains control characters".to_owned());
    }

    let subdir = opts.assets_subdir.trim_matches('/');
    let mut rules: Vec<Value> = Vec::new();
    let wasm_url = manifest
        .wasm
        .as_ref()
        .map(|w| resolve_root_asset_url(&opts.base_path, &w.path));
    let use_as_dict = opts
        .enable_dictionaries
        .then(|| manifest.use_as_dictionary_header(&opts.base_path))
        .flatten();

    if subdir.is_empty() {
        for rel in manifest_hashed_asset_paths(manifest) {
            if contains_header_control_chars(rel) {
                return Err(format!("asset path '{rel}' contains control characters"));
            }
            let url = resolve_root_asset_url(&opts.base_path, rel);
            let source = escape_vercel_source(&url);
            let mut headers = vec![json!({
                "key": "Cache-Control",
                "value": IMMUTABLE_CACHE_CONTROL
            })];
            if wasm_url.as_deref() == Some(url.as_str()) {
                if let Some(ref uad) = use_as_dict {
                    headers.push(json!({ "key": "Use-As-Dictionary", "value": uad }));
                }
                headers.push(json!({ "key": "Vary", "value": vary_header(opts) }));
            } else {
                headers.push(json!({ "key": "Vary", "value": VARY_ENCODING_ONLY }));
            }
            rules.push(json!({ "source": source, "headers": headers }));
        }
    } else {
        let vary = vary_header(opts);
        let assets_prefix = resolve_root_asset_url(&opts.base_path, subdir);
        let assets_source = format!("{}/(.*)", escape_vercel_source(&assets_prefix));
        rules.push(json!({
            "source": assets_source,
            "headers": [
                { "key": "Cache-Control", "value": IMMUTABLE_CACHE_CONTROL },
                { "key": "Vary", "value": vary }
            ]
        }));

        if let (Some(url), Some(uad)) = (wasm_url.as_deref(), use_as_dict.as_deref()) {
            if contains_header_control_chars(url) {
                return Err("wasm asset path contains control characters".to_owned());
            }
            let wasm_under_subdir = manifest
                .wasm
                .as_ref()
                .is_some_and(|w| is_under_subdir(&w.path, subdir));
            let mut headers = Vec::new();
            if !wasm_under_subdir {
                headers.push(json!({ "key": "Cache-Control", "value": IMMUTABLE_CACHE_CONTROL }));
            }
            headers.push(json!({ "key": "Use-As-Dictionary", "value": uad }));
            if !wasm_under_subdir {
                headers.push(json!({ "key": "Vary", "value": VARY_ENCODING_AND_DICTIONARY }));
            }
            rules.push(json!({
                "source": escape_vercel_source(url),
                "headers": headers
            }));
        }
    }

    let early_hints = manifest.early_hints_link_header(&opts.base_path);
    for route in effective_html_routes(&opts.html_routes) {
        if contains_header_control_chars(&route) {
            return Err("hosting config html_route contains control characters".to_owned());
        }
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
            "source": escape_vercel_source(&route_path),
            "headers": headers
        }));
    }

    let doc = json!({ "headers": rules });
    let mut text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("failed to serialize vercel.json: {e}"))?;
    text.push('\n');
    Ok(text)
}

fn manifest_hashed_asset_paths(manifest: &AssetManifest) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (_, rec) in manifest.code_records() {
        if seen.insert(rec.path.as_str()) {
            out.push(rec.path.as_str());
        }
    }
    for rec in manifest.assets.values() {
        if seen.insert(rec.path.as_str()) {
            out.push(rec.path.as_str());
        }
    }
    for rec in manifest.external_font_assets() {
        if seen.insert(rec.path.as_str()) {
            out.push(rec.path.as_str());
        }
    }
    for dict in &manifest.dictionaries {
        if seen.insert(dict.dcb_path.as_str()) {
            out.push(dict.dcb_path.as_str());
        }
    }
    out
}

fn is_under_subdir(rel_path: &str, subdir: &str) -> bool {
    let clean = rel_path.trim_start_matches('/');
    clean
        .strip_prefix(subdir)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn escape_vercel_source(literal_path: &str) -> String {
    let mut out = String::with_capacity(literal_path.len() + 4);
    for ch in literal_path.chars() {
        if matches!(ch, '.' | '(' | ')' | '+' | '?' | ':' | '{' | '}' | '*' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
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
    resolve_root_asset_url(base_path, &rel)
}

fn effective_html_routes(routes: &[String]) -> Vec<String> {
    if routes.is_empty() {
        vec!["/".to_owned(), "/index.html".to_owned()]
    } else {
        routes.to_vec()
    }
}

fn normalize_route(base_path: &str, route: &str) -> String {
    let base = normalize_root_base_path(base_path);
    let clean_route = route.trim();
    if base.is_empty() {
        if clean_route.is_empty() || clean_route == "/" {
            "/".to_owned()
        } else {
            format!("/{}", clean_route.trim_start_matches('/'))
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
            fonts: Vec::new(),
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
            assert!(headers.contains("/assets/app.aabbccddeeff.wasm\n  Use-As-Dictionary: match=\"/assets/app.*.wasm\", id=\"aabbccddeeff\"\n\n"));
            assert_eq!(headers.matches("Vary:").count(), 1, "no duplicate Vary on .wasm:\n{headers}");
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
        assert_eq!(rules[1]["source"].as_str(), Some("/assets/app\\.aabbccddeeff\\.wasm"));
        assert_eq!(rules[1]["headers"].as_array().expect("wasm headers").len(), 1);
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
        assert_eq!(rules[3]["source"].as_str(), Some("/index\\.html"));
    }

    #[test]
    fn empty_assets_subdir_emits_per_file_rules_and_normalizes_base_paths_and_escaping() {
        let mut manifest = sample_manifest();
        manifest.entry.path = "app.112233445566.js".to_owned();
        manifest.wasm.as_mut().expect("wasm").path = "app.aabbccddeeff.wasm".to_owned();

        let opts_empty = HostingConfigOptions {
            base_path: ".".to_owned(),
            assets_subdir: String::new(),
            html_routes: vec!["/".to_owned(), "/index.html".to_owned()],
            enable_dictionaries: true,
        };
        let hdrs = render_headers_file(&manifest, &opts_empty);
        assert!(!hdrs.contains("/*"), "must not emit wildcard immutable rule:\n{hdrs}");
        assert!(!hdrs.contains("./"), "base_path '.' must normalize to '/':\n{hdrs}");
        assert!(hdrs.contains("/app.112233445566.js\n  Cache-Control: public, max-age=31536000, immutable\n  Vary: Accept-Encoding"));
        assert!(hdrs.contains("/app.aabbccddeeff.wasm\n  Cache-Control: public, max-age=31536000, immutable\n  Use-As-Dictionary: match=\"/app.*.wasm\", id=\"aabbccddeeff\"\n  Vary: Accept-Encoding, Available-Dictionary"));

        let vercel_empty: Value =
            serde_json::from_str(&render_vercel_json(&manifest, &opts_empty).expect("vercel"))
                .expect("json");
        let sources: Vec<&str> = vercel_empty["headers"]
            .as_array()
            .expect("arr")
            .iter()
            .filter_map(|r| r["source"].as_str())
            .collect();
        assert!(!sources.contains(&"/(.*)"), "must not emit catch-all immutable rule");
        assert!(sources.contains(&"/app\\.112233445566\\.js"));
        assert!(sources.contains(&"/app\\.aabbccddeeff\\.wasm"));

        // `base_path = "docs"` normalizes to `/docs` and metacharacters escape cleanly in vercel.json.
        let docs_manifest = sample_manifest();
        let docs_opts = HostingConfigOptions {
            base_path: "docs".to_owned(),
            assets_subdir: "assets".to_owned(),
            html_routes: vec!["/".to_owned(), "/a+b(1)?c:d{e}*f\\g.html".to_owned()],
            enable_dictionaries: true,
        };
        let docs_hdrs = render_headers_file(&docs_manifest, &docs_opts);
        assert!(docs_hdrs.contains("/docs/assets/*\n"));
        assert!(docs_hdrs.contains("/docs/assets/app.aabbccddeeff.wasm\n  Use-As-Dictionary: match=\"/docs/assets/app.*.wasm\""));
        assert!(docs_hdrs.contains("/docs/\n  Cache-Control: public, max-age=0, must-revalidate"));

        let docs_vercel: Value =
            serde_json::from_str(&render_vercel_json(&docs_manifest, &docs_opts).expect("vercel"))
                .expect("json");
        let docs_sources: Vec<&str> = docs_vercel["headers"]
            .as_array()
            .expect("arr")
            .iter()
            .filter_map(|r| r["source"].as_str())
            .collect();
        assert!(docs_sources.contains(&"/docs/assets/(.*)"));
        assert!(docs_sources.contains(&"/docs/a\\+b\\(1\\)\\?c\\:d\\{e\\}\\*f\\\\g\\.html"));

        // CRLF injection payloads cannot break `_headers` or `vercel.json`.
        let evil_opts = HostingConfigOptions {
            base_path: "/ok\r\nX-Injected: 1".to_owned(),
            assets_subdir: "assets".to_owned(),
            html_routes: vec!["/\r\nX-Route: 1".to_owned()],
            enable_dictionaries: true,
        };
        let safe_hdrs = render_headers_file(&docs_manifest, &evil_opts);
        assert!(!safe_hdrs.contains("X-Injected"));
        assert!(!safe_hdrs.contains("X-Route"));
        assert!(!safe_hdrs.contains('\r'));
        assert!(render_vercel_json(&docs_manifest, &evil_opts).is_err());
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
