//! Shared universal packaging primitives (`PackageFormat`, `PackageArtifact`, `PackageManifest`)
//! and pure-Rust deterministic archives (`.tar.zst`, `.zip`, Unix `ar`, and `.nvdelta`).

#![allow(dead_code)]

pub(crate) mod archive;
mod delta;
mod zip;

use std::fs;
use std::path::{Path, PathBuf};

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
}
