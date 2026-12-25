//! Tauri / `cargo-packager-updater` compatible `latest.json` [`UpdateProvider`].
//!
//! Allows applications migrating from Tauri to consume existing `latest.json` static feeds
//! directly through NativeView's pluggable SPI using `nativeview_codec::json::JsonScanner`.

use std::sync::Arc;

use nativeview_codec::base64;
use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind};

use crate::crypto::{TrustedPublicKey, validate_update_url, verify_ed25519_raw};
use crate::error::UpdaterError;
use crate::policy::MAX_MANIFEST_BYTES;
use crate::semver::SemVer;
use crate::spi::{CheckContext, FeedFetcher, ProviderCapabilities, UpdateProvider};
use crate::spec::{UpdateInfo, UpdateKind};

/// One platform entry inside a Tauri `latest.json` feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TauriPlatformEntry {
    /// Platform key (e.g. `"darwin-aarch64"`, `"windows-x86_64"`, `"linux-x86_64"`).
    pub target: String,
    /// Download URL for the update artifact.
    pub url: String,
    /// Minisign / Ed25519 signature string embedded in the feed.
    pub signature: String,
}

/// Parsed Tauri `latest.json` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TauriManifest {
    /// Semantic version string.
    pub version: String,
    /// Optional release notes.
    pub notes: Option<String>,
    /// Optional RFC 3339 publication date string.
    pub pub_date: Option<String>,
    /// Platform entries keyed by target string.
    pub platforms: Vec<TauriPlatformEntry>,
}

/// Parses a Tauri `latest.json` document with `JsonScanner` bounded by `MAX_MANIFEST_BYTES`.
pub fn parse_tauri_manifest(raw: &[u8]) -> Result<TauriManifest, UpdaterError> {
    if raw.len() > MAX_MANIFEST_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: u64::from(MAX_MANIFEST_BYTES),
        });
    }
    let limits = JsonLimits {
        max_depth: 12,
        max_bytes: MAX_MANIFEST_BYTES as usize,
        max_members: 2048,
    };
    let mut s = JsonScanner::from_bytes(raw, limits)?;
    s.begin_object()?;

    let mut version = None;
    let mut notes = None;
    let mut pub_date = None;
    let mut platforms = Vec::new();

    while let Some(key) = s.next_key()? {
        match &*key {
            "version" => version = Some(s.parse_str()?.into_owned()),
            "notes" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    notes = Some(s.parse_str()?.into_owned());
                }
            }
            "pub_date" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    pub_date = Some(s.parse_str()?.into_owned());
                }
            }
            "platforms" => {
                s.begin_object()?;
                while let Some(target) = s.next_key()? {
                    s.begin_object()?;
                    let mut url = None;
                    let mut signature = None;
                    while let Some(pkey) = s.next_key()? {
                        match &*pkey {
                            "url" => url = Some(s.parse_str()?.into_owned()),
                            "signature" => signature = Some(s.parse_str()?.into_owned()),
                            _ => s.skip_value()?,
                        }
                    }
                    let url = url.ok_or_else(|| {
                        UpdaterError::InvalidArg("tauri platform entry missing `url`".into())
                    })?;
                    let signature = signature.unwrap_or_default();
                    platforms.push(TauriPlatformEntry {
                        target: target.into_owned(),
                        url,
                        signature,
                    });
                }
            }
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    Ok(TauriManifest {
        version: version
            .ok_or_else(|| UpdaterError::InvalidArg("tauri manifest missing `version`".into()))?,
        notes,
        pub_date,
        platforms,
    })
}

/// [`UpdateProvider`] adapter for Tauri / `cargo-packager-updater` `latest.json` feeds.
pub struct TauriJsonProvider {
    id: String,
    endpoint_url: String,
    trusted_keys: Vec<TrustedPublicKey>,
    fetcher: Arc<dyn FeedFetcher>,
}

