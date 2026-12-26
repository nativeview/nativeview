//! Multi-channel deployment orchestration (`nv deploy`) across GitHub Releases, S3/R2,
//! Apple App Store Connect, Google Play Android Publisher API v3, Microsoft Store Partner Center,
//! and GitHub Actions CI workflow scaffolding (`nv deploy init`).
//!
//! Security & streaming guarantees:
//! - Zero hardcoded credentials, tokens, or personal endpoints.
//! - Every secret is resolved via [`EnvLookup`] into a [`SecretValue`], passed strictly via
//!   [`HttpRequest::secret_header`] (delivered over `curl --config -` stdin, never on `argv`),
//!   and scrubbed from error messages and dry-run plans.
//! - Binary artifacts stream from disk via [`crate::net::HttpBody::File`] with constant memory.

#![allow(dead_code)]

pub(crate) mod apple;
pub(crate) mod github;
pub(crate) mod google_play;
pub(crate) mod init;
pub(crate) mod microsoft_store;
pub(crate) mod s3;

#[cfg(test)]
mod github_tests;
#[cfg(test)]
mod s3_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use nativeview_cli::manifest::{DeployChannel, NvManifest};

use crate::build::package::{PackageFormat, PackageManifest, PACKAGE_ARTIFACTS_FILENAME};
use crate::net::{
    send_with_retry, EnvLookup, HttpRequest, HttpResponse, HttpTransport, RetryPolicy, SecretValue,
};
use crate::release::{sha256_file_hex, ReleasePublicationPlan, RELEASE_PLAN_FILENAME};

pub(crate) use google_play::PlayReleaseStatus;

/// Single packaged or release-feed artifact ready to deploy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeployArtifact {
    /// Absolute or workspace-relative path to the file on disk.
    pub path: PathBuf,
    /// Canonical upload filename (no directory separators).
    pub filename: String,
    /// Optional target platform label (`"macos"`, `"windows"`, `"linux"`, `"android"`, `"ios"`, `"web"`).
    pub target: Option<String>,
    /// Optional architecture label (`"aarch64"`, `"x86_64"`, `"universal"`, `"arm64-v8a"`).
    pub arch: Option<String>,
    /// MIME content type for HTTP uploads.
    pub content_type: String,
    /// `true` for mutable release feed manifests (`latest.json`, `ota-manifest.json`,
    /// `appcast.xml`, `*.appinstaller`, `sw-manifest.json`) that must be uploaded LAST on S3/R2.
    pub is_mutable_feed: bool,
    /// Optional explicit S3/R2 object key override (relative to bucket prefix).
    pub object_key: Option<String>,
}

impl DeployArtifact {
    /// Builds a [`DeployArtifact`] from a file path, inferring MIME type and mutability.
    pub(crate) fn from_path(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("artifact path has no valid filename: '{}'", path.display()))?
            .to_owned();
        let content_type = infer_content_type(&filename).to_owned();
        let is_mutable_feed = is_mutable_feed_filename(&filename);
        let target = infer_target_from_filename(&filename).map(str::to_owned);
        Ok(Self {
            path,
            filename,
            target,
            arch: None,
            content_type,
            is_mutable_feed,
            object_key: None,
        })
    }

    /// Attaches an explicit target label (e.g. `"ios"`, `"macos"`, `"android"`).
    #[must_use]
    pub(crate) fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Attaches an explicit S3/R2 relative object key override.
    #[must_use]
    pub(crate) fn with_object_key(mut self, key: impl Into<String>) -> Self {
        self.object_key = Some(key.into());
        self
    }
}

