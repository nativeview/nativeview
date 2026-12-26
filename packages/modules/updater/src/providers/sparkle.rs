//! Lightweight zero-dep Sparkle 2 `appcast.xml` [`UpdateProvider`].
//!
//! Parses `<item>` entries, `<sparkle:version>`, `<sparkle:shortVersionString>`,
//! `<sparkle:minimumSystemVersion>`, `<enclosure sparkle:edSignature="..." url="..." length="..."/>`,
//! and `<sparkle:deltas>` without pulling in heavy XML crates.

use std::sync::Arc;

use nativeview_codec::base64;

use crate::crypto::{TrustedPublicKey, validate_update_url, verify_ed25519_raw};
use crate::error::UpdaterError;
use crate::policy::MAX_MANIFEST_BYTES;
use crate::semver::SemVer;
use crate::spi::{CheckContext, FeedFetcher, ProviderCapabilities, UpdateProvider};
use crate::spec::{PayloadFormat, UpdateInfo, UpdateKind};

/// Parsed `<enclosure .../>` element from a Sparkle 2 appcast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleEnclosure {
    /// Download URL (`url="..."`).
    pub url: String,
    /// Payload size in bytes (`length="..."`).
    pub length: u64,
    /// Optional Sparkle 2 base64 EdDSA signature (`sparkle:edSignature="..."`).
    pub ed_signature: Option<String>,
    /// Optional target OS attribute (`sparkle:os="..."`, e.g. `"macos"` or `"windows"`).
    pub os: Option<String>,
    /// Optional source version for `<sparkle:deltas>` entries (`sparkle:deltaFrom="..."`).
    pub delta_from: Option<String>,
    /// Optional enclosure-level version (`sparkle:version="..."`).
    pub version: Option<String>,
    /// Optional enclosure-level short version (`sparkle:shortVersionString="..."`).
    pub short_version: Option<String>,
}

/// Parsed `<item>` element from a Sparkle 2 appcast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparkleItem {
    /// Item `<title>`.
    pub title: Option<String>,
    /// Build/version string (`<sparkle:version>` or enclosure `sparkle:version`).
    pub version: String,
    /// Human-readable SemVer string (`<sparkle:shortVersionString>` or fallback to `version`).
    pub short_version: String,
    /// Optional release notes text (`<description>`).
    pub description: Option<String>,
    /// Optional `<sparkle:minimumSystemVersion>`.
    pub minimum_system_version: Option<String>,
    /// Optional `<sparkle:channel>`.
    pub channel: Option<String>,
    /// Primary `<enclosure>`.
    pub enclosure: SparkleEnclosure,
    /// Optional binary delta enclosures under `<sparkle:deltas>`.
    pub deltas: Vec<SparkleEnclosure>,
}

/// Parses a Sparkle 2 `appcast.xml` feed bounded by `MAX_MANIFEST_BYTES`.
pub fn parse_appcast_xml(raw: &[u8]) -> Result<Vec<SparkleItem>, UpdaterError> {
    if raw.len() > MAX_MANIFEST_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: u64::from(MAX_MANIFEST_BYTES),
        });
    }
    let xml = core::str::from_utf8(raw)
        .map_err(|e| UpdaterError::InvalidArg(format!("appcast xml is not valid UTF-8: {e}")))?;

    let mut items = Vec::new();
    let mut cursor = xml;
    while let Some(start) = cursor.find("<item") {
        let after_open = &cursor[start..];
        let Some(tag_end) = after_open.find('>') else {
            return Err(UpdaterError::InvalidArg("unterminated <item> tag".into()));
        };
        let body_start = &after_open[tag_end + 1..];
        let Some(close_idx) = body_start.find("</item>") else {
            return Err(UpdaterError::InvalidArg("missing </item> closing tag".into()));
        };
        let item_body = &body_start[..close_idx];
        if let Some(parsed) = parse_item_body(item_body)? {
            items.push(parsed);
        }
        cursor = &body_start[close_idx + "</item>".len()..];
    }

    Ok(items)
}

