//! Shared universal packaging primitives (`PackageFormat`, `PackageArtifact`, `PackageManifest`)
//! and pure-Rust deterministic archives (`.tar.zst`, `.zip`, Unix `ar`, and `.nvdelta`).

#![allow(dead_code)]

pub(crate) mod android;
pub(crate) mod archive;
pub(crate) mod delta;
pub(crate) mod inventory;
pub(crate) mod ios;
pub(crate) mod ios_cloud_archive;
pub(crate) mod linux;
pub(crate) mod macos;
pub(crate) mod macos_universal;
pub(crate) mod updater_config;
pub(crate) mod web;
pub(crate) mod windows;
pub(crate) mod zip;

#[cfg(test)]
mod apple_tests;

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_cli::release::MsixPackageIdentity;
use nativeview_hash::hex_lower;
use ring::digest::{Context as Sha256Context, SHA256};
use serde::{Deserialize, Serialize};

/// Canonical filename of the artifact inventory emitted into every packaging output directory.
pub(crate) const PACKAGE_ARTIFACTS_FILENAME: &str = "package-artifacts.json";
/// Current schema version of [`PackageManifest`].
pub(crate) const PACKAGE_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Supported distributable package formats across all 6 target platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PackageFormat {
    /// macOS `.app` application bundle.
    App,
    /// macOS `.dmg` disk image.
    Dmg,
    /// macOS `.pkg` installer package.
    Pkg,
    /// Compressed `.tar.zst` tarball (macOS, Linux, Web).
    #[serde(alias = "tar.zst")]
    TarZst,
    /// Windows `.msix` package.
    Msix,
    /// Windows `.appinstaller` XML auto-update descriptor.
    #[serde(rename = "appinstaller")]
    AppInstaller,
    /// Portable `.zip` archive (Windows, Web).
    Zip,
    /// Windows `.exe` self-extracting / NSIS / Inno installer.
    #[serde(alias = "exe")]
    ExeInstaller,
    /// Linux `.AppImage` bundle.
    #[serde(rename = "appimage")]
    AppImage,
    /// Debian/Ubuntu `.deb` package.
    Deb,
    /// Fedora/RHEL/SUSE `.rpm` package.
    Rpm,
    /// Android `.apk` package.
    Apk,
    /// Android `.aab` Play App Bundle.
    Aab,
    /// iOS `.xcarchive` archive bundle.
    Xcarchive,
    /// iOS `.ipa` distributable archive.
    Ipa,
    /// iOS Simulator `.app.zip` archive.
    SimZip,
    /// Production Web PWA directory / bundle.
    Pwa,
    /// Web Manifest V3 browser extension bundle.
    Extension,
    /// Web Service Worker `sw-manifest.json` asset manifest.
    SwManifest,
}

