//! Declarative `[deploy]` and `[deploy.{github,s3,apple,google_play,microsoft_store}]` sections of
//! `nativeview.toml` (`#[serde(deny_unknown_fields)]`).
//!
//! All credentials, tokens, service-account keys, and private/personal endpoints are referenced
//! strictly via validated `*_env` environment variable names — zero raw secrets or personal
//! endpoints may appear in `nativeview.toml`.

use serde::Deserialize;

use super::validate::{validate_env_var_name, validate_non_empty_label, validate_rel_asset_path};
use super::ManifestError;

/// Default git tag prefix for GitHub Releases (`"v"`).
pub const DEFAULT_GITHUB_TAG_PREFIX: &str = "v";
/// Default Google Play release track (`"internal"`).
pub const DEFAULT_GOOGLE_PLAY_TRACK: &str = "internal";

/// Supported multi-channel deployment targets declared in `[deploy].channels`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeployChannel {
    /// GitHub Releases REST API (`github`).
    Github,
    /// S3-compatible object storage / Cloudflare R2 (`s3`).
    S3,
    /// Apple App Store Connect / TestFlight (`apple`).
    Apple,
    /// Google Play Android Publisher API v3 (`google-play`).
    GooglePlay,
    /// Microsoft Store Partner Center Submission API (`microsoft-store`).
    MicrosoftStore,
}

impl DeployChannel {
    /// Parses a `[deploy].channels` token.
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("github") {
            Ok(Self::Github)
        } else if trimmed.eq_ignore_ascii_case("s3") || trimmed.eq_ignore_ascii_case("r2") {
            Ok(Self::S3)
        } else if trimmed.eq_ignore_ascii_case("apple") || trimmed.eq_ignore_ascii_case("asc") {
            Ok(Self::Apple)
        } else if trimmed.eq_ignore_ascii_case("google-play")
            || trimmed.eq_ignore_ascii_case("google_play")
        {
            Ok(Self::GooglePlay)
        } else if trimmed.eq_ignore_ascii_case("microsoft-store")
            || trimmed.eq_ignore_ascii_case("microsoft_store")
        {
            Ok(Self::MicrosoftStore)
        } else {
            Err(ManifestError::InvalidField {
                field: "deploy.channels",
                reason: format!(
                    "unknown deploy channel '{raw}' (expected one of: github, s3, apple, google-play, microsoft-store)"
                ),
            })
        }
    }

    /// Returns the canonical kebab-case spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::S3 => "s3",
            Self::Apple => "apple",
            Self::GooglePlay => "google-play",
            Self::MicrosoftStore => "microsoft-store",
        }
    }
}

/// `[deploy.github]` configuration for GitHub Releases publishing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubDeploySection {
    /// Public `owner/repo` slug (optional if provided via `repo_env` / `GITHUB_REPOSITORY`).
    pub repo: Option<String>,
    /// Env var holding the `owner/repo` slug (default: `GITHUB_REPOSITORY`).
    pub repo_env: Option<String>,
    /// Env var holding the GitHub personal access or `GITHUB_TOKEN` bearer token.
    pub token_env: Option<String>,
    /// Optional env var holding a custom GitHub Enterprise REST API base URL.
    pub api_base_url_env: Option<String>,
    /// Keep the release in draft state instead of publishing immediately (default `false`).
    pub draft: bool,
    /// Mark the release as a prerelease (default `false`).
    pub prerelease: bool,
    /// Request GitHub auto-generated release notes (default `true`).
    pub generate_release_notes: bool,
    /// Git tag prefix prepended to the app version (default `"v"`).
    pub tag_prefix: String,
}

impl Default for GithubDeploySection {
    fn default() -> Self {
        Self {
            repo: None,
            repo_env: None,
            token_env: None,
            api_base_url_env: None,
            draft: false,
            prerelease: false,
            generate_release_notes: true,
            tag_prefix: DEFAULT_GITHUB_TAG_PREFIX.to_owned(),
        }
    }
}