fn parse_item_body(body: &str) -> Result<Option<SparkleItem>, UpdaterError> {
    let title = extract_tag_text(body, "title");
    let description = extract_tag_text(body, "description");
    let item_version = extract_tag_text(body, "sparkle:version");
    let item_short_version = extract_tag_text(body, "sparkle:shortVersionString");
    let minimum_system_version = extract_tag_text(body, "sparkle:minimumSystemVersion");
    let channel = extract_tag_text(body, "sparkle:channel");

    let mut deltas = Vec::new();
    let outside_deltas = if let (Some(ds), Some(de)) =
        (body.find("<sparkle:deltas>"), body.find("</sparkle:deltas>"))
        && ds < de
    {
        let delta_block = &body[ds + "<sparkle:deltas>".len()..de];
        for enc in extract_enclosures(delta_block)? {
            deltas.push(enc);
        }
        format!("{}{}", &body[..ds], &body[de + "</sparkle:deltas>".len()..])
    } else {
        body.to_owned()
    };

    let enclosures = extract_enclosures(&outside_deltas)?;
    let Some(enclosure) = enclosures.into_iter().next() else {
        return Ok(None);
    };

    let version = item_version
        .or_else(|| enclosure.version.clone())
        .or_else(|| item_short_version.clone())
        .or_else(|| enclosure.short_version.clone())
        .ok_or_else(|| {
            UpdaterError::InvalidArg("sparkle <item> missing version and shortVersionString".into())
        })?;
    let short_version = item_short_version
        .or_else(|| enclosure.short_version.clone())
        .unwrap_or_else(|| version.clone());

    Ok(Some(SparkleItem {
        title,
        version,
        short_version,
        description,
        minimum_system_version,
        channel,
        enclosure,
        deltas,
    }))
}

fn extract_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = xml.find(&open)?;
    let rest = &xml[start + open.len()..];
    let first = rest.as_bytes().first().copied()?;
    if first != b'>' && !first.is_ascii_whitespace() {
        return None;
    }
    let gt = rest.find('>')?;
    let inner_start = &rest[gt + 1..];
    let end = inner_start.find(&close)?;
    let raw = inner_start[..end].trim();
    let stripped = raw
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .map(str::to_owned)
        .unwrap_or_else(|| unescape_xml(raw));
    Some(stripped)
}

fn extract_enclosures(xml: &str) -> Result<Vec<SparkleEnclosure>, UpdaterError> {
    let mut out = Vec::new();
    let mut cursor = xml;
    while let Some(pos) = cursor.find("<enclosure") {
        let rest = &cursor[pos + "<enclosure".len()..];
        let Some(end) = rest.find('>') else {
            return Err(UpdaterError::InvalidArg("unterminated <enclosure> tag".into()));
        };
        let attrs_raw = rest[..end].trim_end_matches('/');
        let attrs = parse_attributes(attrs_raw)?;
        let url = attrs
            .iter()
            .find(|(k, _)| k == "url")
            .map(|(_, v)| v.clone())
            .ok_or_else(|| UpdaterError::InvalidArg("<enclosure> missing `url` attribute".into()))?;
        let length = attrs
            .iter()
            .find(|(k, _)| k == "length")
            .and_then(|(_, v)| v.parse::<u64>().ok())
            .unwrap_or(0);
        let ed_signature = attrs
            .iter()
            .find(|(k, _)| k == "sparkle:edSignature")
            .map(|(_, v)| v.clone());
        let os = attrs
            .iter()
            .find(|(k, _)| k == "sparkle:os")
            .map(|(_, v)| v.clone());
        let delta_from = attrs
            .iter()
            .find(|(k, _)| k == "sparkle:deltaFrom")
            .map(|(_, v)| v.clone());
        let version = attrs
            .iter()
            .find(|(k, _)| k == "sparkle:version")
            .map(|(_, v)| v.clone());
        let short_version = attrs
            .iter()
            .find(|(k, _)| k == "sparkle:shortVersionString")
            .map(|(_, v)| v.clone());
        out.push(SparkleEnclosure {
            url,
            length,
            ed_signature,
            os,
            delta_from,
            version,
            short_version,
        });
        cursor = &rest[end + 1..];
    }
    Ok(out)
}

