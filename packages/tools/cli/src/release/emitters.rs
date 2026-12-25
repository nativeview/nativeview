//! Auxiliary release feed emitters: Windows MSIX `.appinstaller` XML and Web Service Worker
//! `sw-manifest.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_codegen::xml_escape;
use serde::{Deserialize, Serialize};

use super::crypto::{sha256_bytes_hex, sha256_file_hex};

/// Inputs for rendering a Windows MSIX `.appinstaller` XML auto-update descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInstallerXmlOptions {
    /// Public HTTPS URI where the `.appinstaller` XML itself is hosted.
    pub appinstaller_uri: String,
    /// Public HTTPS URI of the `.msix` package.
    pub msix_uri: String,
    /// MSIX package `<Identity Name="...">` (e.g. `"Contoso.MyApp"`).
    pub identity_name: String,
    /// MSIX package `<Identity Publisher="...">` (e.g. `"CN=Contoso Ltd"`).
    pub publisher: String,
    /// Application SemVer (converted to 4-part MSIX version `major.minor.patch.0`).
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
    match arch.trim().to_ascii_lowercase().as_str() {
        "x86_64" | "x64" | "amd64" => "x64",
        "aarch64" | "arm64" => "arm64",
        "x86" | "i686" | "win32" => "x86",
        _ => "neutral",
    }
}

/// Renders a Windows MSIX `.appinstaller` XML document (`appinstaller/2018` schema).
pub fn render_appinstaller_xml(opts: &AppInstallerXmlOptions) -> Result<String, String> {
    if opts.hours_between_checks > 255 {
        return Err(format!(
            "appinstaller hours_between_checks {} exceeds Windows MSIX maximum of 255",
            opts.hours_between_checks
        ));
    }
    for (label, val) in [
        ("appinstaller_uri", &opts.appinstaller_uri),
        ("msix_uri", &opts.msix_uri),
        ("identity_name", &opts.identity_name),
        ("publisher", &opts.publisher),
    ] {
        if val.trim().is_empty() {
            return Err(format!("appinstaller `{label}` must not be empty"));
        }
    }

    let msix_version = semver_to_msix_version(&opts.version);
    let arch = normalize_msix_arch(&opts.processor_architecture);
    let mut on_launch_attrs = format!("HoursBetweenUpdateChecks=\"{}\"", opts.hours_between_checks);
    if opts.show_prompt {
        on_launch_attrs.push_str(" ShowPrompt=\"true\"");
    }
    if opts.update_blocks_activation {
        on_launch_attrs.push_str(" UpdateBlocksActivation=\"true\"");
    }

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
         \x20   <OnLaunch {on_launch_attrs} />\n\
         \x20 </UpdateSettings>\n\
         </AppInstaller>\n",
        ver = xml_escape(&msix_version),
        uri = xml_escape(opts.appinstaller_uri.trim()),
        name = xml_escape(opts.identity_name.trim()),
        pub_dn = xml_escape(opts.publisher.trim()),
        arch = xml_escape(arch),
        msix_uri = xml_escape(opts.msix_uri.trim()),
    ))
}

/// One content-hashed asset entry in a Web Service Worker `sw-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwManifestAsset {
    /// Lowercase 64-char SHA-256 hex digest of the file.
    pub sha256: String,
    /// Exact byte length of the file.
    pub size_bytes: u64,
    /// Public URL path or absolute URL.
    pub url: String,
}

/// Deterministic Web Service Worker `sw-manifest.json` consumed by `web/js/host.js` for
/// cache-busting and ETag-free diff updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwManifest {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Application SemVer version string.
    pub version: String,
    /// Monotonic release sequence number.
    pub sequence: u64,
    /// Release channel (e.g. `"stable"`).
    pub channel: String,
    /// Deterministic cache storage key (`<prefix>-<version>-<short_digest>`).
    pub cache_key: String,
    /// Publication Unix timestamp in seconds.
    pub published_at: u64,
    /// Sorted map of relative web asset path -> [`SwManifestAsset`].
    pub assets: BTreeMap<String, SwManifestAsset>,
}

/// Builds a deterministic [`SwManifest`] by recursively scanning `web_dir` (skipping hidden files
/// and `sw-manifest.json` itself).
pub fn build_sw_manifest_from_dir(
    web_dir: &Path,
    version: &str,
    sequence: u64,
    channel: &str,
    base_url: &str,
    cache_prefix: &str,
    published_at: u64,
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

    let base = base_url.trim_end_matches('/');
    let mut assets = BTreeMap::new();
    let mut fingerprint_input = String::new();
    for (rel, full_path) in files {
        let (sha256, size_bytes) = sha256_file_hex(&full_path).map_err(|e| e.to_string())?;
        fingerprint_input.push_str(&rel);
        fingerprint_input.push(':');
        fingerprint_input.push_str(&sha256);
        fingerprint_input.push('\n');
        let url = if base.is_empty() {
            format!("/{rel}")
        } else {
            format!("{base}/{rel}")
        };
        assets.insert(rel, SwManifestAsset { sha256, size_bytes, url });
    }

    let short_hash = &sha256_bytes_hex(fingerprint_input.as_bytes())[..12];
    let prefix = if cache_prefix.trim().is_empty() { "nv-sw" } else { cache_prefix.trim() };
    let cache_key = format!("{prefix}-{version}-{short_hash}");

    Ok(SwManifest {
        schema_version: 1,
        version: version.to_owned(),
        sequence,
        channel: channel.to_owned(),
        cache_key,
        published_at,
        assets,
    })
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
        if name.starts_with('.') || name == "sw-manifest.json" || name.ends_with(".sig") {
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
            out.push((rel_str, path));
        }
    }
    Ok(())
}
