//! NativeView Ed25519-signed `latest.json` and `ota-manifest.json` provider.
//!
//! Uses `nativeview_codec::json::JsonScanner` (zero `serde_json`), `ring` Ed25519 multi-key
//! verification, `expires_at` freshness enforcement, monotonic `sequence` / SemVer anti-downgrade,
//! deterministic `xxh64` rollout bucketing, and automatic `StoreNative` fallback on OTA ABI
//! incompatibility.

use std::sync::Arc;

use nativeview_codec::base64;
use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind};

use crate::crypto::{
    NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey, in_rollout,
    validate_update_url, verify_ed25519_domain,
};
use crate::error::UpdaterError;
#[cfg(feature = "ota")]
use crate::ota::manifest::{OtaManifest, parse_and_verify_ota_payload};
use crate::policy::MAX_MANIFEST_BYTES;
use crate::semver::SemVer;
use crate::spec::{InstallOrigin, PayloadFormat, UpdateInfo, UpdateKind};
use crate::spi::{CheckContext, FeedFetcher, ProviderCapabilities, UpdateProvider};

/// Selects whether [`NvManifestProvider`] parses a native release manifest or an OTA manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NvManifestMode {
    /// Native release feed (`latest.json`) signed over `NATIVE_MANIFEST_DOMAIN`.
    Native,
    /// Signed WASM + asset OTA feed (`ota-manifest.json`) signed over `OTA_MANIFEST_DOMAIN`.
    Ota,
}

/// Parsed outer signed JSON envelope (`key_id`, `signature`, and exact signed payload bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedEnvelope {
    /// Key identifier for multi-key rotation.
    pub key_id: Option<String>,
    /// Base64-encoded 64-byte Ed25519 signature.
    pub signature: String,
    /// Exact UTF-8 bytes over which the signature was computed (`domain || payload_bytes`).
    pub payload_bytes: Vec<u8>,
}

/// Parses a signed manifest envelope using `JsonScanner` bounded by `MAX_MANIFEST_BYTES`.
pub fn parse_signed_envelope(raw: &[u8]) -> Result<SignedEnvelope, UpdaterError> {
    if raw.len() > MAX_MANIFEST_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: u64::from(MAX_MANIFEST_BYTES),
        });
    }
    let limits = JsonLimits {
        max_depth: 16,
        max_bytes: MAX_MANIFEST_BYTES as usize,
        max_members: 4096,
    };
    let mut s = JsonScanner::from_bytes(raw, limits)?;
    s.begin_object()?;

    let mut key_id = None;
    let mut signature = None;
    let mut payload_str: Option<String> = None;
    let mut payload_b64: Option<String> = None;

    while let Some(key) = s.next_key()? {
        match &*key {
            "key_id" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    key_id = Some(s.parse_str()?.into_owned());
                }
            }
            "signature" => signature = Some(s.parse_str()?.into_owned()),
            "payload" => payload_str = Some(s.parse_str()?.into_owned()),
            "payload_b64" => payload_b64 = Some(s.parse_str()?.into_owned()),
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    let signature = signature.ok_or_else(|| {
        UpdaterError::InvalidSignature("signed manifest missing `signature` field".into())
    })?;
    let payload_bytes = match (payload_str, payload_b64) {
        (Some(text), None) => text.into_bytes(),
        (None, Some(b64)) => base64::decode(b64.trim()).map_err(|e| {
            UpdaterError::InvalidArg(format!("invalid base64 `payload_b64`: {e}"))
        })?,
        (Some(_), Some(_)) => {
            return Err(UpdaterError::InvalidArg(
                "signed envelope cannot specify both `payload` and `payload_b64`".into(),
            ));
        }
        (None, None) => {
            return Err(UpdaterError::InvalidArg(
                "signed envelope missing `payload` or `payload_b64`".into(),
            ));
        }
    };

    if payload_bytes.len() > MAX_MANIFEST_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: payload_bytes.len() as u64,
            max: u64::from(MAX_MANIFEST_BYTES),
        });
    }

    Ok(SignedEnvelope {
        key_id,
        signature,
        payload_bytes,
    })
}

/// Built-in NativeView Ed25519-signed manifest provider.
pub struct NvManifestProvider {
    id: String,
    mode: NvManifestMode,
    endpoint_url: String,
    trusted_keys: Vec<TrustedPublicKey>,
    fetcher: Arc<dyn FeedFetcher>,
    preferred_format: Option<PayloadFormat>,
}