/// `[deploy.s3]` configuration for S3 / Cloudflare R2 static release hosting.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct S3DeploySection {
    /// Env var holding the S3 / R2 bucket name.
    pub bucket_env: Option<String>,
    /// Env var holding the S3 / R2 endpoint URL.
    pub endpoint_env: Option<String>,
    /// Env var holding the AWS/S3 region (overrides `region` when set).
    pub region_env: Option<String>,
    /// Public AWS/S3 region identifier (e.g. `"auto"` or `"us-east-1"`).
    pub region: Option<String>,
    /// Optional object key prefix inside the bucket (e.g. `"releases/myapp"`).
    pub prefix: Option<String>,
    /// Env var holding the AWS Access Key ID.
    pub access_key_id_env: Option<String>,
    /// Env var holding the AWS Secret Access Key.
    pub secret_access_key_env: Option<String>,
    /// Optional env var holding temporary STS session token (`x-amz-security-token`).
    pub session_token_env: Option<String>,
    /// Use path-style S3 URLs (`<endpoint>/<bucket>/<key>`) instead of virtual-host style.
    pub path_style: bool,
    /// Optional `Cache-Control` header for immutable binary artifacts and deltas.
    pub cache_control_immutable: Option<String>,
    /// Optional `Cache-Control` header for mutable manifest files (`latest.json`, `appcast.xml`).
    pub cache_control_manifest: Option<String>,
}

/// `[deploy.apple]` configuration for App Store Connect / TestFlight uploads.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppleDeploySection {
    /// Env var holding the App Store Connect `.p8` API key file path.
    pub api_key_path_env: Option<String>,
    /// Env var holding the App Store Connect API Key ID.
    pub api_key_id_env: Option<String>,
    /// Env var holding the App Store Connect Issuer UUID.
    pub api_issuer_env: Option<String>,
    /// Upload build to TestFlight without submitting for App Review.
    pub testflight: bool,
    /// Submit uploaded build for App Store Review.
    pub submit_for_review: bool,
    /// Apple platforms to deploy (`ios`, `macos`).
    pub platforms: Vec<String>,
}

/// `[deploy.google_play]` configuration for Google Play Android Publisher API v3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GooglePlayDeploySection {
    /// Env var holding raw Google Play service account JSON credentials.
    pub service_account_json_env: Option<String>,
    /// Env var holding a file path to the Google Play service account JSON credentials.
    pub service_account_path_env: Option<String>,
    /// Target Play release track (default `"internal"`).
    pub track: String,
    /// Optional staged rollout percentage in basis points (`1..=10_000`, representing `(0.0, 1.0]`).
    pub rollout_bps: Option<u16>,
    /// Pass `changesNotSentForReview=true` on Edit commit (default `false`).
    pub changes_not_sent_for_review: bool,
    /// Create the Play release in `draft` status (default `false`).
    pub draft: bool,
}

impl Default for GooglePlayDeploySection {
    fn default() -> Self {
        Self {
            service_account_json_env: None,
            service_account_path_env: None,
            track: DEFAULT_GOOGLE_PLAY_TRACK.to_owned(),
            rollout_bps: None,
            changes_not_sent_for_review: false,
            draft: false,
        }
    }
}

impl GooglePlayDeploySection {
    /// Returns the staged rollout fraction in `(0.0, 1.0]` when configured.
    #[must_use]
    pub fn rollout_fraction(&self) -> Option<f64> {
        self.rollout_bps.map(|bps| f64::from(bps) / 10_000.0)
    }
}

