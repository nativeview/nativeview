//! Auxiliary release feed emitters: Windows MSIX `.appinstaller` XML and unified Web Service
//! Worker `sw-manifest.json` matching `packages/modules/updater/web/js/host.js`.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_codegen::xml_escape;
use serde::{Deserialize, Serialize};

use super::crypto::{sha256_bytes_hex, sha256_file_hex};

/// Canonical Service Worker manifest filename emitted into Web bundles.
pub const SW_MANIFEST_FILENAME: &str = "sw-manifest.json";
/// Canonical Service Worker script filename emitted into Web bundles.
pub const SW_SCRIPT_FILENAME: &str = "sw.js";
/// Current `sw-manifest.json` schema version.
pub const SW_MANIFEST_SCHEMA_VERSION: u32 = 1;
/// Default Service Worker caching strategy when unspecified.
pub const DEFAULT_SW_STRATEGY: &str = "stale-while-revalidate";

/// Resolved Windows MSIX `<Identity>` metadata persisted in `package-artifacts.json` so
/// `.appinstaller` XML generation uses the exact packaged identity without guessing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsixPackageIdentity {
    /// Exact MSIX `<Identity Name="...">` (e.g. `"Contoso.MyApp"`).
    pub name: String,
    /// Exact MSIX `<Identity Publisher="...">` (e.g. `"CN=Contoso Ltd"`).
    pub publisher: String,
    /// Exact 4-part MSIX `<Identity Version="...">` (e.g. `"1.2.3.0"`).
    pub version: String,
    /// Exact MSIX `<Identity ProcessorArchitecture="...">` (`"x64"`, `"arm64"`, `"x86"`, `"neutral"`).
    pub processor_arch: String,
}

/// Inputs for rendering a Windows MSIX `.appinstaller` XML auto-update descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInstallerXmlOptions {
    /// Public HTTPS/HTTP URI where the `.appinstaller` XML itself is hosted.
    pub appinstaller_uri: String,
    /// Public HTTPS/HTTP URI of the `.msix` package.
    pub msix_uri: String,
    /// MSIX package `<Identity Name="...">` (e.g. `"Contoso.MyApp"`).
    pub identity_name: String,
    /// MSIX package `<Identity Publisher="...">` (e.g. `"CN=Contoso Ltd"`).
    pub publisher: String,
    /// 4-part MSIX version (`major.minor.patch.rev`, e.g. from [`semver_to_msix_version`]).
    pub version: String,
    /// Processor architecture (`x64`, `arm64`, `x86`, or `neutral`; Rust arch names are normalized).
    pub processor_architecture: String,
    /// Check frequency in hours (`0..=255`, default `24`).
    pub hours_between_checks: u32,
    /// Show prompt when update is available on launch (default `false`).
    pub show_prompt: bool,
    /// Block launch until update completes when mandatory (default `false`).
    pub update_blocks_activation: bool,
}

/// Converts a SemVer string (`"1.2.3-beta.1"`) into a 4-part MSIX version (`"1.2.3.0"`).
#[must_use]
pub fn semver_to_msix_version(semver: &str) -> String {
    let core = semver.split(['-', '+']).next().unwrap_or_default();
    let mut parts: Vec<u16> = core
        .split('.')
        .filter_map(|p| p.parse::<u16>().ok())
        .take(4)
        .collect();
    parts.resize(4, 0);
    parts
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// Normalizes a Rust/CLI architecture string to its MSIX `ProcessorArchitecture` spelling.
#[must_use]
pub fn normalize_msix_arch(arch: &str) -> &'static str {
    let t = arch.trim();
    if t.eq_ignore_ascii_case("x86_64")
        || t.eq_ignore_ascii_case("x64")
        || t.eq_ignore_ascii_case("amd64")
    {
        "x64"
    } else if t.eq_ignore_ascii_case("aarch64") || t.eq_ignore_ascii_case("arm64") {
        "arm64"
    } else if t.eq_ignore_ascii_case("x86")
        || t.eq_ignore_ascii_case("i686")
        || t.eq_ignore_ascii_case("win32")
    {
        "x86"
    } else {
        "neutral"
    }
}