impl NvManifestProvider {
    /// Constructs a new [`NvManifestProvider`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        mode: NvManifestMode,
        endpoint_url: impl Into<String>,
        trusted_keys: Vec<TrustedPublicKey>,
        fetcher: Arc<dyn FeedFetcher>,
    ) -> Self {
        Self {
            id: id.into(),
            mode,
            endpoint_url: endpoint_url.into(),
            trusted_keys,
            fetcher,
            preferred_format: None,
        }
    }

    /// Configures a preferred [`PayloadFormat`] (e.g. `Some(PayloadFormat::AppImage)` for
    /// Linux AppImage installations) when selecting a matching entry from `platforms`.
    #[must_use]
    pub fn with_preferred_format(mut self, format: Option<PayloadFormat>) -> Self {
        self.preferred_format = format;
        self
    }

    /// Evaluates raw manifest bytes directly (useful for offline verification and tests).
    pub fn evaluate_manifest_bytes(
        &self,
        raw: &[u8],
        ctx: &CheckContext,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        let env = parse_signed_envelope(raw)?;
        let domain = match self.mode {
            NvManifestMode::Native => NATIVE_MANIFEST_DOMAIN,
            NvManifestMode::Ota => OTA_MANIFEST_DOMAIN,
        };
        verify_ed25519_domain(
            &self.trusted_keys,
            env.key_id.as_deref(),
            domain,
            &env.payload_bytes,
            &env.signature,
        )?;
        match self.mode {
            NvManifestMode::Native => self.evaluate_native_payload(&env.payload_bytes, ctx),
            #[cfg(feature = "ota")]
            NvManifestMode::Ota => self.evaluate_ota_payload(&env.payload_bytes, ctx),
            #[cfg(not(feature = "ota"))]
            NvManifestMode::Ota => Err(UpdaterError::Unsupported(
                "OTA support disabled (enable the `ota` feature)".into(),
            )),
        }
    }

    fn evaluate_native_payload(
        &self,
        payload: &[u8],
        ctx: &CheckContext,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        let manifest = parse_native_manifest_payload(payload)?;
        if ctx.now_unix_s > manifest.expires_at {
            return Err(UpdaterError::ManifestExpired {
                expires_at: manifest.expires_at,
                now: ctx.now_unix_s,
            });
        }
        if let Some(ch) = manifest.channel.as_deref()
            && !ch.eq_ignore_ascii_case(&ctx.channel)
        {
            return Ok(None);
        }

        let current_ver = SemVer::parse(&ctx.current_version)?;
        let candidate_ver = SemVer::parse(&manifest.version)?;
        if candidate_ver.is_prerelease() && !ctx.options.allow_prerelease {
            return Ok(None);
        }
        if manifest.sequence < ctx.current_sequence || candidate_ver < current_ver {
            return Err(UpdaterError::DowngradeRejected {
                candidate: format!("{} (seq {})", manifest.version, manifest.sequence),
                current: format!("{} (seq {})", ctx.current_version, ctx.current_sequence),
            });
        }
        if manifest.sequence == ctx.current_sequence && candidate_ver == current_ver {
            return Ok(None);
        }

        let release_key = format!("native:{}:{}", manifest.version, manifest.sequence);
        if !in_rollout(&ctx.install_id, &release_key, manifest.rollout_percent) {
            return Ok(None);
        }

        let mut platforms = manifest.platforms;
        let prefer_appimage = self.preferred_format == Some(PayloadFormat::AppImage)
            || ctx.origin == InstallOrigin::AppImage;
        let platform_idx = select_platform_entry_idx(
            &platforms,
            &ctx.target_platform,
            if prefer_appimage {
                Some(PayloadFormat::AppImage)
            } else {
                self.preferred_format
            },
        );
        let Some(idx) = platform_idx else {
            return Ok(None);
        };
        let platform = platforms.swap_remove(idx);

        let matching_delta = platform
            .deltas
            .into_iter()
            .find(|d| d.from_version == ctx.current_version);
        let kind = if matching_delta.is_some() {
            UpdateKind::NativeDelta
        } else {
            UpdateKind::NativeFull
        };
        let (delta_url, delta_sha256_hex, delta_size_bytes) = match matching_delta {
            Some(d) => (Some(d.url), Some(d.sha256), Some(d.size_bytes)),
            None => (None, None, None),
        };

        let format = PayloadFormat::resolve(platform.format.as_deref(), &platform.url);
        Ok(Some(UpdateInfo {
            update_id: format!("native-{}-{}", manifest.version, manifest.sequence),
            kind,
            version: manifest.version,
            sequence: manifest.sequence,
            release_notes: manifest.notes,
            published_at_unix_s: manifest.published_at,
            download_size_bytes: platform.size_bytes,
            delta_size_bytes,
            mandatory: manifest.mandatory,
            sha256_hex: platform.sha256,
            download_url: platform.url,
            delta_url,
            delta_sha256_hex,
            signature: None,
            delta_signature: None,
            assets_url: None,
            assets_sha256_hex: None,
            provider_id: self.id.clone(),
            format,
        }))
    }

    #[cfg(feature = "ota")]
    fn evaluate_ota_payload(
        &self,
        payload: &[u8],
        ctx: &CheckContext,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        let ota: OtaManifest = parse_and_verify_ota_payload(payload, ctx.now_unix_s)?;
        if let Some(ch) = ota.channel.as_deref()
            && !ch.eq_ignore_ascii_case(&ctx.channel)
        {
            return Ok(None);
        }

        let candidate_ver = SemVer::parse(&ota.version)?;
        if candidate_ver.is_prerelease() && !ctx.options.allow_prerelease {
            return Ok(None);
        }
        // Only compare against an existing OTA version when an OTA slot has actually been
        // installed (`!ctx.current_version.is_empty()`). Before the first OTA, `ota_version` is
        // `None` (empty) and must NEVER be compared against `native_version`.
        if !ctx.current_version.trim().is_empty() {
            let current_ver = SemVer::parse(&ctx.current_version)?;
            if ota.sequence < ctx.current_sequence || candidate_ver < current_ver {
                return Err(UpdaterError::DowngradeRejected {
                    candidate: format!("{} (seq {})", ota.version, ota.sequence),
                    current: format!("{} (seq {})", ctx.current_version, ctx.current_sequence),
                });
            }
            if ota.sequence == ctx.current_sequence && candidate_ver == current_ver {
                return Ok(None);
            }
        } else if ota.sequence < ctx.current_sequence {
            return Err(UpdaterError::DowngradeRejected {
                candidate: format!("{} (seq {})", ota.version, ota.sequence),
                current: format!("seq {}", ctx.current_sequence),
            });
        }

        let release_key = format!("ota:{}:{}", ota.version, ota.sequence);
        if !in_rollout(&ctx.install_id, &release_key, ota.rollout_percent) {
            return Ok(None);
        }

        if let Err(abi_err) = ota.check_abi_compatibility(&ctx.native_version, &ctx.abi_info) {
            if let Some(store_url) = ota.fallback_store_url.clone() {
                return Ok(Some(UpdateInfo {
                    update_id: format!("store-fallback-{}-{}", ota.version, ota.sequence),
                    kind: UpdateKind::StoreNative,
                    version: ota.version,
                    sequence: ota.sequence,
                    release_notes: ota.notes,
                    published_at_unix_s: ota.published_at,
                    download_size_bytes: 0,
                    delta_size_bytes: None,
                    mandatory: ota.mandatory,
                    sha256_hex: ota.wasm_sha256,
                    download_url: store_url,
                    delta_url: None,
                    delta_sha256_hex: None,
                    signature: None,
                    delta_signature: None,
                    assets_url: None,
                    assets_sha256_hex: None,
                    provider_id: self.id.clone(),
                    format: PayloadFormat::Unknown,
                }));
            }
            return Err(abi_err);
        }

        Ok(Some(UpdateInfo {
            update_id: format!("ota-{}-{}", ota.version, ota.sequence),
            kind: UpdateKind::Ota,
            version: ota.version,
            sequence: ota.sequence,
            release_notes: ota.notes,
            published_at_unix_s: ota.published_at,
            download_size_bytes: ota.wasm_size_bytes.saturating_add(ota.assets_size_bytes),
            delta_size_bytes: None,
            mandatory: ota.mandatory,
            sha256_hex: ota.wasm_sha256,
            download_url: ota.wasm_url,
            delta_url: None,
            delta_sha256_hex: None,
            signature: None,
            delta_signature: None,
            assets_url: ota.assets_url,
            assets_sha256_hex: ota.assets_sha256,
            provider_id: self.id.clone(),
            format: PayloadFormat::RawBinary,
        }))
    }
}

