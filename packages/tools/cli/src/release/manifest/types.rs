//! Wire types and CLI option/report structs for `nv release manifest`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::release::emitters::MsixPackageIdentity;
use crate::release::sign::PrivateKeySource;

/// Maximum serialized manifest byte length matching `nativeview_updater::policy::MAX_MANIFEST_BYTES`.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Default manifest expiration horizon in hours (7 days).
pub const DEFAULT_EXPIRES_HOURS: u64 = 168;

/// Outer signed JSON envelope matching `nativeview_updater::providers::manifest::parse_signed_envelope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedManifestEnvelope {
    /// Key identifier matched against trusted public keys for seamless key rotation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    /// Base64-encoded 64-byte Ed25519 signature over `domain || payload.as_bytes()`.
    pub signature: String,
    /// Exact UTF-8 JSON string of the signed inner manifest payload.
    pub payload: String,
}

/// One delta patch entry inside a platform entry of `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDeltaEntry {
    /// Public HTTPS download URL of the `.nvdelta` patch.
    pub url: String,
    /// Lowercase 64-char SHA-256 hex digest of the `.nvdelta` patch.
    pub sha256: String,
    /// Exact byte size of the `.nvdelta` patch.
    pub size_bytes: u64,
}

/// One platform target entry inside `latest.json`'s `platforms` map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePlatformEntry {
    /// Public HTTPS download URL of the full native package/archive.
    pub url: String,
    /// Lowercase 64-char SHA-256 hex digest of the artifact.
    pub sha256: String,
    /// Exact artifact byte size.
    pub size_bytes: u64,
    /// Explicit canonical payload format token (`"tar.zst"`, `"appimage"`, `"zip"`, `"dmg"`, etc.)
    /// consumed by `nativeview_updater::spec::PayloadFormat::resolve`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Optional map of `from_version -> delta patch metadata`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deltas: BTreeMap<String, NativeDeltaEntry>,
}

/// Inner JSON payload of `latest.json` (100% wire-compatible with `NvManifestProvider`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeManifestPayload {
    /// Release SemVer version string (e.g. `"1.2.0"`).
    pub version: String,
    /// Monotonic anti-downgrade sequence number.
    pub sequence: u64,
    /// Unix epoch expiration timestamp in seconds.
    pub expires_at: u64,
    /// Optional publication timestamp in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<u64>,
    /// Optional release channel (e.g. `"stable"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Optional human-readable release notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Whether users must install this release.
    #[serde(default)]
    pub mandatory: bool,
    /// Staged rollout percentage (`0..=100`).
    pub rollout_percent: u8,
    /// Deterministic map of canonical `<os>-<arch>` target -> platform artifact metadata.
    pub platforms: BTreeMap<String, NativePlatformEntry>,
}

/// Deserialized artifact record from `package-artifacts.json` (emitted by `nv package`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasePackageArtifact {
    /// Package format token (e.g. `"tar-zst"`, `"dmg"`, `"msix"`, `"appimage"`, `"zip"`).
    pub format: String,
    /// Target OS/platform token (e.g. `"macos"`, `"windows"`, `"linux"`, `"web"`).
    pub target: String,
    /// Architecture token (e.g. `"aarch64"`, `"arm64"`, `"x86_64"`, `"universal"`).
    pub arch: String,
    /// Path on disk (optional when consuming remote/relocated inventories).
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// Canonical artifact filename.
    pub filename: String,
    /// Lowercase 64-char SHA-256 hex digest.
    pub sha256: String,
    /// Exact artifact byte size.
    pub size_bytes: u64,
    /// Whether the artifact is already signed.
    #[serde(default)]
    pub signed: bool,
    /// Optional detached signature path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_path: Option<PathBuf>,
    /// Optional MIME content type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Optional resolved Windows MSIX `<Identity>` metadata persisted by `nv package`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msix_identity: Option<MsixPackageIdentity>,
}

/// Deserialized `package-artifacts.json` produced by `nv package`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasePackageManifest {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Application display name.
    pub app_name: String,
    /// Application reverse-DNS identifier.
    pub app_id: String,
    /// SemVer version string.
    pub version: String,
    /// Release channel.
    pub channel: String,
    /// Packaged deliverables.
    pub artifacts: Vec<ReleasePackageArtifact>,
}

/// Optional configuration for emitting a Sparkle 2 `appcast.xml` alongside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleEmitConfig {
    /// Destination path for `appcast.xml`.
    pub out: PathBuf,
    /// Optional feed `<title>` (defaults to `"<app_name> Releases"`).
    pub title: Option<String>,
    /// Optional feed `<link>` URL.
    pub link: Option<String>,
    /// Optional minimum macOS version (`<sparkle:minimumSystemVersion>`, e.g. `"13.0"`).
    pub minimum_system_version: Option<String>,
    /// Optional explicit Apple build number (`CFBundleVersion`) emitted in `<sparkle:version>`
    /// (falls back to `sequence` when omitted).
    pub build_number: Option<String>,
}