/// Inputs shared by every [`DeployProvider`] implementation.
#[derive(Debug, Clone)]
pub(crate) struct DeployOptions {
    /// Parsed `nativeview.toml` manifest containing `[deploy]`.
    pub manifest: NvManifest,
    /// Reverse-DNS application identifier (Apple bundle ID / Android package name).
    pub app_id: String,
    /// Human-readable application display name.
    pub app_name: String,
    /// Application SemVer version string (e.g. `"1.2.3"` or `"1.2.3-beta.1"`).
    pub version: String,
    /// Optional platform build number (e.g. `"42"` for Apple `CFBundleVersion`).
    pub build_number: Option<String>,
    /// Release channel name (e.g. `"stable"`, `"beta"`).
    pub channel: String,
    /// Artifacts to upload or submit.
    pub artifacts: Vec<DeployArtifact>,
    /// When `true`, plan actions without performing any network or store mutations.
    pub dry_run: bool,
    /// Optional CLI `--draft` override (GitHub Releases / Google Play).
    pub draft_override: Option<bool>,
    /// Explicit typed Google Play release status override (`completed`, `draft`, `inProgress`, `halted`).
    pub play_status_override: Option<PlayReleaseStatus>,
    /// Explicit existing Google Play version codes targeted when halting (`--status halted`).
    pub play_version_codes: Vec<i64>,
    /// When `true`, upload Microsoft Store submission packages without committing.
    pub no_commit: bool,
    /// When `true`, delete an existing pending Microsoft Store submission before creating a new one
    /// (default `false`: preserve existing pending submissions).
    pub replace_pending: bool,
    /// When `true` (default), replace colliding GitHub release assets idempotently.
    pub clobber: bool,
    /// Optional plain release notes text.
    pub release_notes: Option<String>,
    /// Optional BCP-47 localized release notes (e.g. `"en-US" => "Bug fixes"`).
    pub localized_release_notes: BTreeMap<String, String>,
    /// HTTP retry policy for idempotent requests.
    pub retry_policy: RetryPolicy,
    /// Optional per-request HTTP timeout override.
    pub timeout: Option<Duration>,
}

impl DeployOptions {
    /// Creates [`DeployOptions`] with sensible defaults (`clobber = true`, `dry_run = false`).
    #[must_use]
    pub(crate) fn new(
        manifest: NvManifest,
        app_id: impl Into<String>,
        app_name: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            manifest,
            app_id: app_id.into(),
            app_name: app_name.into(),
            version: version.into(),
            build_number: None,
            channel: "stable".to_owned(),
            artifacts: Vec::new(),
            dry_run: false,
            draft_override: None,
            play_status_override: None,
            play_version_codes: Vec::new(),
            no_commit: false,
            replace_pending: false,
            clobber: true,
            release_notes: None,
            localized_release_notes: BTreeMap::new(),
            retry_policy: RetryPolicy::default(),
            timeout: None,
        }
    }
}

/// Strictly redacted dry-run execution plan produced by a [`DeployProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeployPlan {
    /// Channel this plan targets.
    pub channel: DeployChannel,
    /// One-line summary of the planned deployment.
    pub summary: String,
    /// Ordered, human-readable actions (zero raw secret values).
    pub actions: Vec<String>,
}

/// Result returned by a [`DeployProvider`] after planning or executing a deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeployOutcome {
    /// Channel that was deployed.
    pub channel: DeployChannel,
    /// Whether this outcome came from a `--dry-run` plan.
    pub dry_run: bool,
    /// Uploaded artifact names, object keys, or URLs.
    pub uploaded: Vec<String>,
    /// Public release or console URL when available.
    pub release_url: Option<String>,
    /// External provider identifier (GitHub release ID, ASC submission ID, Play edit ID, MS submission ID).
    pub external_id: Option<String>,
    /// Supplemental informational notes or planned dry-run actions.
    pub notes: Vec<String>,
}

/// Pluggable deployment channel provider.
pub(crate) trait DeployProvider {
    /// Channel enum handled by this provider.
    fn channel(&self) -> DeployChannel;