impl UpdateProvider for NvManifestProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn supported_kinds(&self) -> &[UpdateKind] {
        match self.mode {
            NvManifestMode::Native => &[UpdateKind::NativeFull, UpdateKind::NativeDelta],
            NvManifestMode::Ota => &[UpdateKind::Ota, UpdateKind::StoreNative],
        }
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_deltas: self.mode == NvManifestMode::Native,
            supports_rollout: true,
            supports_signatures: true,
            supports_ota: self.mode == NvManifestMode::Ota,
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

struct NativeDeltaEntry {
    from_version: String,
    url: String,
    sha256: String,
    size_bytes: u64,
}

struct NativePlatformEntry {
    target: String,
    url: String,
    sha256: String,
    size_bytes: u64,
    format: Option<String>,
    deltas: Vec<NativeDeltaEntry>,
}

impl NativePlatformEntry {
    fn resolved_format(&self) -> PayloadFormat {
        PayloadFormat::resolve(self.format.as_deref(), &self.url)
    }
}

fn select_platform_entry_idx(
    platforms: &[NativePlatformEntry],
    target_platform: &str,
    preferred_format: Option<PayloadFormat>,
) -> Option<usize> {
    if preferred_format == Some(PayloadFormat::AppImage) {
        // 1. Prefer `<target>-appimage` key explicitly.
        if let Some(idx) = platforms.iter().position(|p| {
            p.target.len() == target_platform.len() + "-appimage".len()
                && p.target.as_bytes()[..target_platform.len()]
                    .eq_ignore_ascii_case(target_platform.as_bytes())
                && p.target.as_bytes()[target_platform.len()..].eq_ignore_ascii_case(b"-appimage")
        }) {
            return Some(idx);
        }
        // 2. Exact `<target>` entry whose format is AppImage.
        if let Some(idx) = platforms
            .iter()
            .position(|p| p.target == target_platform && p.resolved_format() == PayloadFormat::AppImage)
        {
            return Some(idx);
        }
        // 3. Any `<target>-*` variant whose format is AppImage.
        if let Some(idx) = platforms.iter().position(|p| {
            p.target.starts_with(target_platform)
                && p.target.as_bytes().get(target_platform.len()) == Some(&b'-')
                && p.resolved_format() == PayloadFormat::AppImage
        }) {
            return Some(idx);
        }
        // Never silently hand a multi-file tar.zst / installer package to a LinuxAppImage install.
        return None;
    }

    if let Some(pref) = preferred_format {
        if let Some(idx) = platforms
            .iter()
            .position(|p| p.target == target_platform && p.resolved_format() == pref)
        {
            return Some(idx);
        }
        if let Some(idx) = platforms.iter().position(|p| {
            p.target.starts_with(target_platform)
                && p.target.as_bytes().get(target_platform.len()) == Some(&b'-')
                && p.resolved_format() == pref
        }) {
            return Some(idx);
        }
    }

    platforms
        .iter()
        .position(|p| p.target == target_platform)
        .or_else(|| {
            target_platform
                .starts_with("macos-")
                .then(|| platforms.iter().position(|p| p.target == "macos-universal"))
                .flatten()
        })
}

struct NativeManifestPayload {
    version: String,
    sequence: u64,
    expires_at: u64,
    published_at: Option<u64>,
    channel: Option<String>,
    notes: Option<String>,
    mandatory: bool,
    rollout_percent: u8,
    platforms: Vec<NativePlatformEntry>,
}

fn parse_native_manifest_payload(bytes: &[u8]) -> Result<NativeManifestPayload, UpdaterError> {
    let limits = JsonLimits {
        max_depth: 16,
        max_bytes: MAX_MANIFEST_BYTES as usize,
        max_members: 4096,
    };
    let mut s = JsonScanner::from_bytes(bytes, limits)?;
    s.begin_object()?;

    let mut version = None;
    let mut sequence = None;
    let mut expires_at = None;
    let mut published_at = None;
    let mut channel = None;
    let mut notes = None;
    let mut mandatory = false;
    let mut rollout_percent = 100u8;
    let mut platforms = Vec::new();

    while let Some(key) = s.next_key()? {
        match &*key {
            "version" => version = Some(s.parse_str()?.into_owned()),
            "sequence" => sequence = Some(s.parse_u64()?),
            "expires_at" => expires_at = Some(s.parse_u64()?),
            "published_at" => published_at = parse_opt_u64(&mut s)?,
            "channel" => channel = parse_opt_str(&mut s)?,
            "notes" => notes = parse_opt_str(&mut s)?,
            "mandatory" => mandatory = s.parse_bool()?,
            "rollout_percent" => {
                let v = s.parse_u64()?;
                if v > 100 {
                    return Err(UpdaterError::InvalidArg(format!(
                        "rollout_percent {v} exceeds 100"
                    )));
                }
                rollout_percent = v as u8;
            }
            "platforms" => {
                s.begin_object()?;
                while let Some(target) = s.next_key()? {
                    platforms.push(parse_platform_entry(&mut s, target.into_owned())?);
                }
            }
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    Ok(NativeManifestPayload {
        version: version
            .ok_or_else(|| UpdaterError::InvalidArg("native manifest missing `version`".into()))?,
        sequence: sequence
            .ok_or_else(|| UpdaterError::InvalidArg("native manifest missing `sequence`".into()))?,
        expires_at: expires_at.ok_or_else(|| {
            UpdaterError::InvalidArg("native manifest missing `expires_at`".into())
        })?,
        published_at,
        channel,
        notes,
        mandatory,
        rollout_percent,
        platforms,
    })
}

fn parse_platform_entry(
    s: &mut JsonScanner<'_>,
    target: String,
) -> Result<NativePlatformEntry, UpdaterError> {
    s.begin_object()?;
    let mut url = None;
    let mut sha256 = None;
    let mut size_bytes = 0u64;
    let mut format = None;
    let mut deltas = Vec::new();

    while let Some(key) = s.next_key()? {
        match &*key {
            "url" => url = Some(s.parse_str()?.into_owned()),
            "sha256" => sha256 = Some(s.parse_str()?.into_owned()),
            "size_bytes" | "size" => size_bytes = s.parse_u64()?,
            "format" => format = parse_opt_str(s)?,
            "deltas" => {
                s.begin_object()?;
                while let Some(from_version) = s.next_key()? {
                    deltas.push(parse_delta_entry(s, from_version.into_owned())?);
                }
            }
            _ => s.skip_value()?,
        }
    }

    let url =
        url.ok_or_else(|| UpdaterError::InvalidArg("platform entry missing `url`".into()))?;
    validate_update_url("platform.url", &url)?;

    Ok(NativePlatformEntry {
        target,
        url,
        sha256: sha256
            .ok_or_else(|| UpdaterError::InvalidArg("platform entry missing `sha256`".into()))?,
        size_bytes,
        format,
        deltas,
    })
}

fn parse_delta_entry(
    s: &mut JsonScanner<'_>,
    from_version: String,
) -> Result<NativeDeltaEntry, UpdaterError> {
    s.begin_object()?;
    let mut url = None;
    let mut sha256 = None;
    let mut size_bytes = 0u64;

    while let Some(key) = s.next_key()? {
        match &*key {
            "url" => url = Some(s.parse_str()?.into_owned()),
            "sha256" => sha256 = Some(s.parse_str()?.into_owned()),
            "size_bytes" | "size" => size_bytes = s.parse_u64()?,
            _ => s.skip_value()?,
        }
    }

    let url = url.ok_or_else(|| UpdaterError::InvalidArg("delta entry missing `url`".into()))?;
    validate_update_url("delta.url", &url)?;

    Ok(NativeDeltaEntry {
        from_version,
        url,
        sha256: sha256
            .ok_or_else(|| UpdaterError::InvalidArg("delta entry missing `sha256`".into()))?,
        size_bytes,
    })
}

fn parse_opt_str(s: &mut JsonScanner<'_>) -> Result<Option<String>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        Ok(Some(s.parse_str()?.into_owned()))
    }
}

fn parse_opt_u64(s: &mut JsonScanner<'_>) -> Result<Option<u64>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        Ok(Some(s.parse_u64()?))
    }
}