impl PackageFormat {
    /// Parses a CLI or manifest format token into a [`PackageFormat`].
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("app") {
            Ok(Self::App)
        } else if trimmed.eq_ignore_ascii_case("dmg") {
            Ok(Self::Dmg)
        } else if trimmed.eq_ignore_ascii_case("pkg") {
            Ok(Self::Pkg)
        } else if trimmed.eq_ignore_ascii_case("tar.zst") || trimmed.eq_ignore_ascii_case("tar-zst")
        {
            Ok(Self::TarZst)
        } else if trimmed.eq_ignore_ascii_case("msix") {
            Ok(Self::Msix)
        } else if trimmed.eq_ignore_ascii_case("appinstaller") {
            Ok(Self::AppInstaller)
        } else if trimmed.eq_ignore_ascii_case("zip") {
            Ok(Self::Zip)
        } else if trimmed.eq_ignore_ascii_case("exe")
            || trimmed.eq_ignore_ascii_case("exe-installer")
        {
            Ok(Self::ExeInstaller)
        } else if trimmed.eq_ignore_ascii_case("appimage") {
            Ok(Self::AppImage)
        } else if trimmed.eq_ignore_ascii_case("deb") {
            Ok(Self::Deb)
        } else if trimmed.eq_ignore_ascii_case("rpm") {
            Ok(Self::Rpm)
        } else if trimmed.eq_ignore_ascii_case("apk") {
            Ok(Self::Apk)
        } else if trimmed.eq_ignore_ascii_case("aab") {
            Ok(Self::Aab)
        } else if trimmed.eq_ignore_ascii_case("xcarchive") {
            Ok(Self::Xcarchive)
        } else if trimmed.eq_ignore_ascii_case("ipa") {
            Ok(Self::Ipa)
        } else if trimmed.eq_ignore_ascii_case("sim-zip") {
            Ok(Self::SimZip)
        } else if trimmed.eq_ignore_ascii_case("pwa") {
            Ok(Self::Pwa)
        } else if trimmed.eq_ignore_ascii_case("extension") {
            Ok(Self::Extension)
        } else if trimmed.eq_ignore_ascii_case("sw-manifest") {
            Ok(Self::SwManifest)
        } else {
            Err(format!("unknown package format '{trimmed}'"))
        }
    }

    /// Canonical kebab-case identifier string.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Dmg => "dmg",
            Self::Pkg => "pkg",
            Self::TarZst => "tar-zst",
            Self::Msix => "msix",
            Self::AppInstaller => "appinstaller",
            Self::Zip => "zip",
            Self::ExeInstaller => "exe-installer",
            Self::AppImage => "appimage",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Apk => "apk",
            Self::Aab => "aab",
            Self::Xcarchive => "xcarchive",
            Self::Ipa => "ipa",
            Self::SimZip => "sim-zip",
            Self::Pwa => "pwa",
            Self::Extension => "extension",
            Self::SwManifest => "sw-manifest",
        }
    }

    /// Canonical file extension (including leading `.`) for file-based package artifacts.
    #[must_use]
    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::App => ".app",
            Self::Dmg => ".dmg",
            Self::Pkg => ".pkg",
            Self::TarZst => ".tar.zst",
            Self::Msix => ".msix",
            Self::AppInstaller => ".appinstaller",
            Self::Zip => ".zip",
            Self::ExeInstaller => ".exe",
            Self::AppImage => ".AppImage",
            Self::Deb => ".deb",
            Self::Rpm => ".rpm",
            Self::Apk => ".apk",
            Self::Aab => ".aab",
            Self::Xcarchive => ".xcarchive",
            Self::Ipa => ".ipa",
            Self::SimZip => ".app.zip",
            Self::Pwa => "",
            Self::Extension => "",
            Self::SwManifest => ".json",
        }
    }

    /// Canonical MIME content type for HTTP/CDN uploads (directory bundles return `None`).
    #[must_use]
    pub(crate) const fn content_type(self) -> Option<&'static str> {
        match self {
            Self::Dmg => Some("application/x-apple-diskimage"),
            Self::Pkg | Self::Ipa | Self::Msix | Self::ExeInstaller | Self::AppImage => {
                Some("application/octet-stream")
            }
            Self::TarZst => Some("application/zstd"),
            Self::Zip | Self::SimZip => Some("application/zip"),
            Self::AppInstaller => Some("application/appinstaller"),
            Self::Deb => Some("application/vnd.debian.binary-package"),
            Self::Rpm => Some("application/x-rpm"),
            Self::Apk => Some("application/vnd.android.package-archive"),
            Self::Aab => Some("application/octet-stream"),
            Self::SwManifest => Some("application/json"),
            Self::App | Self::Xcarchive | Self::Pwa | Self::Extension => None,
        }
    }
}

/// Resolves the canonical artifact filename stem (`[package].artifact_name` or resolved executable).
#[must_use]
pub(crate) fn resolved_artifact_stem(manifest: &NvManifest, info: &ManifestAppInfo) -> String {
    manifest
        .package
        .artifact_name
        .clone()
        .unwrap_or_else(|| manifest.resolved_executable(info))
}

