//! Declarative `[updater]`, `[updater.ota]`, and `[android.updater]` sections of
//! `nativeview.toml` (`#[serde(deny_unknown_fields)]`).
//!
//! Only Ed25519 **public** keys (`pubkey` / `pubkeys`) and non-secret metadata live in
//! `nativeview.toml`. Private signing keys and passwords are referenced strictly via validated
//! `*_env` environment variable names.

use std::collections::BTreeMap;

use base64::Engine as _;
use serde::Deserialize;

use super::validate::{validate_env_var_name, validate_http_url, validate_non_empty_label};
use super::ManifestError;

/// Default release/update channel when `[updater].channel` is omitted.
pub const DEFAULT_UPDATER_CHANNEL: &str = "stable";
/// Default consecutive boot failures before OTA automatically rolls back to the prior slot.
pub const DEFAULT_OTA_MAX_BOOT_ATTEMPTS: u32 = 2;

/// Android binary update distribution channel declared in `[android.updater].distribution`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AndroidUpdaterDistribution {
    /// Google Play distribution (default): uses Play In-App Updates and forbids
    /// `android.permission.REQUEST_INSTALL_PACKAGES`.
    #[default]
    Play,
    /// Direct non-Play APK sideloading distribution: permits `REQUEST_INSTALL_PACKAGES`.
    Direct,
}

impl AndroidUpdaterDistribution {
    /// Parses an `[android.updater].distribution` value (`"play"` or `"direct"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("play") {
            Ok(Self::Play)
        } else if trimmed.eq_ignore_ascii_case("direct") {
            Ok(Self::Direct)
        } else {
            Err(ManifestError::InvalidField {
                field: "android.updater.distribution",
                reason: format!(
                    "invalid distribution '{raw}' (expected one of: play, direct)"
                ),
            })
        }
    }

    /// Returns the canonical lowercase spelling (`"play"` or `"direct"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Direct => "direct",
        }
    }
}

/// `[android.updater]` section controlling Play Store vs. direct APK update policy.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AndroidUpdaterSection {
    /// Distribution channel (`Play` default, or `Direct`).
    pub distribution: AndroidUpdaterDistribution,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAndroidUpdaterSection {
    distribution: Option<String>,
}

pub(super) fn parse_android_updater_section(
    raw: RawAndroidUpdaterSection,
) -> Result<AndroidUpdaterSection, ManifestError> {
    let distribution = match raw.distribution.as_deref() {
        Some(v) => AndroidUpdaterDistribution::parse(v)?,
        None => AndroidUpdaterDistribution::Play,
    };
    Ok(AndroidUpdaterSection { distribution })
}

/// `[updater.ota]` section configuring signed WASM + `NVAM0001` asset over-the-air updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdaterOtaSection {
    /// Enable signed WASM + asset OTA updates (default `false`).
    pub enabled: bool,
    /// Manifest endpoint URLs (supporting `{{channel}}`, `{{target}}`, `{{arch}}` placeholders).
    pub endpoints: Vec<String>,
    /// Optional channel override (falls back to `[updater].channel`).
    pub channel: Option<String>,
    /// Boot attempts allowed on a pending slot before automatic rollback (default `2`, range `1..=10`).
    pub max_boot_attempts: u32,
    /// Include `NVAM0001` static asset pack deltas/manifests in OTA updates (default `true`).
    pub include_assets: bool,
    /// Allow live hot-swap via `snapshot_state()` / `restore_state()` without cold restart (default `true`).
    pub hot_swap: bool,
}

impl Default for UpdaterOtaSection {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoints: Vec::new(),
            channel: None,
            max_boot_attempts: DEFAULT_OTA_MAX_BOOT_ATTEMPTS,
            include_assets: true,
            hot_swap: true,
        }
    }
}

/// `[updater]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdaterSection {
    /// Enable the built-in self-updater / update feed generation (default `false`).
    pub enabled: bool,
    /// Single base64-encoded 32-byte raw Ed25519 public key for manifest verification.
    pub pubkey: Option<String>,
    /// Multi-key rotation map (`key_id -> base64-encoded 32-byte raw Ed25519 public key`).
    pub pubkeys: BTreeMap<String, String>,
    /// Env var holding a base64-encoded Ed25519 public key (for CI/local overrides).
    pub pubkey_env: Option<String>,
    /// Env var holding the PKCS#8 Ed25519 private key PEM/DER used by `nv release sign`.
    pub private_key_env: Option<String>,
    /// Optional env var holding the private key passphrase.
    pub private_key_password_env: Option<String>,
    /// Release manifest endpoint URLs (e.g. `https://example.com/releases/{{channel}}/latest.json`).
    pub endpoints: Vec<String>,
    /// Release channel name (default `"stable"`).
    pub channel: String,
    /// Optional monotonic native build sequence number embedded into `nv_updater_config.json`
    /// (defaults to `1` when omitted).
    pub native_sequence: Option<u64>,
    /// Emit and consume `.nvdelta` zstd binary delta patches (default `true`).
    pub delta: bool,
    /// Emit Sparkle 2-compatible `appcast.xml` feed on macOS releases (default `false`).
    pub sparkle: bool,
    /// Public HTTPS URL of the Sparkle `appcast.xml` feed (for `SUFeedURL` in `Info.plist`).
    pub sparkle_feed_url: Option<String>,
    /// Emit Windows MSIX `.appinstaller` XML alongside `.msix` releases (default `false`).
    pub appinstaller: bool,
    /// Signed WASM + asset OTA configuration (`[updater.ota]`).
    pub ota: UpdaterOtaSection,
}