fn validate_http_uri(field: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| {
            format!("invalid {field} '{trimmed}' (expected https:// or http:// URL)")
        })?;
    if rest.is_empty()
        || rest.starts_with('/')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "invalid {field} '{trimmed}' (must include a host and contain no whitespace or control characters)"
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_four_part_version(version: &str) -> Result<(), String> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 4
        || parts.iter().any(|p| {
            p.is_empty()
                || !p.bytes().all(|b| b.is_ascii_digit())
                || p.parse::<u16>().is_err()
        })
    {
        return Err(format!(
            "invalid Windows MSIX/AppInstaller version '{version}' (expected 4-part u16 version like '1.2.3.0')"
        ));
    }
    Ok(())
}

/// Renders a validated, strictly XML-escaped Windows MSIX `.appinstaller` XML document
/// (`appinstaller/2018` schema).
pub fn render_appinstaller_xml(opts: &AppInstallerXmlOptions) -> Result<String, String> {
    let uri = validate_http_uri("appinstaller_uri", &opts.appinstaller_uri)?;
    let msix_uri = validate_http_uri("msix_uri", &opts.msix_uri)?;
    validate_four_part_version(opts.version.trim())?;

    let id_name = opts.identity_name.trim();
    if id_name.is_empty() || id_name.chars().any(char::is_control) {
        return Err("invalid MSIX Identity Name for .appinstaller XML".to_owned());
    }
    let publisher = opts.publisher.trim();
    if !publisher.starts_with("CN=")
        || publisher.len() <= 3
        || publisher.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid MSIX Identity Publisher '{publisher}' for .appinstaller XML (expected 'CN=...')"
        ));
    }
    if opts.hours_between_checks > 255 {
        return Err(format!(
            "appinstaller hours_between_checks {} exceeds Windows MSIX maximum of 255",
            opts.hours_between_checks
        ));
    }

    let arch = normalize_msix_arch(&opts.processor_architecture);
    let version = opts.version.trim();

    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <AppInstaller\n\
         \x20 xmlns=\"http://schemas.microsoft.com/appx/appinstaller/2018\"\n\
         \x20 Version=\"{ver}\"\n\
         \x20 Uri=\"{uri}\">\n\
         \x20 <MainPackage\n\
         \x20   Name=\"{name}\"\n\
         \x20   Publisher=\"{pub_dn}\"\n\
         \x20   Version=\"{ver}\"\n\
         \x20   ProcessorArchitecture=\"{arch}\"\n\
         \x20   Uri=\"{msix_uri}\" />\n\
         \x20 <UpdateSettings>\n\
         \x20   <OnLaunch HoursBetweenUpdateChecks=\"{hours}\" ShowPrompt=\"{show_prompt}\" UpdateBlocksActivation=\"{blocks}\" />\n\
         \x20 </UpdateSettings>\n\
         </AppInstaller>\n",
        ver = xml_escape(version),
        uri = xml_escape(&uri),
        name = xml_escape(id_name),
        pub_dn = xml_escape(publisher),
        arch = xml_escape(arch),
        msix_uri = xml_escape(&msix_uri),
        hours = opts.hours_between_checks,
        show_prompt = if opts.show_prompt { "true" } else { "false" },
        blocks = if opts.update_blocks_activation { "true" } else { "false" },
    ))
}

/// Single precached asset entry inside `sw-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwPrecacheEntry {
    /// Root-relative or absolute asset URL (e.g. `"/index.html"`).
    pub url: String,
    /// Lowercase 64-character SHA-256 hex digest of the file bytes.
    pub sha256: String,
    /// Exact asset byte size.
    pub size_bytes: u64,
    /// Short 16-character revision prefix derived from `sha256`.
    pub revision: String,
}