    /// Canonical kebab-case provider identifier.
    fn id(&self) -> &'static str {
        self.channel().as_str()
    }

    /// Validates configuration and produces a redacted dry-run plan without side effects.
    fn plan(&self, opts: &DeployOptions, env: &dyn EnvLookup) -> Result<DeployPlan, String>;

    /// Executes the deployment over `transport`.
    fn deploy(
        &self,
        opts: &DeployOptions,
        env: &dyn EnvLookup,
        transport: &mut dyn HttpTransport,
    ) -> Result<DeployOutcome, String>;
}

/// Orchestrates all channels declared in `[deploy].channels` in deterministic order using an
/// explicit provider registry (useful for testing and custom provider injection).
pub(crate) fn run_deploy_all(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
    providers: &[&dyn DeployProvider],
) -> Result<Vec<DeployOutcome>, String> {
    let channels = &opts.manifest.deploy.channels;
    if channels.is_empty() {
        return Err(
            "no deployment channels configured in [deploy].channels (add e.g. channels = [\"github\", \"s3\"] in nativeview.toml)"
                .to_owned(),
        );
    }

    let mut outcomes = Vec::with_capacity(channels.len());
    for &channel in channels {
        let provider = providers
            .iter()
            .copied()
            .find(|p| p.channel() == channel)
            .ok_or_else(|| format!("no deploy provider registered for channel '{}'", channel.as_str()))?;
        if opts.dry_run {
            let plan = provider.plan(opts, env)?;
            outcomes.push(DeployOutcome {
                channel,
                dry_run: true,
                uploaded: Vec::new(),
                release_url: None,
                external_id: None,
                notes: std::iter::once(plan.summary).chain(plan.actions).collect(),
            });
        } else {
            let outcome = provider.deploy(opts, env, transport)?;
            outcomes.push(outcome);
        }
    }
    Ok(outcomes)
}

/// Orchestrates `[deploy].channels` using all 5 built-in providers (GitHub, S3/R2, Apple,
/// Google Play, Microsoft Store).
pub(crate) fn run_deploy_all_default(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
) -> Result<Vec<DeployOutcome>, String> {
    let gh = github::GithubDeployProvider;
    let s3p = s3::S3DeployProvider::new();
    let ap = apple::AppleDeployProvider::new();
    let gp = google_play::GooglePlayDeployProvider::new();
    let ms = microsoft_store::MicrosoftStoreDeployProvider::new();
    let providers: [&dyn DeployProvider; 5] = [&gh, &s3p, &ap, &gp, &ms];
    run_deploy_all(opts, env, transport, &providers)
}