/// `[deploy.microsoft_store]` configuration for Microsoft Partner Center Submission API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicrosoftStoreDeploySection {
    /// Env var holding the Entra ID tenant UUID.
    pub tenant_id_env: Option<String>,
    /// Env var holding the Entra ID application client ID.
    pub client_id_env: Option<String>,
    /// Env var holding the Entra ID client secret.
    pub client_secret_env: Option<String>,
    /// Env var holding the Partner Center Store application ID.
    pub app_id_env: Option<String>,
    /// Optional env var holding a Partner Center package flight ID.
    pub flight_id_env: Option<String>,
    /// Commit the submission after uploading packages (default `true`).
    pub commit: bool,
    /// Optional gradual rollout percentage in basis points (`1..=10_000`).
    pub rollout_bps: Option<u16>,
}

impl Default for MicrosoftStoreDeploySection {
    fn default() -> Self {
        Self {
            tenant_id_env: None,
            client_id_env: None,
            client_secret_env: None,
            app_id_env: None,
            flight_id_env: None,
            commit: true,
            rollout_bps: None,
        }
    }
}

impl MicrosoftStoreDeploySection {
    /// Returns the gradual rollout fraction in `(0.0, 1.0]` when configured.
    #[must_use]
    pub fn rollout_fraction(&self) -> Option<f64> {
        self.rollout_bps.map(|bps| f64::from(bps) / 10_000.0)
    }
}