/// Unified, deterministic Web Service Worker `sw-manifest.json` emitted by both
/// `nv package -t web` and `nv release manifest --sw-manifest`, matching
/// `packages/modules/updater/web/js/host.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwManifest {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Application SemVer version string.
    pub version: String,
    /// Deterministic 64-char SHA-256 revision digest across the precache inventory.
    pub revision: String,
    /// Deterministic 64-char SHA-256 revision digest over code files (`.wasm`, `.js`, `.mjs`,
    /// `.html`) only — embedded in `sw.js` so code updates trigger SW replacement while
    /// static-asset-only updates preserve `sw_hash` identically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_revision: Option<String>,
    /// Deterministic Service Worker cache storage name (`<cache_prefix>-<short_revision>`).
    pub cache_name: String,
    /// Service Worker caching strategy (`stale-while-revalidate`, `cache-first`, `network-first`).
    pub strategy: String,
    /// SHA-256 digest of the WebAssembly bundle (`.wasm` files), if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_hash: Option<String>,
    /// SHA-256 digest of the generated Service Worker script (`sw.js`), if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sw_hash: Option<String>,
    /// SHA-256 digest of static assets / `assets.nvmanifest`, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets_hash: Option<String>,
    /// Public URL of the binary `NVAM0001` asset manifest (`*.nvmanifest`), if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets_manifest_url: Option<String>,
    /// Deterministically sorted precache asset entries.
    pub precache: Vec<SwPrecacheEntry>,
}

impl SwManifest {
    /// Recovers the cache prefix embedded in [`Self::cache_name`].
    #[must_use]
    pub fn cache_prefix(&self) -> &str {
        let rev_prefix = &self.revision[..12.min(self.revision.len())];
        let suffix_len = 1 + rev_prefix.len();
        if self.cache_name.len() > suffix_len
            && self.cache_name.ends_with(rev_prefix)
            && self.cache_name.as_bytes()[self.cache_name.len() - suffix_len] == b'-'
        {
            &self.cache_name[..self.cache_name.len() - suffix_len]
        } else {
            &self.cache_name
        }
    }
}