fn hash_dir_deterministic(root: &Path) -> Result<(String, u64), String> {
    let mut entries = Vec::new();
    archive::collect_dir_entries_recursive(root, root, &mut entries)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut ctx = Sha256Context::new(&SHA256);
    let mut total_bytes: u64 = 0;
    for entry in entries {
        ctx.update(&(entry.path.len() as u64).to_le_bytes());
        ctx.update(entry.path.as_bytes());
        ctx.update(&entry.mode.to_le_bytes());
        match entry.kind {
            archive::ArchiveEntryKind::Directory => ctx.update(&[0]),
            archive::ArchiveEntryKind::Symlink(target) => {
                ctx.update(&[1]);
                ctx.update(&(target.len() as u64).to_le_bytes());
                ctx.update(target.as_bytes());
            }
            archive::ArchiveEntryKind::File(bytes) => {
                ctx.update(&[2]);
                ctx.update(&(bytes.len() as u64).to_le_bytes());
                ctx.update(&bytes);
                total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            }
        }
    }
    Ok((hex_lower(ctx.finish().as_ref()), total_bytes))
}

/// Metadata for a single packaged deliverable emitted by `nv package`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PackageArtifact {
    /// Distributable artifact format.
    pub format: PackageFormat,
    /// Target OS/platform token (e.g. `"macos"`, `"windows"`, `"linux"`, `"android"`, `"ios"`, `"web"`).
    pub target: String,
    /// Target CPU/runtime architecture (e.g. `"aarch64"`, `"x86_64"`, `"universal"`, `"arm64-v8a"`, `"wasm32"`).
    pub arch: String,
    /// Path to the packaged artifact on disk.
    pub path: PathBuf,
    /// Canonical artifact filename for uploads and release manifests.
    pub filename: String,
    /// Lowercase 64-character SHA-256 hex digest of the artifact file.
    pub sha256: String,
    /// Exact artifact size in bytes.
    pub size_bytes: u64,
    /// Whether the artifact was signed with a release signing identity.
    #[serde(default)]
    pub signed: bool,
    /// Optional path to a detached signature file (e.g. `.asc` / `.sig`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_path: Option<PathBuf>,
    /// Optional MIME content type for HTTP uploads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Optional resolved Windows MSIX `<Identity>` metadata for `.msix`/`.msixbundle` artifacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msix_identity: Option<MsixPackageIdentity>,
}

impl PackageArtifact {
    /// Builds a [`PackageArtifact`] by computing the exact SHA-256 hex digest and byte size of a
    /// packaged file or directory bundle (`.app`, `.xcarchive`) on disk.
    pub(crate) fn from_path(
        format: PackageFormat,
        target: impl Into<String>,
        arch: impl Into<String>,
        path: &Path,
        signed: bool,
        signature_path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let meta = fs::metadata(path)
            .map_err(|e| format!("failed to stat artifact '{}': {e}", path.display()))?;
        let (sha256, size_bytes) = if meta.is_dir() {
            hash_dir_deterministic(path)?
        } else {
            crate::release::crypto::sha256_file_hex(path).map_err(|e| e.to_string())?
        };
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("invalid artifact filename '{}'", path.display()))?
            .to_owned();
        Ok(Self {
            format,
            target: target.into(),
            arch: arch.into(),
            path: path.to_path_buf(),
            filename,
            sha256,
            size_bytes,
            signed,
            signature_path,
            content_type: format.content_type().map(str::to_owned),
            msix_identity: None,
        })
    }

    /// Attaches resolved Windows MSIX `<Identity>` metadata to this artifact record.
    #[must_use]
    pub(crate) fn with_msix_identity(mut self, identity: MsixPackageIdentity) -> Self {
        self.msix_identity = Some(identity);
        self
    }

    /// Constructs a [`PackageArtifact`] from a packaged file on disk with an explicit optional
    /// MIME content type override.
    pub(crate) fn from_file(
        format: PackageFormat,
        target: impl Into<String>,
        arch: impl Into<String>,
        path: &Path,
        signed: bool,
        signature_path: Option<PathBuf>,
        content_type: Option<&str>,
    ) -> Result<Self, String> {
        let mut artifact =
            Self::from_path(format, target, arch, path, signed, signature_path)?;
        if let Some(ct) = content_type {
            artifact.content_type = Some(ct.to_owned());
        }
        Ok(artifact)
    }
}