impl TauriJsonProvider {
    /// Creates a new [`TauriJsonProvider`] targeting `endpoint_url`.
    ///
    /// Without trusted Ed25519 keys ([`Self::with_trusted_keys`]), `capabilities().supports_signatures`
    /// reports `false`.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        endpoint_url: impl Into<String>,
        fetcher: Arc<dyn FeedFetcher>,
    ) -> Self {
        Self {
            id: id.into(),
            endpoint_url: endpoint_url.into(),
            trusted_keys: Vec::new(),
            fetcher,
        }
    }

    /// Configures trusted Ed25519 public keys, enabling strict signature enforcement on Tauri
    /// platform entries and payload verification via [`Self::verify_downloaded_payload`].
    #[must_use]
    pub fn with_trusted_keys(mut self, keys: Vec<TrustedPublicKey>) -> Self {
        self.trusted_keys = keys;
        self
    }

    /// Returns the configured trusted Ed25519 public keys.
    #[must_use]
    pub fn trusted_keys(&self) -> &[TrustedPublicKey] {
        &self.trusted_keys
    }

    /// Verifies downloaded payload bytes against the carried Tauri signature (`Ed25519` raw base64
    /// or Minisign `Ed` signature envelope) using the configured trusted public key(s).
    pub fn verify_downloaded_payload(
        &self,
        info: &UpdateInfo,
        payload: &[u8],
    ) -> Result<(), UpdaterError> {
        if self.trusted_keys.is_empty() {
            return Err(UpdaterError::InvalidSignature(
                "no trusted Ed25519 public keys configured on TauriJsonProvider".into(),
            ));
        }
        let raw_sig = info.signature.as_deref().ok_or_else(|| {
            UpdaterError::InvalidSignature("tauri update missing `signature`".into())
        })?;
        let ed_sig_b64 = extract_tauri_ed25519_sig_b64(raw_sig)?;
        verify_ed25519_raw(&self.trusted_keys, payload, &ed_sig_b64)
    }

    /// Parses and evaluates raw Tauri `latest.json` bytes against `ctx`.
    pub fn evaluate_manifest_bytes(
        &self,
        raw: &[u8],
        ctx: &CheckContext,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        let manifest = parse_tauri_manifest(raw)?;
        let current = SemVer::parse(&ctx.current_version)?;
        let candidate = SemVer::parse(&manifest.version)?;
        if candidate.is_prerelease() && !ctx.options.allow_prerelease {
            return Ok(None);
        }
        if candidate <= current {
            return Ok(None);
        }

        let target_aliases = tauri_target_aliases(&ctx.target_platform);
        let Some(platform) = manifest.platforms.into_iter().find(|entry| {
            entry.target == ctx.target_platform || target_aliases.contains(&entry.target.as_str())
        }) else {
            return Ok(None);
        };

        validate_update_url("platform.url", &platform.url)?;
        let sig_opt = (!platform.signature.trim().is_empty())
            .then(|| platform.signature.trim().to_owned());
        if !self.trusted_keys.is_empty() {
            let sig = sig_opt.as_deref().ok_or_else(|| {
                UpdaterError::InvalidSignature(
                    "tauri platform entry missing required `signature`".into(),
                )
            })?;
            let _ = extract_tauri_ed25519_sig_b64(sig)?;
        }

        let published_at_unix_s = manifest
            .pub_date
            .as_deref()
            .and_then(parse_rfc3339_unix_s);

        Ok(Some(UpdateInfo {
            update_id: format!("tauri-{}", manifest.version),
            kind: UpdateKind::NativeFull,
            version: manifest.version,
            sequence: ctx.current_sequence.saturating_add(1),
            release_notes: manifest.notes,
            published_at_unix_s,
            download_size_bytes: 0,
            delta_size_bytes: None,
            mandatory: false,
            sha256_hex: String::new(),
            download_url: platform.url,
            delta_url: None,
            delta_sha256_hex: None,
            signature: sig_opt,
            delta_signature: None,
            assets_url: None,
            assets_sha256_hex: None,
            provider_id: self.id.clone(),
        }))
    }
}

impl UpdateProvider for TauriJsonProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn supported_kinds(&self) -> &[UpdateKind] {
        &[UpdateKind::NativeFull]
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_deltas: false,
            supports_rollout: false,
            supports_signatures: !self.trusted_keys.is_empty(),
            supports_ota: false,
        }
    }

    fn check(&self, ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
        let raw = self
            .fetcher
            .fetch_bytes(&self.endpoint_url, MAX_MANIFEST_BYTES as usize)?;
        self.evaluate_manifest_bytes(&raw, ctx)
    }
}

/// Extracts a normalized base64 64-byte raw Ed25519 signature from either:
/// 1. Direct base64-encoded 64-byte Ed25519 signature, or
/// 2. Base64-encoded Minisign signature text (`untrusted comment: ...\n<base64(Ed || keyid[8] || sig[64])>`).
fn extract_tauri_ed25519_sig_b64(raw_sig: &str) -> Result<String, UpdaterError> {
    let trimmed = raw_sig.trim();
    let decoded = base64::decode(trimmed).map_err(|e| {
        UpdaterError::InvalidSignature(format!("invalid base64 tauri signature: {e}"))
    })?;
    if decoded.len() == 64 {
        return Ok(trimmed.to_owned());
    }
    if let Ok(text) = core::str::from_utf8(&decoded) {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or("");
        let second = lines.next().unwrap_or("").trim();
        if first.starts_with("untrusted comment:") && !second.is_empty() {
            let sig_packet = base64::decode(second).map_err(|e| {
                UpdaterError::InvalidSignature(format!("invalid minisign signature packet: {e}"))
            })?;
            // Standard Minisign pure Ed25519 packet: 2-byte alg ("Ed") + 8-byte keyid + 64-byte sig.
            if sig_packet.len() == 74 && &sig_packet[0..2] == b"Ed" {
                let mut b64 = String::new();
                base64::encode_into(&sig_packet[10..74], &mut b64);
                return Ok(b64);
            }
        }
    }
    Err(UpdaterError::InvalidSignature(
        "tauri signature must be a 64-byte base64 Ed25519 or Minisign `Ed` signature".into(),
    ))
}

fn tauri_target_aliases(nve_target: &str) -> &'static [&'static str] {
    match nve_target {
        "macos-arm64" => &["darwin-aarch64", "darwin-universal"],
        "macos-x86_64" => &["darwin-x86_64", "darwin-universal"],
        "windows-x86_64" => &["windows-x86_64", "windows-x86_64-nsis", "windows-x86_64-msi"],
        "windows-arm64" => &["windows-aarch64"],
        "linux-x86_64" => &["linux-x86_64", "linux-x86_64-appimage"],
        "linux-arm64" => &["linux-aarch64", "linux-aarch64-appimage"],
        _ => &[],
    }
}

/// Minimal RFC 3339 UTC timestamp parser (`YYYY-MM-DDTHH:MM:SSZ`) returning Unix seconds.
pub(crate) fn parse_rfc3339_unix_s(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.len() < 20 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b't') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: u64 = s[11..13].parse().ok()?;
    let min: u64 = s[14..16].parse().ok()?;
    let sec: u64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    if days < 0 {
        return None;
    }
    Some((days as u64) * 86_400 + hour * 3600 + min * 60 + sec)
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + (doe as i64) - 719_468)
}
