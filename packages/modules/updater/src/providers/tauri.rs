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
use crate::spec::{PayloadFormat, UpdateInfo, UpdateKind};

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

    /// Verifies downloaded payload bytes against the carried Tauri signature (`Ed25519` raw base64,
    /// Minisign legacy `Ed`, or Minisign prehashed `ED` with `BLAKE2b-512` + `trusted comment:`)
    /// using the configured trusted public key(s).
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
        verify_tauri_or_minisign_signature(&self.trusted_keys, payload, raw_sig)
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
            let _ = parse_tauri_or_minisign_signature(sig)?;
        }

        let published_at_unix_s = manifest
            .pub_date
            .as_deref()
            .and_then(parse_rfc3339_unix_s);

        let format = PayloadFormat::infer_from_url(&platform.url);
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
            format,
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
        validate_update_url("endpoint_url", &self.endpoint_url)?;
        let raw = self
            .fetcher
            .fetch_bytes(&self.endpoint_url, MAX_MANIFEST_BYTES as usize)?;
        self.evaluate_manifest_bytes(&raw, ctx)
    }
}

/// Parsed Tauri/Minisign signature supporting raw 64-byte Ed25519, legacy Minisign `Ed`, and
/// current Minisign `ED` (prehashed BLAKE2b-512 + required `trusted comment:` global signature).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedTauriSignature {
    /// Raw 64-byte Ed25519 signature over the payload.
    RawEd25519([u8; 64]),
    /// Standard Minisign signature (`Ed` legacy or `ED` prehashed BLAKE2b-512).
    Minisign {
        /// `true` for `ED` (BLAKE2b-512 prehashed), `false` for legacy `Ed`.
        prehashed: bool,
        /// 8-byte Minisign key identifier from the signature packet.
        key_id: [u8; 8],
        /// 64-byte primary Ed25519 signature over `payload` (`Ed`) or `BLAKE2b-512(payload)` (`ED`).
        signature: [u8; 64],
        /// Optional `(trusted_comment_body, global_signature)` verified over `signature || comment`.
        /// Mandatory for `ED`.
        trusted: Option<(String, [u8; 64])>,
    },
}

/// Parses a Tauri signature (raw 64-byte base64 Ed25519, base64-wrapped Minisign text, or plain
/// Minisign 4-line text).
pub fn parse_tauri_or_minisign_signature(raw_sig: &str) -> Result<ParsedTauriSignature, UpdaterError> {
    let trimmed = raw_sig.trim();
    if trimmed.starts_with("untrusted comment:") {
        return parse_minisign_text(trimmed);
    }
    let decoded = base64::decode(trimmed).map_err(|e| {
        UpdaterError::InvalidSignature(format!("invalid base64 tauri signature: {e}"))
    })?;
    if decoded.len() == 64 {
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&decoded);
        return Ok(ParsedTauriSignature::RawEd25519(sig));
    }
    if let Ok(text) = core::str::from_utf8(&decoded)
        && text.trim_start().starts_with("untrusted comment:")
    {
        return parse_minisign_text(text.trim_start());
    }
    Err(UpdaterError::InvalidSignature(
        "tauri signature must be a 64-byte base64 Ed25519 or Minisign `Ed`/`ED` signature".into(),
    ))
}

fn parse_minisign_text(text: &str) -> Result<ParsedTauriSignature, UpdaterError> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 || !lines[0].starts_with("untrusted comment:") {
        return Err(UpdaterError::InvalidSignature(
            "invalid minisign signature header".into(),
        ));
    }
    let sig_packet = base64::decode(lines[1].trim()).map_err(|e| {
        UpdaterError::InvalidSignature(format!("invalid minisign signature packet: {e}"))
    })?;
    if sig_packet.len() != 74 {
        return Err(UpdaterError::InvalidSignature(format!(
            "invalid minisign signature packet length: expected 74, got {}",
            sig_packet.len()
        )));
    }
    let prehashed = match &sig_packet[0..2] {
        b"Ed" => false,
        b"ED" => true,
        other => {
            return Err(UpdaterError::InvalidSignature(format!(
                "unsupported minisign signature algorithm {:02x?}",
                other
            )));
        }
    };
    let mut key_id = [0u8; 8];
    key_id.copy_from_slice(&sig_packet[2..10]);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&sig_packet[10..74]);

    let trusted = if lines.len() >= 3 {
        let comment = lines[2].strip_prefix("trusted comment: ").ok_or_else(|| {
            UpdaterError::InvalidSignature(
                "minisign line 3 must begin with `trusted comment: `".into(),
            )
        })?;
        let global_line = lines.get(3).ok_or_else(|| {
            UpdaterError::InvalidSignature(
                "minisign signature missing global signature line 4".into(),
            )
        })?;
        let global_bytes = base64::decode(global_line.trim()).map_err(|e| {
            UpdaterError::InvalidSignature(format!("invalid minisign global signature: {e}"))
        })?;
        let global_sig: [u8; 64] = global_bytes.try_into().map_err(|v: Vec<u8>| {
            UpdaterError::InvalidSignature(format!(
                "minisign global signature must be 64 bytes, got {}",
                v.len()
            ))
        })?;
        Some((comment.to_owned(), global_sig))
    } else if prehashed {
        return Err(UpdaterError::InvalidSignature(
            "minisign `ED` prehashed signature requires `trusted comment:` and global signature"
                .into(),
        ));
    } else {
        None
    };

    Ok(ParsedTauriSignature::Minisign {
        prehashed,
        key_id,
        signature,
        trusted,
    })
}