/// Top-level `package-artifacts.json` inventory produced by `nv package` and consumed by
/// `nv release` and `nv deploy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PackageManifest {
    /// Manifest format version (always [`PACKAGE_MANIFEST_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Application display name.
    pub app_name: String,
    /// Application reverse-DNS identifier.
    pub app_id: String,
    /// Application SemVer version string.
    pub version: String,
    /// Release channel (e.g. `"stable"`, `"beta"`).
    pub channel: String,
    /// Ordered list of packaged artifacts.
    pub artifacts: Vec<PackageArtifact>,
}

impl PackageManifest {
    /// Creates an empty [`PackageManifest`] with the current schema version.
    #[must_use]
    pub(crate) fn new(
        app_name: impl Into<String>,
        app_id: impl Into<String>,
        version: impl Into<String>,
        channel: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: PACKAGE_MANIFEST_SCHEMA_VERSION,
            app_name: app_name.into(),
            app_id: app_id.into(),
            version: version.into(),
            channel: channel.into(),
            artifacts: Vec::new(),
        }
    }

    /// Reads and validates a `package-artifacts.json` file from `path`.
    pub(crate) fn read_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let manifest: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid package manifest '{}': {e}", path.display()))?;
        if manifest.schema_version != PACKAGE_MANIFEST_SCHEMA_VERSION {
            return Err(format!(
                "unsupported package-artifacts.json schema_version {} (expected {})",
                manifest.schema_version, PACKAGE_MANIFEST_SCHEMA_VERSION
            ));
        }
        Ok(manifest)
    }

    /// Writes `package-artifacts.json` atomically to `path` (pretty JSON with trailing newline).
    pub(crate) fn write_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        let mut json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize package manifest: {e}"))?;
        json.push('\n');
        let tmp_path = path.with_extension("json.tmp");
        fs::write(&tmp_path, json.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", tmp_path.display()))?;
        fs::rename(&tmp_path, path)
            .map_err(|e| format!("failed to move '{}' to '{}': {e}", tmp_path.display(), path.display()))
    }

    /// Inserts or replaces an artifact matching `(format, target, arch, filename)`.
    pub(crate) fn upsert_artifact(&mut self, artifact: PackageArtifact) {
        if let Some(existing) = self.artifacts.iter_mut().find(|a| {
            a.format == artifact.format
                && a.target == artifact.target
                && a.arch == artifact.arch
                && a.filename == artifact.filename
        }) {
            *existing = artifact;
        } else {
            self.artifacts.push(artifact);
        }
    }

    /// Reads an existing `<out_dir>/package-artifacts.json` when it matches the same app/version/
    /// channel, merges `artifacts`, and writes it back atomically.
    pub(crate) fn upsert_and_write(
        out_dir: &Path,
        app_name: &str,
        app_id: &str,
        version: &str,
        channel: &str,
        artifacts: &[PackageArtifact],
    ) -> Result<PathBuf, String> {
        let manifest_path = out_dir.join(PACKAGE_ARTIFACTS_FILENAME);
        let mut manifest = if manifest_path.is_file() {
            match Self::read_file(&manifest_path) {
                Ok(existing)
                    if existing.app_id == app_id
                        && existing.version == version
                        && existing.channel == channel =>
                {
                    existing
                }
                _ => Self::new(app_name, app_id, version, channel),
            }
        } else {
            Self::new(app_name, app_id, version, channel)
        };
        manifest.app_name = app_name.to_owned();
        for artifact in artifacts {
            manifest.upsert_artifact(artifact.clone());
        }
        manifest.write_file(&manifest_path)?;
        Ok(manifest_path)
    }
}