/// Discovers deployable artifacts from `artifacts_dir` in deterministic order.
///
/// When `package-artifacts.json` and/or `release-plan.json` is present, it is treated as the
/// authoritative inventory: EVERY registered file artifact MUST exist on disk and match its
/// SHA-256 and byte size (missing files fail loudly before any upload!), and `release-plan.json`
/// binds each file's exact S3/CDN `object_key` and immutability flag 1:1 with the emitted feeds.
pub(crate) fn collect_deploy_artifacts(artifacts_dir: &Path) -> Result<Vec<DeployArtifact>, String> {
    if !artifacts_dir.is_dir() {
        return Err(format!(
            "artifacts directory does not exist: '{}'",
            artifacts_dir.display()
        ));
    }

    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let manifest_path = artifacts_dir.join(PACKAGE_ARTIFACTS_FILENAME);
    let plan_path = artifacts_dir.join(RELEASE_PLAN_FILENAME);
    let has_authoritative_manifest = manifest_path.is_file();
    let release_plan = if plan_path.is_file() {
        Some(ReleasePublicationPlan::read_file(&plan_path)?)
    } else {
        None
    };

    if has_authoritative_manifest {
        let pkg = PackageManifest::read_file(&manifest_path)?;
        for art in pkg.artifacts {
            let is_dir_bundle = matches!(
                art.format,
                PackageFormat::App
                    | PackageFormat::Xcarchive
                    | PackageFormat::Pwa
                    | PackageFormat::Extension
            );
            let path = if art.path.is_file() {
                art.path
            } else {
                artifacts_dir.join(&art.filename)
            };
            if !path.is_file() {
                if is_dir_bundle {
                    continue;
                }
                return Err(format!(
                    "deploy artifact '{}' listed in '{}' is missing on disk (expected '{}')",
                    art.filename,
                    manifest_path.display(),
                    path.display()
                ));
            }
            if seen.insert(art.filename.clone()) {
                let (actual_sha, actual_size) = sha256_file_hex(&path).map_err(|e| {
                    format!("failed verifying deploy artifact '{}': {e}", path.display())
                })?;
                if actual_size != art.size_bytes || !actual_sha.eq_ignore_ascii_case(&art.sha256) {
                    return Err(format!(
                        "deploy artifact '{}' on disk does not match '{}' \
                         (expected size={} sha256={}, actual size={} sha256={})",
                        art.filename,
                        manifest_path.display(),
                        art.size_bytes,
                        art.sha256,
                        actual_size,
                        actual_sha
                    ));
                }
                let is_mutable_feed = is_mutable_feed_filename(&art.filename);
                let content_type = art
                    .content_type
                    .unwrap_or_else(|| infer_content_type(&art.filename).to_owned());
                out.push(DeployArtifact {
                    path,
                    filename: art.filename,
                    target: Some(art.target),
                    arch: Some(art.arch),
                    content_type,
                    is_mutable_feed,
                    object_key: None,
                });
            }
            if let Some(sig_path) = art.signature_path {
                let resolved_sig = if sig_path.is_file() {
                    sig_path
                } else if let Some(sig_name) = sig_path.file_name() {
                    artifacts_dir.join(sig_name)
                } else {
                    sig_path
                };
                if !resolved_sig.is_file() {
                    return Err(format!(
                        "signature file '{}' listed in '{}' is missing on disk",
                        resolved_sig.display(),
                        manifest_path.display()
                    ));
                }
                let sig_art = DeployArtifact::from_path(&resolved_sig)?;
                if seen.insert(sig_art.filename.clone()) {
                    out.push(sig_art);
                }
            }
        }
    }

    let mut dir_files: Vec<PathBuf> = fs::read_dir(artifacts_dir)
        .map_err(|e| format!("failed to read '{}': {e}", artifacts_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    dir_files.sort();

    for file_path in dir_files {
        let Some(name) = file_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == PACKAGE_ARTIFACTS_FILENAME
            || name == RELEASE_PLAN_FILENAME
            || name.starts_with('.')
            || ends_with_ignore_ascii_case(name, ".tmp")
            || ends_with_ignore_ascii_case(name, ".nvtmp")
        {
            continue;
        }
        if has_authoritative_manifest && !is_known_release_sidecar(name) {
            continue;
        }
        if seen.insert(name.to_owned()) {
            out.push(DeployArtifact::from_path(&file_path)?);
        }
    }

    // Bind exact object keys & verify digests for every file covered by `release-plan.json`.
    if let Some(ref plan) = release_plan {
        for entry in &plan.files {
            if let Some(existing) = out.iter_mut().find(|a| a.filename == entry.relative_path) {
                verify_planned_file(&existing.path, entry, &plan_path)?;
                existing.object_key = Some(entry.object_key.clone());
                existing.is_mutable_feed = !entry.immutable;
            } else {
                // Planned file may live under `artifacts_dir/<object_key>` or `artifacts_dir/<version>/<name>`.
                let rel_candidates = [
                    artifacts_dir.join(&entry.relative_path),
                    artifacts_dir.join(&entry.object_key),
                    artifacts_dir.join(&plan.version).join(&entry.relative_path),
                ];
                let Some(found) = rel_candidates.into_iter().find(|p| p.is_file()) else {
                    return Err(format!(
                        "planned artifact '{}' listed in '{}' is missing under '{}'",
                        entry.relative_path,
                        plan_path.display(),
                        artifacts_dir.display()
                    ));
                };
                verify_planned_file(&found, entry, &plan_path)?;
                let mut art = DeployArtifact::from_path(&found)?;
                art.object_key = Some(entry.object_key.clone());
                art.is_mutable_feed = !entry.immutable;
                if seen.insert(art.filename.clone()) {
                    out.push(art);
                }
            }
        }
    }

    out.sort_by(|a, b| a.filename.cmp(&b.filename));
    Ok(out)
}

fn verify_planned_file(
    path: &Path,
    entry: &crate::release::ReleasePublicationEntry,
    plan_path: &Path,
) -> Result<(), String> {
    let (actual_sha, actual_size) = sha256_file_hex(path)
        .map_err(|e| format!("failed verifying planned file '{}': {e}", path.display()))?;
    if actual_size != entry.size_bytes || !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
        return Err(format!(
            "planned artifact '{}' on disk does not match '{}' (expected size={} sha256={}, actual size={} sha256={})",
            entry.relative_path, plan_path.display(), entry.size_bytes, entry.sha256, actual_size, actual_sha
        ));
    }
    Ok(())
}

/// Returns `true` for explicitly recognized release sidecar files allowed alongside an
/// authoritative `package-artifacts.json` inventory during deployment.
#[must_use]
pub(crate) fn is_known_release_sidecar(filename: &str) -> bool {
    is_mutable_feed_filename(filename)
        || filename.eq_ignore_ascii_case("SHA256SUMS.txt")
        || ends_with_ignore_ascii_case(filename, ".sig")
        || ends_with_ignore_ascii_case(filename, ".nvdelta")
}

/// Zero-allocation ASCII case-insensitive suffix check (avoids allocating via `to_ascii_lowercase`).
#[must_use]
pub(crate) fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    let Some(start) = haystack.len().checked_sub(suffix.len()) else {
        return false;
    };
    haystack.is_char_boundary(start) && haystack[start..].eq_ignore_ascii_case(suffix)
}