impl Default for UpdaterSection {
    fn default() -> Self {
        Self {
            enabled: false,
            pubkey: None,
            pubkeys: BTreeMap::new(),
            pubkey_env: None,
            private_key_env: None,
            private_key_password_env: None,
            endpoints: Vec::new(),
            channel: DEFAULT_UPDATER_CHANNEL.to_owned(),
            native_sequence: None,
            delta: true,
            sparkle: false,
            sparkle_feed_url: None,
            appinstaller: false,
            ota: UpdaterOtaSection::default(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUpdaterOtaSection {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    endpoints: Vec<String>,
    channel: Option<String>,
    max_boot_attempts: Option<u32>,
    include_assets: Option<bool>,
    hot_swap: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawUpdaterSection {
    #[serde(default)]
    enabled: bool,
    pubkey: Option<String>,
    #[serde(default)]
    pubkeys: BTreeMap<String, String>,
    pubkey_env: Option<String>,
    private_key_env: Option<String>,
    private_key_password_env: Option<String>,
    #[serde(default)]
    endpoints: Vec<String>,
    channel: Option<String>,
    native_sequence: Option<u64>,
    delta: Option<bool>,
    #[serde(default)]
    sparkle: bool,
    sparkle_feed_url: Option<String>,
    #[serde(default)]
    appinstaller: bool,
    #[serde(default)]
    ota: RawUpdaterOtaSection,
}

fn validate_channel_name(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || trimmed.starts_with('.')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid channel '{trimmed}' (expected [A-Za-z0-9._-] without leading '.')"
            ),
        });
    }
    Ok(trimmed)
}

fn validate_key_id(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid key_id '{trimmed}' (expected ASCII [A-Za-z0-9._-])"),
        });
    }
    Ok(trimmed)
}

fn validate_ed25519_pubkey_base64(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    if trimmed.contains("PRIVATE KEY") {
        return Err(ManifestError::InvalidField {
            field,
            reason: "private key material must never be stored in nativeview.toml; use private_key_env instead".to_owned(),
        });
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&trimmed)
        .map_err(|e| ManifestError::InvalidField {
            field,
            reason: format!("invalid base64 Ed25519 public key: {e}"),
        })?;
    if decoded.len() != 32 {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "Ed25519 public key must decode to exactly 32 raw bytes (got {} bytes)",
                decoded.len()
            ),
        });
    }
    Ok(trimmed)
}

fn validate_endpoint_list(
    field: &'static str,
    raw: Vec<String>,
) -> Result<Vec<String>, ManifestError> {
    let mut out = Vec::with_capacity(raw.len());
    for url in raw {
        let clean = validate_http_url(field, &url)?;
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    Ok(out)
}

pub(super) fn parse_updater_section(
    raw: Option<RawUpdaterSection>,
) -> Result<UpdaterSection, ManifestError> {
    let Some(raw) = raw else {
        return Ok(UpdaterSection::default());
    };

    let pubkey = raw
        .pubkey
        .as_deref()
        .map(|v| validate_ed25519_pubkey_base64("updater.pubkey", v))
        .transpose()?;

    let mut pubkeys = BTreeMap::new();
    for (k, v) in raw.pubkeys {
        let key_id = validate_key_id("updater.pubkeys", &k)?;
        let key_b64 = validate_ed25519_pubkey_base64("updater.pubkeys", &v)?;
        pubkeys.insert(key_id, key_b64);
    }

    let max_boot_attempts = raw.ota.max_boot_attempts.unwrap_or(DEFAULT_OTA_MAX_BOOT_ATTEMPTS);
    if !(1..=10).contains(&max_boot_attempts) {
        return Err(ManifestError::InvalidField {
            field: "updater.ota.max_boot_attempts",
            reason: format!("must be in range 1..=10 (got {max_boot_attempts})"),
        });
    }

    let ota = UpdaterOtaSection {
        enabled: raw.ota.enabled,
        endpoints: validate_endpoint_list("updater.ota.endpoints", raw.ota.endpoints)?,
        channel: raw
            .ota
            .channel
            .as_deref()
            .map(|v| validate_channel_name("updater.ota.channel", v))
            .transpose()?,
        max_boot_attempts,
        include_assets: raw.ota.include_assets.unwrap_or(true),
        hot_swap: raw.ota.hot_swap.unwrap_or(true),
    };

    if let Some(seq) = raw.native_sequence
        && seq == 0
    {
        return Err(ManifestError::InvalidField {
            field: "updater.native_sequence",
            reason: "must be >= 1".to_owned(),
        });
    }

    Ok(UpdaterSection {
        enabled: raw.enabled,
        pubkey,
        pubkeys,
        pubkey_env: raw
            .pubkey_env
            .as_deref()
            .map(|v| validate_env_var_name("updater.pubkey_env", v))
            .transpose()?,
        private_key_env: raw
            .private_key_env
            .as_deref()
            .map(|v| validate_env_var_name("updater.private_key_env", v))
            .transpose()?,
        private_key_password_env: raw
            .private_key_password_env
            .as_deref()
            .map(|v| validate_env_var_name("updater.private_key_password_env", v))
            .transpose()?,
        endpoints: validate_endpoint_list("updater.endpoints", raw.endpoints)?,
        channel: match raw.channel.as_deref() {
            Some(v) => validate_channel_name("updater.channel", v)?,
            None => DEFAULT_UPDATER_CHANNEL.to_owned(),
        },
        native_sequence: raw.native_sequence,
        delta: raw.delta.unwrap_or(true),
        sparkle: raw.sparkle,
        sparkle_feed_url: raw
            .sparkle_feed_url
            .as_deref()
            .map(|v| validate_http_url("updater.sparkle_feed_url", v))
            .transpose()?,
        appinstaller: raw.appinstaller,
        ota,
    })
}
