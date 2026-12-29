//! Hosting adapter configuration generators (`_headers` for Cloudflare Pages / Netlify,
//! `vercel.json` for Vercel, and informational guidance for static / custom server deployments).

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use nativeview_web_delivery::boot_plan::{PreconnectOrigin, WebBootPlan};
use nativeview_web_delivery::manifest::{
    AssetManifest, contains_header_control_chars, normalize_root_base_path, resolve_root_asset_url,
};
use crate::pwa_sw::SW_MUTABLE_CACHE_CONTROL;

/// `Content-Type` header for W3C Web App Manifest files (`manifest.webmanifest`).
pub const WEB_MANIFEST_CONTENT_TYPE: &str = "application/manifest+json; charset=utf-8";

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
    /// Third-party / API origins emitted as `rel=preconnect` ahead of preloads in `Link` headers.
    pub preconnect_origins: Vec<PreconnectOrigin>,
    /// Optional PWA Service Worker route (e.g. `"/sw.js"`) that receives
    /// `Cache-Control: no-cache, no-store, must-revalidate` (+ `Service-Worker-Allowed` when
    /// `sw_scope` is set).
    pub sw_path: Option<String>,
    /// Optional `Service-Worker-Allowed` scope header emitted on `sw_path`.
    pub sw_scope: Option<String>,
    /// Optional Web App Manifest route (e.g. `"/manifest.webmanifest"`) that receives
    /// `Content-Type: application/manifest+json; charset=utf-8` and `REVALIDATE_CACHE_CONTROL`.
    pub manifest_path: Option<String>,
}

impl Default for HostingConfigOptions {
    fn default() -> Self {
        Self {
            base_path: "/".to_owned(),
            assets_subdir: "assets".to_owned(),
            html_routes: vec!["/".to_owned(), "/index.html".to_owned()],
            enable_dictionaries: true,
            preconnect_origins: Vec::new(),
            sw_path: None,
            sw_scope: None,
            manifest_path: None,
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

fn boot_plan_for_hosting(manifest: &AssetManifest, opts: &HostingConfigOptions) -> WebBootPlan {
    let mut plan = WebBootPlan::from_manifest(manifest, &opts.base_path);
    for origin in &opts.preconnect_origins {
        plan.add_preconnect_origin(origin.clone());
    }
    plan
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

    let early_hints = boot_plan_for_hosting(manifest, opts).early_hints_link_header();
    for route in effective_html_routes(&opts.html_routes) {
        let route_path = normalize_route(&opts.base_path, &route);
        let mut hdrs = vec![("Cache-Control", REVALIDATE_CACHE_CONTROL)];
        if !early_hints.is_empty() {
            hdrs.push(("Link", early_hints.as_str()));
        }
        push_block(&mut out, &route_path, &hdrs);
    }

    if let Some(ref sw) = opts.sw_path {
        let sw_route = normalize_route(&opts.base_path, sw);
        let mut hdrs = vec![("Cache-Control", SW_MUTABLE_CACHE_CONTROL)];
        if let Some(ref scope) = opts.sw_scope
            && !scope.trim().is_empty()
        {
            hdrs.push(("Service-Worker-Allowed", scope.trim()));
        }
        push_block(&mut out, &sw_route, &hdrs);
    }
    if let Some(ref mf) = opts.manifest_path {
        let mf_route = normalize_route(&opts.base_path, mf);
        push_block(
            &mut out,
            &mf_route,
            &[
                ("Content-Type", WEB_MANIFEST_CONTENT_TYPE),
                ("Cache-Control", REVALIDATE_CACHE_CONTROL),
            ],
        );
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
    if opts
        .preconnect_origins
        .iter()
        .any(|o| contains_header_control_chars(&o.origin))
    {
        return Err("hosting config preconnect_origins contains control characters".to_owned());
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

    let early_hints = boot_plan_for_hosting(manifest, opts).early_hints_link_header();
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

    if let Some(ref sw) = opts.sw_path {
        if contains_header_control_chars(sw) {
            return Err("hosting config sw_path contains control characters".to_owned());
        }
        let sw_route = normalize_route(&opts.base_path, sw);
        let mut headers = vec![json!({
            "key": "Cache-Control",
            "value": SW_MUTABLE_CACHE_CONTROL
        })];
        if let Some(ref scope) = opts.sw_scope {
            if contains_header_control_chars(scope) {
                return Err("hosting config sw_scope contains control characters".to_owned());
            }
            if !scope.trim().is_empty() {
                headers.push(json!({
                    "key": "Service-Worker-Allowed",
                    "value": scope.trim()
                }));
            }
        }
        rules.push(json!({
            "source": escape_vercel_source(&sw_route),
            "headers": headers
        }));
    }
    if let Some(ref mf) = opts.manifest_path {
        if contains_header_control_chars(mf) {
            return Err("hosting config manifest_path contains control characters".to_owned());
        }
        let mf_route = normalize_route(&opts.base_path, mf);
        rules.push(json!({
            "source": escape_vercel_source(&mf_route),
            "headers": [
                { "key": "Content-Type", "value": WEB_MANIFEST_CONTENT_TYPE },
                { "key": "Cache-Control", "value": REVALIDATE_CACHE_CONTROL }
            ]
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
    for rec in manifest.wasm_chunks.values() {
        if seen.insert(rec.path.as_str()) {
            out.push(rec.path.as_str());
        }
    }
    if let Some(fb) = &manifest.js_fallback {
        for rec in fb.all_records() {
            if seen.insert(rec.path.as_str()) {
                out.push(rec.path.as_str());
            }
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
    for img in manifest.images.values() {
        for v in &img.variants {
            if seen.insert(v.path.as_str()) {
                out.push(v.path.as_str());
            }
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