/// Returns `true` for mutable release feed files that must be uploaded last on S3/R2 so clients
/// never observe a manifest referencing an artifact that has not yet finished uploading.
#[must_use]
pub(crate) fn is_mutable_feed_filename(filename: &str) -> bool {
    filename.eq_ignore_ascii_case("latest.json")
        || filename.eq_ignore_ascii_case("ota-manifest.json")
        || filename.eq_ignore_ascii_case("appcast.xml")
        || filename.eq_ignore_ascii_case("sw-manifest.json")
        || ends_with_ignore_ascii_case(filename, ".appinstaller")
}

/// Infers a standard MIME `Content-Type` from an artifact filename.
#[must_use]
pub(crate) fn infer_content_type(filename: &str) -> &'static str {
    const TABLE: &[(&str, &str)] = &[
        (".json", "application/json"),
        (".xml", "application/xml"),
        (".appinstaller", "application/xml"),
        (".txt", "text/plain; charset=utf-8"),
        (".sig", "text/plain; charset=utf-8"),
        (".asc", "text/plain; charset=utf-8"),
        (".zip", "application/zip"),
        (".dmg", "application/x-apple-diskimage"),
        (".apk", "application/vnd.android.package-archive"),
        (".deb", "application/vnd.debian.binary-package"),
        (".rpm", "application/x-rpm"),
        (".tar.zst", "application/zstd"),
        (".zst", "application/zstd"),
        (".tar.gz", "application/gzip"),
        (".tgz", "application/gzip"),
        (".msix", "application/msix"),
        (".msixbundle", "application/msix"),
    ];
    TABLE
        .iter()
        .find_map(|(ext, mime)| ends_with_ignore_ascii_case(filename, ext).then_some(*mime))
        .unwrap_or("application/octet-stream")
}