/// Optional configuration for emitting a Windows MSIX `.appinstaller` XML alongside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInstallerEmitConfig {
    /// Destination path for `<App>.appinstaller`.
    pub out: PathBuf,
    /// Public HTTPS URI where the `.appinstaller` XML is hosted (defaults to `<base_url>/<filename>`).
    pub appinstaller_uri: Option<String>,
    /// Optional explicit MSIX download URI (defaults to `<base_url>/<msix_filename>`).
    pub msix_uri: Option<String>,
    /// MSIX `<Identity Name="...">` (defaults to persisted `msix_identity.name` or `app_id`).
    pub identity_name: Option<String>,
    /// MSIX `<Identity Publisher="...">` (defaults to persisted `msix_identity.publisher`).
    pub publisher: Option<String>,
    /// Optional processor architecture selector (`x64`, `arm64`, `x86`, `neutral`) to disambiguate
    /// multi-architecture MSIX inventories.
    pub processor_architecture: Option<String>,
    /// Hours between update checks (`0..=255`, default `24`).
    pub hours_between_checks: u32,
}

/// Optional configuration for emitting Web `sw-manifest.json` alongside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwManifestEmitConfig {
    /// Destination path for `sw-manifest.json`.
    pub out: PathBuf,
    /// Directory containing built web bundle files.
    pub web_dir: PathBuf,
    /// Optional public base URL for web assets (defaults to manifest `base_url`).
    pub base_url: Option<String>,
    /// Optional Service Worker cache key prefix (defaults to `"nv-sw"`).
    pub cache_prefix: Option<String>,
}

/// Options for [`super::run_manifest`].
#[derive(Debug, Clone)]
pub struct ManifestOptions {
    /// One or more `package-artifacts.json` files (e.g. merged from a multi-OS CI matrix).
    pub package_manifests: Vec<PathBuf>,
    /// Optional directories containing packaged artifacts (when not using `package-artifacts.json`).
    pub artifact_dirs: Vec<PathBuf>,
    /// Release SemVer version (inferred from `package-artifacts.json` if omitted).
    pub version: Option<String>,
    /// Optional reverse-DNS application ID (inferred from `package-artifacts.json` when omitted).
    pub app_id: Option<String>,
    /// Monotonic anti-downgrade sequence number (`> 0`).
    pub sequence: u64,
    /// Release channel (defaults to `"stable"`).
    pub channel: Option<String>,
    /// Public HTTPS base URL where artifacts and deltas are hosted.
    pub base_url: String,
    /// Inline release notes string, or `@<path>` to load release notes from a file.
    pub notes: Option<String>,
    /// Staged rollout percentage (`0..=100`, default `100`).
    pub rollout_percent: u8,
    /// Whether this release is mandatory.
    pub mandatory: bool,
    /// Expiration horizon in hours from `published_at` (default [`DEFAULT_EXPIRES_HOURS`] = 168).
    pub expires_hours: u64,
    /// Optional explicit publication Unix timestamp in seconds (defaults to current time).
    pub published_at: Option<u64>,
    /// Optional explicit `key_id` for multi-key rotation (defaults to fingerprint derived from private key).
    pub key_id: Option<String>,
    /// Optional directory containing `.nvdelta` patches (and optional `delta-index.json`).
    pub delta_dir: Option<PathBuf>,
    /// Optional Ed25519 private signing key (when provided, emits a signed envelope).
    pub private_key: Option<PrivateKeySource>,
    /// Destination path for `latest.json`.
    pub out: PathBuf,
    /// Optional Sparkle 2 `appcast.xml` emission configuration.
    pub sparkle: Option<SparkleEmitConfig>,
    /// Optional Windows MSIX `.appinstaller` XML emission configuration.
    pub appinstaller: Option<AppInstallerEmitConfig>,
    /// Optional Web `sw-manifest.json` emission configuration.
    pub sw_manifest: Option<SwManifestEmitConfig>,
    /// Preview all outputs without writing any files to disk.
    pub dry_run: bool,
}

/// Structured summary returned by [`super::run_manifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestReport {
    /// Path to emitted `latest.json`.
    pub manifest_path: PathBuf,
    /// Exact UTF-8 bytes written (or planned under `dry_run`) for `latest.json`.
    pub manifest_json: String,
    /// Parsed inner payload embedded in `latest.json`.
    pub payload: NativeManifestPayload,
    /// Whether `latest.json` was cryptographically signed with Ed25519.
    pub signed: bool,
    /// Key identifier recorded in the signed envelope when signed.
    pub key_id: Option<String>,
    /// Path to emitted `appcast.xml` when requested.
    pub sparkle_path: Option<PathBuf>,
    /// Path to emitted `.appinstaller` XML when requested.
    pub appinstaller_path: Option<PathBuf>,
    /// Path to emitted `sw-manifest.json` when requested.
    pub sw_manifest_path: Option<PathBuf>,
    /// Whether `dry_run` suppressed filesystem writes.
    pub dry_run: bool,
}