/// Verifies `payload` against a raw Ed25519 or Minisign `Ed`/`ED` signature using `keys`.
pub fn verify_tauri_or_minisign_signature(
    keys: &[TrustedPublicKey],
    payload: &[u8],
    raw_sig: &str,
) -> Result<(), UpdaterError> {
    use ring::signature::{ED25519, UnparsedPublicKey};

    if keys.is_empty() {
        return Err(UpdaterError::InvalidSignature(
            "no trusted Ed25519 public keys configured".into(),
        ));
    }
    let parsed = parse_tauri_or_minisign_signature(raw_sig)?;
    match parsed {
        ParsedTauriSignature::RawEd25519(sig) => {
            let mut b64 = String::new();
            base64::encode_into(&sig, &mut b64);
            verify_ed25519_raw(keys, payload, &b64)
        }
        ParsedTauriSignature::Minisign {
            prehashed,
            signature,
            trusted,
            ..
        } => {
            let prehash_buf;
            let primary_msg: &[u8] = if prehashed {
                prehash_buf = crate::blake2b::blake2b_512(payload);
                &prehash_buf
            } else {
                payload
            };
            let global_msg = trusted.as_ref().map(|(comment, _)| {
                let mut msg = Vec::with_capacity(64 + comment.len());
                msg.extend_from_slice(&signature);
                msg.extend_from_slice(comment.as_bytes());
                msg
            });

            for key in keys {
                let verifier = UnparsedPublicKey::new(&ED25519, &key.public_key);
                if verifier.verify(primary_msg, &signature).is_ok() {
                    if let (Some((_, global_sig)), Some(gmsg)) = (&trusted, &global_msg) {
                        if verifier.verify(gmsg, global_sig).is_ok() {
                            return Ok(());
                        }
                    } else {
                        return Ok(());
                    }
                }
            }
            Err(UpdaterError::InvalidSignature(
                "minisign signature verification failed".into(),
            ))
        }
    }
}

/// Signs `payload` in current Minisign `ED` prehashed format (`BLAKE2b-512` + `trusted comment:`
/// + global signature), returning `(base64_minisign_text, public_key)`.
pub fn sign_minisign_prehashed_from_seed(
    seed: &[u8; 32],
    key_id: [u8; 8],
    payload: &[u8],
    untrusted_comment: &str,
    trusted_comment: &str,
) -> Result<(String, [u8; 32]), UpdaterError> {
    use ring::signature::{Ed25519KeyPair, KeyPair};

    let kp = Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| {
        UpdaterError::InvalidArg("failed to construct Ed25519 keypair from seed".into())
    })?;
    let digest = crate::blake2b::blake2b_512(payload);
    let primary_sig = kp.sign(&digest);

    let mut packet = Vec::with_capacity(74);
    packet.extend_from_slice(b"ED");
    packet.extend_from_slice(&key_id);
    packet.extend_from_slice(primary_sig.as_ref());
    let mut line2 = String::new();
    base64::encode_into(&packet, &mut line2);

    let mut global_msg = Vec::with_capacity(64 + trusted_comment.len());
    global_msg.extend_from_slice(primary_sig.as_ref());
    global_msg.extend_from_slice(trusted_comment.as_bytes());
    let global_sig = kp.sign(&global_msg);
    let mut line4 = String::new();
    base64::encode_into(global_sig.as_ref(), &mut line4);

    let text = format!(
        "untrusted comment: {untrusted_comment}\n{line2}\ntrusted comment: {trusted_comment}\n{line4}\n"
    );
    let mut encoded = String::new();
    base64::encode_into(text.as_bytes(), &mut encoded);

    let pub_bytes: [u8; 32] = kp
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| UpdaterError::StateError("unexpected Ed25519 public key length".into()))?;
    Ok((encoded, pub_bytes))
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