fn infer_target_from_filename(filename: &str) -> Option<&'static str> {
    const TABLE: &[(&str, &str)] = &[
        (".ipa", "ios"),
        (".pkg", "macos"),
        (".dmg", "macos"),
        (".aab", "android"),
        (".apk", "android"),
        (".msix", "windows"),
        (".msixbundle", "windows"),
        (".appinstaller", "windows"),
        (".exe", "windows"),
        (".appimage", "linux"),
        (".deb", "linux"),
        (".rpm", "linux"),
    ];
    TABLE
        .iter()
        .find_map(|(ext, target)| ends_with_ignore_ascii_case(filename, ext).then_some(*target))
}

/// Resolves a required secret from `primary_env` (if set in `nativeview.toml`) or `fallback_envs`.
pub(crate) fn resolve_secret_env(
    env: &dyn EnvLookup,
    primary_env: Option<&str>,
    fallback_envs: &[&str],
    label: &str,
) -> Result<SecretValue, String> {
    resolve_optional_secret_env(env, primary_env, fallback_envs).ok_or_else(|| {
        format!("missing required secret for {label}: set environment variable {}", format_env_candidates(primary_env, fallback_envs))
    })
}

/// Resolves an optional secret from `primary_env` or `fallback_envs`.
pub(crate) fn resolve_optional_secret_env(
    env: &dyn EnvLookup,
    primary_env: Option<&str>,
    fallback_envs: &[&str],
) -> Option<SecretValue> {
    primary_env
        .into_iter()
        .chain(fallback_envs.iter().copied())
        .find_map(|name| env.get_var(name).map(|val| SecretValue::new(name, val)))
}

/// Resolves a required non-secret string (such as a bucket name, endpoint, or app ID) from env.
pub(crate) fn resolve_non_secret_env(
    env: &dyn EnvLookup,
    primary_env: Option<&str>,
    fallback_envs: &[&str],
    label: &str,
) -> Result<String, String> {
    resolve_optional_non_secret_env(env, primary_env, fallback_envs)
        .map(|(_, val)| val)
        .ok_or_else(|| {
            format!("missing required configuration for {label}: set environment variable {}", format_env_candidates(primary_env, fallback_envs))
        })
}

/// Resolves an optional non-secret string and the environment variable name that supplied it.
pub(crate) fn resolve_optional_non_secret_env(
    env: &dyn EnvLookup,
    primary_env: Option<&str>,
    fallback_envs: &[&str],
) -> Option<(String, String)> {
    primary_env
        .into_iter()
        .chain(fallback_envs.iter().copied())
        .find_map(|name| env.get_var(name).map(|val| (name.to_owned(), val.trim().to_owned())))
}

fn format_env_candidates(primary: Option<&str>, fallbacks: &[&str]) -> String {
    let mut names = Vec::new();
    if let Some(p) = primary {
        names.push(p);
    }
    for &f in fallbacks {
        if !names.contains(&f) {
            names.push(f);
        }
    }
    names.join(" (or ") + &")".repeat(names.len().saturating_sub(1))
}

pub(crate) use crate::net::{
    redact_signed_url, sanitize_secrets, url_encode_component, url_encode_path_segments,
};

/// Sends `request` over `transport` with retries on 429/5xx (for idempotent requests) and scrubs
/// every provided secret from any transport error message.
pub(crate) fn send_deploy_request(
    transport: &mut dyn HttpTransport,
    request: &HttpRequest,
    policy: &RetryPolicy,
    secrets: &[&SecretValue],
) -> Result<HttpResponse, String> {
    let sleep_fn = |delay: Duration| {
        if !delay.is_zero() {
            thread::sleep(delay);
        }
    };
    send_with_retry(transport, request, policy, sleep_fn)
        .map_err(|e| sanitize_secrets(&e.to_string(), secrets))
}