/// Resolves the canonical Service Worker cache prefix from an explicit override or
/// deterministically from `app_id`, ensuring `nv package -t web` (`sw.js`) and
/// `nv release manifest --sw-manifest` (`sw-manifest.json`) always agree on the exact prefix.
#[must_use]
pub fn resolve_sw_cache_prefix(explicit_prefix: Option<&str>, app_id: Option<&str>) -> String {
    if let Some(prefix) = explicit_prefix.map(str::trim).filter(|s| !s.is_empty()) {
        return prefix.to_owned();
    }
    if let Some(id) = app_id.map(str::trim).filter(|s| !s.is_empty()) {
        let slug: String = id
            .bytes()
            .map(|b| {
                if b.is_ascii_uppercase() {
                    (b + 32) as char
                } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                    b as char
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = slug.trim_matches('-');
        if !trimmed.is_empty() {
            return format!("nv-{trimmed}");
        }
    }
    "nv-pwa".to_owned()
}

/// Returns `true` when `rel_path` should be excluded from the Service Worker precache list
/// (hosting config, compressed sidecars, detached signatures, `sw.js`, and `sw-manifest.json`).
#[must_use]
pub fn should_exclude_from_sw_precache(rel_path: &str) -> bool {
    if rel_path == SW_SCRIPT_FILENAME
        || rel_path == SW_MANIFEST_FILENAME
        || rel_path == "_headers"
        || rel_path == "_redirects"
        || rel_path == "vercel.json"
        || rel_path == "netlify.toml"
        || rel_path == "firebase.json"
        || rel_path.starts_with(".well-known/")
        || rel_path.split('/').any(|seg| seg.starts_with('.'))
    {
        return true;
    }
    ends_with_ci(rel_path, ".br")
        || ends_with_ci(rel_path, ".gz")
        || ends_with_ci(rel_path, ".zst")
        || ends_with_ci(rel_path, ".dcb")
        || ends_with_ci(rel_path, ".sig")
}

fn url_path_without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn ends_with_ci(haystack: &str, suffix: &str) -> bool {
    let Some(start) = haystack.len().checked_sub(suffix.len()) else {
        return false;
    };
    haystack.is_char_boundary(start) && haystack[start..].eq_ignore_ascii_case(suffix)
}

/// Returns `true` ONLY for content-addressed or content-hashed PWA assets that are safe to serve
/// with long-lived `Cache-Control: public, max-age=31536000, immutable`.
///
/// Mutable web entrypoints (`index.html`, `sw.js`, `sw-manifest.json`, `nv_updater_config.json`,
/// `assets.nvmanifest`, unhashed `*.js`/`*.wasm`, etc.) ALWAYS return `false` so CDNs/S3 serve
/// `Cache-Control: no-cache`.
#[must_use]
pub fn is_immutable_pwa_asset(rel_path: &str) -> bool {
    let clean = rel_path.trim().trim_start_matches('/');
    if clean.is_empty() {
        return false;
    }
    let filename = clean.rsplit('/').next().unwrap_or(clean);
    if filename.eq_ignore_ascii_case(SW_SCRIPT_FILENAME)
        || filename.eq_ignore_ascii_case(SW_MANIFEST_FILENAME)
        || filename.eq_ignore_ascii_case("index.html")
        || ends_with_ci(filename, ".html")
        || ends_with_ci(filename, ".htm")
        || filename.eq_ignore_ascii_case("manifest.webmanifest")
        || filename.eq_ignore_ascii_case("manifest.json")
        || filename.eq_ignore_ascii_case("nv_updater_config.json")
        || filename.eq_ignore_ascii_case("assets.nvmanifest")
        || filename.eq_ignore_ascii_case("assets.manifest.json")
        || filename.eq_ignore_ascii_case("_headers")
        || filename.eq_ignore_ascii_case("_redirects")
        || filename.eq_ignore_ascii_case("robots.txt")
    {
        return false;
    }
    // 1. Content-addressed SHA-256 directory segment (e.g. `assets/<64-hex>/logo.png`).
    if clean.split('/').any(nativeview_hash::is_sha256_hex) {
        return true;
    }
    // 2. Content-hashed filename stem (e.g. `app.a1b2c3d4.wasm`, `bundle-0123456789abcdef.js`).
    let stem = filename.rsplit_once('.').map(|(s, _)| s).unwrap_or(filename);
    stem.split(['.', '-'])
        .skip(1)
        .any(|tok| {
            (8..=64).contains(&tok.len())
                && tok.bytes().all(|b| b.is_ascii_hexdigit())
                && tok.bytes().any(|b| b.is_ascii_digit())
        })
}

/// Builds a unified [`SwManifest`] from a sorted or unsorted list of [`SwPrecacheEntry`] items,
/// computing deterministic `revision`, `cache_name`, `wasm_hash`, `assets_hash`, and
/// `assets_manifest_url` matching `packages/modules/updater/web/js/host.js`.
#[must_use]
pub fn build_sw_manifest_from_precache(
    version: &str,
    strategy: &str,
    cache_prefix: &str,
    mut precache: Vec<SwPrecacheEntry>,
    sw_hash: Option<String>,
) -> SwManifest {
    precache.sort_by(|a, b| a.url.cmp(&b.url));

    let eff_strategy = if strategy.trim().is_empty() {
        DEFAULT_SW_STRATEGY
    } else {
        strategy.trim()
    };
    let eff_prefix = if cache_prefix.trim().is_empty() {
        "nv-sw"
    } else {
        cache_prefix.trim()
    };

    let mut rev_input = format!("v1\0{version}\0{eff_strategy}\0{eff_prefix}\0");
    let mut code_rev_input = String::new();
    let mut wasm_entries: Vec<&SwPrecacheEntry> = Vec::new();
    let mut nvmanifest_entry: Option<&SwPrecacheEntry> = None;
    let mut static_asset_entries: Vec<&SwPrecacheEntry> = Vec::new();

    for entry in &precache {
        rev_input.push_str(&entry.url);
        rev_input.push('\0');
        rev_input.push_str(&entry.sha256);
        rev_input.push('\n');

        let path = url_path_without_query(&entry.url);
        let is_code_file = ends_with_ci(path, ".wasm")
            || ends_with_ci(path, ".js")
            || ends_with_ci(path, ".mjs")
            || ends_with_ci(path, ".html")
            || ends_with_ci(path, ".htm");
        if is_code_file {
            code_rev_input.push_str(&entry.url);
            code_rev_input.push('\0');
            code_rev_input.push_str(&entry.sha256);
            code_rev_input.push('\n');
        }
        if ends_with_ci(path, ".wasm") {
            wasm_entries.push(entry);
        } else if ends_with_ci(path, ".nvmanifest") {
            let prefer = nvmanifest_entry.is_none()
                || ends_with_ci(path, "/assets.nvmanifest")
                || path.eq_ignore_ascii_case("assets.nvmanifest");
            if prefer {
                nvmanifest_entry = Some(entry);
            }
        } else if !is_code_file {
            static_asset_entries.push(entry);
        }
    }

    let code_revision = (!code_rev_input.is_empty()).then(|| sha256_bytes_hex(code_rev_input.as_bytes()));

    let wasm_hash = match wasm_entries.as_slice() {
        [] => None,
        [only] => Some(only.sha256.clone()),
        many => {
            let mut buf = String::new();
            for e in many {
                buf.push_str(&e.url);
                buf.push('\0');
                buf.push_str(&e.sha256);
                buf.push('\n');
            }
            Some(sha256_bytes_hex(buf.as_bytes()))
        }
    };

    let (assets_manifest_url, assets_hash) = if let Some(nv) = nvmanifest_entry {
        (Some(nv.url.clone()), Some(nv.sha256.clone()))
    } else if !static_asset_entries.is_empty() {
        let mut buf = String::new();
        for e in &static_asset_entries {
            buf.push_str(&e.url);
            buf.push('\0');
            buf.push_str(&e.sha256);
            buf.push('\n');
        }
        (None, Some(sha256_bytes_hex(buf.as_bytes())))
    } else {
        (None, None)
    };

    let revision = sha256_bytes_hex(rev_input.as_bytes());
    let cache_name = format!("{eff_prefix}-{}", &revision[..12]);

    SwManifest {
        schema_version: SW_MANIFEST_SCHEMA_VERSION,
        version: version.to_owned(),
        revision,
        code_revision,
        cache_name,
        strategy: eff_strategy.to_owned(),
        wasm_hash,
        sw_hash,
        assets_hash,
        assets_manifest_url,
        precache,
    }
}

/// Builds a deterministic unified [`SwManifest`] by recursively scanning `web_dir` (hashing
/// `sw.js` into `sw_hash` when present while excluding it and `sw-manifest.json` from `precache`).
pub fn build_sw_manifest_from_dir(
    web_dir: &Path,
    version: &str,
    strategy: &str,
    base_url: &str,
    cache_prefix: &str,
) -> Result<SwManifest, String> {
    if !web_dir.is_dir() {
        return Err(format!("web bundle directory not found: '{}'", web_dir.display()));
    }
    let mut files = Vec::new();
    collect_web_files_recursive(web_dir, web_dir, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("web bundle directory '{}' contains no files", web_dir.display()));
    }

    let sw_js_path = web_dir.join(SW_SCRIPT_FILENAME);
    let sw_hash = if sw_js_path.is_file() {
        Some(sha256_file_hex(&sw_js_path).map_err(|e| e.to_string())?.0)
    } else {
        None
    };

    let base = base_url.trim_end_matches('/');
    let mut precache = Vec::with_capacity(files.len());
    for (rel, full_path) in files {
        let (sha256, size_bytes) = sha256_file_hex(&full_path).map_err(|e| e.to_string())?;
        let url = if base.is_empty() {
            format!("/{}", rel.trim_start_matches('/'))
        } else {
            format!("{base}/{}", rel.trim_start_matches('/'))
        };
        precache.push(SwPrecacheEntry {
            url,
            revision: sha256[..16].to_owned(),
            sha256,
            size_bytes,
        });
    }

    Ok(build_sw_manifest_from_precache(version, strategy, cache_prefix, precache, sw_hash))
}

fn collect_web_files_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let mut children: Vec<PathBuf> = fs::read_dir(current)
        .map_err(|e| format!("failed to read '{}': {e}", current.display()))?
        .map(|entry| {
            entry
                .map(|e| e.path())
                .map_err(|e| format!("failed iterating '{}': {e}", current.display()))
        })
        .collect::<Result<_, _>>()?;
    children.sort();

    for path in children {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_web_files_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| format!("failed to relativize '{}': {e}", path.display()))?;
            let rel_str = rel
                .components()
                .map(|c| {
                    c.as_os_str()
                        .to_str()
                        .ok_or_else(|| format!("non-UTF-8 web asset path '{}'", rel.display()))
                })
                .collect::<Result<Vec<_>, _>>()?
                .join("/");
            if should_exclude_from_sw_precache(&rel_str) {
                continue;
            }
            out.push((rel_str, path));
        }
    }
    Ok(())
}