/// Root `[deploy]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DeploySection {
    /// Ordered channels executed by `nv deploy all`.
    pub channels: Vec<DeployChannel>,
    /// Optional GitHub Releases deployment configuration.
    pub github: Option<GithubDeploySection>,
    /// Optional S3 / Cloudflare R2 deployment configuration.
    pub s3: Option<S3DeploySection>,
    /// Optional Apple App Store Connect deployment configuration.
    pub apple: Option<AppleDeploySection>,
    /// Optional Google Play deployment configuration.
    pub google_play: Option<GooglePlayDeploySection>,
    /// Optional Microsoft Store Partner Center deployment configuration.
    pub microsoft_store: Option<MicrosoftStoreDeploySection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawDeploySection {
    #[serde(default)]
    channels: Vec<String>,
    github: Option<RawGithubDeploySection>,
    s3: Option<RawS3DeploySection>,
    apple: Option<RawAppleDeploySection>,
    google_play: Option<RawGooglePlayDeploySection>,
    microsoft_store: Option<RawMicrosoftStoreDeploySection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGithubDeploySection {
    repo: Option<String>,
    repo_env: Option<String>,
    token_env: Option<String>,
    api_base_url_env: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    generate_release_notes: Option<bool>,
    tag_prefix: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawS3DeploySection {
    bucket_env: Option<String>,
    endpoint_env: Option<String>,
    region_env: Option<String>,
    region: Option<String>,
    prefix: Option<String>,
    access_key_id_env: Option<String>,
    secret_access_key_env: Option<String>,
    session_token_env: Option<String>,
    #[serde(default)]
    path_style: bool,
    cache_control_immutable: Option<String>,
    cache_control_manifest: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleDeploySection {
    api_key_path_env: Option<String>,
    api_key_id_env: Option<String>,
    api_issuer_env: Option<String>,
    #[serde(default)]
    testflight: bool,
    #[serde(default)]
    submit_for_review: bool,
    #[serde(default)]
    platforms: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGooglePlayDeploySection {
    service_account_json_env: Option<String>,
    service_account_path_env: Option<String>,
    track: Option<String>,
    rollout_fraction: Option<f64>,
    #[serde(default)]
    changes_not_sent_for_review: bool,
    #[serde(default)]
    draft: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMicrosoftStoreDeploySection {
    tenant_id_env: Option<String>,
    client_id_env: Option<String>,
    client_secret_env: Option<String>,
    app_id_env: Option<String>,
    flight_id_env: Option<String>,
    commit: Option<bool>,
    rollout_fraction: Option<f64>,
}

fn opt_env(field: &'static str, v: Option<String>) -> Result<Option<String>, ManifestError> {
    v.as_deref().map(|s| validate_env_var_name(field, s)).transpose()
}

fn opt_label(field: &'static str, v: Option<String>) -> Result<Option<String>, ManifestError> {
    v.as_deref().map(|s| validate_non_empty_label(field, s)).transpose()
}

fn validate_github_repo(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("deploy.github.repo", raw)?;
    let Some((owner, name)) = trimmed.split_once('/') else {
        return Err(ManifestError::InvalidField {
            field: "deploy.github.repo",
            reason: format!("expected 'owner/repo' slug, got '{trimmed}'"),
        });
    };
    let valid_part = |s: &str| {
        !s.is_empty()
            && !s.contains('/')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid_part(owner) || !valid_part(name) {
        return Err(ManifestError::InvalidField {
            field: "deploy.github.repo",
            reason: format!("invalid GitHub 'owner/repo' slug '{trimmed}'"),
        });
    }
    Ok(trimmed)
}

fn validate_rollout_bps(field: &'static str, raw: Option<f64>) -> Result<Option<u16>, ManifestError> {
    let Some(v) = raw else {
        return Ok(None);
    };
    if !v.is_finite() || v <= 0.0 || v > 1.0 {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("rollout_fraction must be in (0.0, 1.0], got {v}"),
        });
    }
    let bps = (v * 10_000.0).round() as u16;
    Ok(Some(bps.clamp(1, 10_000)))
}

fn validate_region(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("deploy.s3.region", raw)?;
    if !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(ManifestError::InvalidField {
            field: "deploy.s3.region",
            reason: format!("invalid S3 region '{trimmed}' (expected ASCII [A-Za-z0-9-])"),
        });
    }
    Ok(trimmed.chars().map(|c| c.to_ascii_lowercase()).collect())
}

fn validate_track(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("deploy.google_play.track", raw)?;
    if !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
        return Err(ManifestError::InvalidField {
            field: "deploy.google_play.track",
            reason: format!("invalid Play track '{trimmed}' (expected ASCII [A-Za-z0-9._-])"),
        });
    }
    Ok(trimmed)
}

pub(super) fn parse_deploy_section(
    raw: Option<RawDeploySection>,
) -> Result<DeploySection, ManifestError> {
    let Some(raw) = raw else {
        return Ok(DeploySection::default());
    };

    let mut channels = Vec::with_capacity(raw.channels.len());
    for ch in raw.channels {
        let parsed = DeployChannel::parse(&ch)?;
        if !channels.contains(&parsed) {
            channels.push(parsed);
        }
    }

    let github = match raw.github {
        Some(g) => {
            let tag_prefix = match g.tag_prefix.as_deref() {
                Some("") => String::new(),
                Some(v) => {
                    let clean = validate_non_empty_label("deploy.github.tag_prefix", v)?;
                    if clean.chars().any(char::is_whitespace) {
                        return Err(ManifestError::InvalidField {
                            field: "deploy.github.tag_prefix",
                            reason: "must not contain whitespace".to_owned(),
                        });
                    }
                    clean
                }
                None => DEFAULT_GITHUB_TAG_PREFIX.to_owned(),
            };
            Some(GithubDeploySection {
                repo: g.repo.as_deref().map(validate_github_repo).transpose()?,
                repo_env: opt_env("deploy.github.repo_env", g.repo_env)?,
                token_env: opt_env("deploy.github.token_env", g.token_env)?,
                api_base_url_env: opt_env("deploy.github.api_base_url_env", g.api_base_url_env)?,
                draft: g.draft,
                prerelease: g.prerelease,
                generate_release_notes: g.generate_release_notes.unwrap_or(true),
                tag_prefix,
            })
        }
        None => None,
    };

    let s3 = match raw.s3 {
        Some(s) => Some(S3DeploySection {
            bucket_env: opt_env("deploy.s3.bucket_env", s.bucket_env)?,
            endpoint_env: opt_env("deploy.s3.endpoint_env", s.endpoint_env)?,
            region_env: opt_env("deploy.s3.region_env", s.region_env)?,
            region: s.region.as_deref().map(validate_region).transpose()?,
            prefix: s
                .prefix
                .as_deref()
                .map(|v| validate_rel_asset_path("deploy.s3.prefix", v))
                .transpose()?,
            access_key_id_env: opt_env("deploy.s3.access_key_id_env", s.access_key_id_env)?,
            secret_access_key_env: opt_env(
                "deploy.s3.secret_access_key_env",
                s.secret_access_key_env,
            )?,
            session_token_env: opt_env("deploy.s3.session_token_env", s.session_token_env)?,
            path_style: s.path_style,
            cache_control_immutable: opt_label(
                "deploy.s3.cache_control_immutable",
                s.cache_control_immutable,
            )?,
            cache_control_manifest: opt_label(
                "deploy.s3.cache_control_manifest",
                s.cache_control_manifest,
            )?,
        }),
        None => None,
    };

    let apple = match raw.apple {
        Some(a) => {
            let mut platforms = Vec::with_capacity(a.platforms.len());
            for p in a.platforms {
                let clean = validate_non_empty_label("deploy.apple.platforms", &p)?;
                let canonical = if clean.eq_ignore_ascii_case("ios") {
                    "ios"
                } else if clean.eq_ignore_ascii_case("macos") {
                    "macos"
                } else {
                    return Err(ManifestError::InvalidField {
                        field: "deploy.apple.platforms",
                        reason: format!(
                            "unsupported Apple deploy platform '{clean}' (expected one of: ios, macos)"
                        ),
                    });
                };
                if !platforms.iter().any(|existing: &String| existing == canonical) {
                    platforms.push(canonical.to_owned());
                }
            }
            Some(AppleDeploySection {
                api_key_path_env: opt_env("deploy.apple.api_key_path_env", a.api_key_path_env)?,
                api_key_id_env: opt_env("deploy.apple.api_key_id_env", a.api_key_id_env)?,
                api_issuer_env: opt_env("deploy.apple.api_issuer_env", a.api_issuer_env)?,
                testflight: a.testflight,
                submit_for_review: a.submit_for_review,
                platforms,
            })
        }
        None => None,
    };

    let google_play = match raw.google_play {
        Some(gp) => Some(GooglePlayDeploySection {
            service_account_json_env: opt_env(
                "deploy.google_play.service_account_json_env",
                gp.service_account_json_env,
            )?,
            service_account_path_env: opt_env(
                "deploy.google_play.service_account_path_env",
                gp.service_account_path_env,
            )?,
            track: match gp.track.as_deref() {
                Some(t) => validate_track(t)?,
                None => DEFAULT_GOOGLE_PLAY_TRACK.to_owned(),
            },
            rollout_bps: validate_rollout_bps(
                "deploy.google_play.rollout_fraction",
                gp.rollout_fraction,
            )?,
            changes_not_sent_for_review: gp.changes_not_sent_for_review,
            draft: gp.draft,
        }),
        None => None,
    };

    let microsoft_store = match raw.microsoft_store {
        Some(ms) => Some(MicrosoftStoreDeploySection {
            tenant_id_env: opt_env("deploy.microsoft_store.tenant_id_env", ms.tenant_id_env)?,
            client_id_env: opt_env("deploy.microsoft_store.client_id_env", ms.client_id_env)?,
            client_secret_env: opt_env(
                "deploy.microsoft_store.client_secret_env",
                ms.client_secret_env,
            )?,
            app_id_env: opt_env("deploy.microsoft_store.app_id_env", ms.app_id_env)?,
            flight_id_env: opt_env("deploy.microsoft_store.flight_id_env", ms.flight_id_env)?,
            commit: ms.commit.unwrap_or(true),
            rollout_bps: validate_rollout_bps(
                "deploy.microsoft_store.rollout_fraction",
                ms.rollout_fraction,
            )?,
        }),
        None => None,
    };

    Ok(DeploySection { channels, github, s3, apple, google_play, microsoft_store })
}