fn parse_attributes(input: &str) -> Result<Vec<(String, String)>, UpdaterError> {
    let mut attrs = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name = input[name_start..i].to_owned();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            return Err(UpdaterError::InvalidArg(format!(
                "malformed xml attribute `{name}`"
            )));
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            return Err(UpdaterError::InvalidArg(format!(
                "missing quote for xml attribute `{name}`"
            )));
        }
        let quote = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return Err(UpdaterError::InvalidArg(format!(
                "unterminated quote for xml attribute `{name}`"
            )));
        }
        let value = unescape_xml(&input[val_start..i]);
        i += 1;
        attrs.push((name, value));
    }
    Ok(attrs)
}

fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// [`UpdateProvider`] adapter for Sparkle 2 `appcast.xml` feeds.
pub struct SparkleAppcastProvider {
    id: String,
    appcast_url: String,
    trusted_keys: Vec<TrustedPublicKey>,
    fetcher: Arc<dyn FeedFetcher>,
}

impl SparkleAppcastProvider {
    /// Constructs a [`SparkleAppcastProvider`] for `appcast_url`.
    ///
    /// Without trusted Ed25519 keys ([`Self::with_trusted_keys`]), `capabilities().supports_signatures`
    /// reports `false`.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        appcast_url: impl Into<String>,
        fetcher: Arc<dyn FeedFetcher>,
    ) -> Self {
        Self {
            id: id.into(),
            appcast_url: appcast_url.into(),
            trusted_keys: Vec::new(),
            fetcher,
        }
    }

    /// Configures trusted Sparkle 2 Ed25519 public keys, enabling strict `sparkle:edSignature`
    /// enforcement on enclosures and payload verification via [`Self::verify_downloaded_payload`].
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

    /// Verifies downloaded Sparkle payload bytes against the carried `sparkle:edSignature` and
    /// configured trusted Ed25519 public key(s).
    pub fn verify_downloaded_payload(
        &self,
        info: &UpdateInfo,
        payload: &[u8],
        is_delta: bool,
    ) -> Result<(), UpdaterError> {
        if self.trusted_keys.is_empty() {
            return Err(UpdaterError::InvalidSignature(
                "no trusted Ed25519 public keys configured on SparkleAppcastProvider".into(),
            ));
        }
        let sig = if is_delta {
            info.delta_signature.as_deref()
        } else {
            info.signature.as_deref()
        }
        .ok_or_else(|| {
            UpdaterError::InvalidSignature("sparkle update missing `edSignature`".into())
        })?;
        verify_ed25519_raw(&self.trusted_keys, payload, sig)
    }

    /// Evaluates raw `appcast.xml` bytes against `ctx`, picking the highest eligible `<item>`.
    pub fn evaluate_appcast_bytes(
        &self,
        raw: &[u8],
        ctx: &CheckContext,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        let items = parse_appcast_xml(raw)?;
        let current = SemVer::parse(&ctx.current_version)?;
        let expected_os = sparkle_os_from_target(&ctx.target_platform);

        let mut best: Option<(SemVer, SparkleItem)> = None;
        for item in items {
            if let Some(os) = item.enclosure.os.as_deref()
                && let Some(want) = expected_os
                && !os.eq_ignore_ascii_case(want)
            {
                continue;
            }
            if let Some(ch) = item.channel.as_deref()
                && !ch.eq_ignore_ascii_case(&ctx.channel)
            {
                continue;
            }
            let Ok(ver) = SemVer::parse(&item.short_version) else {
                continue;
            };
            if ver.is_prerelease() && !ctx.options.allow_prerelease {
                continue;
            }
            if ver <= current {
                continue;
            }
            if best.as_ref().is_none_or(|(bv, _)| ver > *bv) {
                best = Some((ver, item));
            }
        }

        let Some((_, item)) = best else {
            return Ok(None);
        };

        validate_update_url("enclosure.url", &item.enclosure.url)?;
        if !self.trusted_keys.is_empty() {
            let sig = item.enclosure.ed_signature.as_deref().ok_or_else(|| {
                UpdaterError::InvalidSignature(
                    "sparkle enclosure missing required `sparkle:edSignature`".into(),
                )
            })?;
            validate_ed25519_sig_format(sig)?;
        }

        let matching_delta = item.deltas.iter().find(|d| {
            d.delta_from
                .as_deref()
                .is_some_and(|from| from == ctx.current_version)
        });
        if let Some(delta) = matching_delta {
            validate_update_url("delta.url", &delta.url)?;
            if !self.trusted_keys.is_empty() {
                let dsig = delta.ed_signature.as_deref().ok_or_else(|| {
                    UpdaterError::InvalidSignature(
                        "sparkle delta enclosure missing required `sparkle:edSignature`".into(),
                    )
                })?;
                validate_ed25519_sig_format(dsig)?;
            }
        }

        let kind = if matching_delta.is_some() {
            UpdateKind::NativeDelta
        } else {
            UpdateKind::NativeFull
        };

        let format = PayloadFormat::infer_from_url(&item.enclosure.url);
        Ok(Some(UpdateInfo {
            update_id: format!("sparkle-{}-{}", item.short_version, item.version),
            kind,
            version: item.short_version,
            sequence: item
                .version
                .parse::<u64>()
                .unwrap_or_else(|_| ctx.current_sequence.saturating_add(1)),
            release_notes: item.description,
            published_at_unix_s: None,
            download_size_bytes: item.enclosure.length,
            delta_size_bytes: matching_delta.map(|d| d.length),
            mandatory: false,
            sha256_hex: String::new(),
            download_url: item.enclosure.url,
            delta_url: matching_delta.map(|d| d.url.clone()),
            delta_sha256_hex: None,
            signature: item.enclosure.ed_signature,
            delta_signature: matching_delta.and_then(|d| d.ed_signature.clone()),
            assets_url: None,
            assets_sha256_hex: None,
            provider_id: self.id.clone(),
            format,
        }))
    }
}

impl UpdateProvider for SparkleAppcastProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn supported_kinds(&self) -> &[UpdateKind] {
        &[UpdateKind::NativeFull, UpdateKind::NativeDelta]
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_deltas: true,
            supports_rollout: false,
            supports_signatures: !self.trusted_keys.is_empty(),
            supports_ota: false,
        }
    }

    fn check(&self, ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
        validate_update_url("appcast_url", &self.appcast_url)?;
        let raw = self
            .fetcher
            .fetch_bytes(&self.appcast_url, MAX_MANIFEST_BYTES as usize)?;
        self.evaluate_appcast_bytes(&raw, ctx)
    }
}

fn validate_ed25519_sig_format(sig_b64: &str) -> Result<(), UpdaterError> {
    let decoded = base64::decode(sig_b64.trim()).map_err(|e| {
        UpdaterError::InvalidSignature(format!("invalid base64 sparkle:edSignature: {e}"))
    })?;
    if decoded.len() != 64 {
        return Err(UpdaterError::InvalidSignature(format!(
            "sparkle:edSignature must decode to 64 bytes, got {}",
            decoded.len()
        )));
    }
    Ok(())
}

fn sparkle_os_from_target(target: &str) -> Option<&'static str> {
    if target.starts_with("macos") || target.starts_with("darwin") {
        Some("macos")
    } else if target.starts_with("windows") {
        Some("windows")
    } else if target.starts_with("linux") {
        Some("linux")
    } else {
        None
    }
}
