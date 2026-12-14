//! `[assets]` and `[apple.app_clip.assets]` configuration in `nativeview.toml`.
//!
//! Controls whether `<app>/assets/` files are packaged inside the app bundle (`bundle`), split
//! between local bundle (`bundle_include` globs) and content-addressed remote storage (`hybrid`),
//! or served entirely from remote storage (`remote`), emitting `assets.nvmanifest` in non-bundle
//! modes.

use serde::Deserialize;

use super::validate::validate_non_empty_label;
use super::ManifestError;

#[cfg(test)]
mod tests;

/// Asset delivery strategy declared in `[assets].mode` (or `[apple.app_clip.assets].mode`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AssetDeliveryMode {
    /// All `<app>/assets/` files are copied into the app bundle (default).
    #[default]
    Bundle,
    /// Files matching `bundle_include` stay in the app bundle; all others are staged for CDN
    /// upload under `cdn-assets/<sha256>/<rel>` and indexed in `assets.nvmanifest`.
    Hybrid,
    /// All `<app>/assets/` files are staged for CDN upload under `cdn-assets/<sha256>/<rel>`
    /// and indexed in `assets.nvmanifest`.
    Remote,
}

impl AssetDeliveryMode {
    /// Parses a manifest `mode` string (`"bundle"`, `"hybrid"`, or `"remote"`).
    pub fn parse(field: &'static str, raw: &str) -> Result<Self, ManifestError> {
        match raw.trim() {
            "bundle" => Ok(Self::Bundle),
            "hybrid" => Ok(Self::Hybrid),
            "remote" => Ok(Self::Remote),
            other => Err(ManifestError::InvalidField {
                field,
                reason: format!(
                    "invalid asset mode '{other}' (expected \"bundle\", \"hybrid\", or \"remote\")"
                ),
            }),
        }
    }

    /// Canonical lowercase string spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bundle => "bundle",
            Self::Hybrid => "hybrid",
            Self::Remote => "remote",
        }
    }

    /// Returns `true` when this mode requires `base_url` and emits `assets.nvmanifest` +
    /// `cdn-assets/`.
    #[must_use]
    pub const fn uses_remote(self) -> bool {
        matches!(self, Self::Hybrid | Self::Remote)
    }
}

/// Validated `[assets]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AssetsSection {
    /// Asset delivery mode (`Bundle`, `Hybrid`, or `Remote`).
    pub mode: AssetDeliveryMode,
    /// Base URL for remote assets (required when `mode` is `Hybrid` or `Remote`; trailing `/`
    /// trimmed).
    pub base_url: Option<String>,
    /// Optional glob patterns matching relative asset paths that remain bundled in `Hybrid` mode.
    pub bundle_include: Vec<String>,
}

/// Validated `[apple.app_clip.assets]` partial override section.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AssetsOverride {
    /// Optional delivery mode override.
    pub mode: Option<AssetDeliveryMode>,
    /// Optional base URL override.
    pub base_url: Option<String>,
    /// Optional `bundle_include` override (replaces parent list when present).
    pub bundle_include: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawAssetsSection {
    pub(crate) mode: Option<String>,
    pub(crate) base_url: Option<String>,
    pub(crate) bundle_include: Option<Vec<String>>,
}

impl AssetsSection {
    /// Applies an optional `[apple.app_clip.assets]` override on top of this `[assets]` section.
    #[must_use]
    pub fn with_override(&self, overlay: Option<&AssetsOverride>) -> Self {
        let Some(ov) = overlay else {
            return self.clone();
        };
        Self {
            mode: ov.mode.unwrap_or(self.mode),
            base_url: ov.base_url.clone().or_else(|| self.base_url.clone()),
            bundle_include: ov
                .bundle_include
                .clone()
                .unwrap_or_else(|| self.bundle_include.clone()),
        }
    }
}

pub(crate) fn parse_assets_section(
    raw: Option<RawAssetsSection>,
) -> Result<AssetsSection, ManifestError> {
    let Some(raw) = raw else {
        return Ok(AssetsSection::default());
    };
    let mode = match raw.mode.as_deref() {
        Some(s) => AssetDeliveryMode::parse("assets.mode", s)?,
        None => AssetDeliveryMode::Bundle,
    };
    let base_url = raw
        .base_url
        .as_deref()
        .map(|u| validate_assets_base_url("assets.base_url", u))
        .transpose()?;
    let bundle_include = validate_bundle_include(
        "assets.bundle_include",
        raw.bundle_include.unwrap_or_default(),
    )?;
    let section = AssetsSection { mode, base_url, bundle_include };
    validate_resolved_assets("assets.base_url", &section)?;
    Ok(section)
}

pub(crate) fn parse_app_clip_assets_override(
    raw: Option<RawAssetsSection>,
    base: &AssetsSection,
) -> Result<Option<AssetsOverride>, ManifestError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let mode = raw
        .mode
        .as_deref()
        .map(|s| AssetDeliveryMode::parse("apple.app_clip.assets.mode", s))
        .transpose()?;
    let base_url = raw
        .base_url
        .as_deref()
        .map(|u| validate_assets_base_url("apple.app_clip.assets.base_url", u))
        .transpose()?;
    let bundle_include = raw
        .bundle_include
        .map(|patterns| validate_bundle_include("apple.app_clip.assets.bundle_include", patterns))
        .transpose()?;
    let overlay = AssetsOverride { mode, base_url, bundle_include };
    let resolved = base.with_override(Some(&overlay));
    validate_resolved_assets("apple.app_clip.assets.base_url", &resolved)?;
    Ok(Some(overlay))
}

fn validate_resolved_assets(
    base_url_field: &'static str,
    section: &AssetsSection,
) -> Result<(), ManifestError> {
    if section.mode.uses_remote() && section.base_url.is_none() {
        return Err(ManifestError::InvalidField {
            field: base_url_field,
            reason: format!(
                "base_url is required when assets mode is \"{}\"",
                section.mode.as_str()
            ),
        });
    }
    Ok(())
}

/// Validates a remote asset `base_url`:
/// - Must be `https://<host>...`, OR `http://localhost...` / `http://127.0.0.1...` / `http://[::1]...`
///   for local development.
/// - Must not contain whitespace, query (`?`), fragment (`#`), or userinfo (`@`).
/// - Trailing `/` characters are stripped for canonical URL joining.
pub(crate) fn validate_assets_base_url(
    field: &'static str,
    raw: &str,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    if trimmed.chars().any(char::is_whitespace)
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid base_url '{trimmed}' (must not contain whitespace, '?', or '#')"
            ),
        });
    }
    let (is_https, rest) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid base_url '{trimmed}' (must start with 'https://', or 'http://localhost' / 'http://127.0.0.1' for local dev)"
            ),
        });
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid base_url '{trimmed}' (expected a valid host without embedded credentials)"
            ),
        });
    }
    if !is_https && !is_local_dev_authority(authority) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "insecure http:// base_url '{trimmed}' is only allowed for localhost or 127.0.0.1 (use https:// for remote hosts)"
            ),
        });
    }
    Ok(trimmed.trim_end_matches('/').to_owned())
}

fn is_local_dev_authority(authority: &str) -> bool {
    if let Some(rest) = authority.strip_prefix("[::1]") {
        return rest.is_empty() || is_valid_port_suffix(rest);
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    let host_ok = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1";
    let port_ok = match port {
        None => true,
        Some(p) => !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()),
    };
    host_ok && port_ok
}

fn is_valid_port_suffix(suffix: &str) -> bool {
    suffix
        .strip_prefix(':')
        .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn validate_bundle_include(
    field: &'static str,
    raw: Vec<String>,
) -> Result<Vec<String>, ManifestError> {
    let mut out = Vec::with_capacity(raw.len());
    for pat in raw {
        let clean = validate_non_empty_label(field, &pat)?;
        if clean.starts_with('/')
            || clean.contains('\\')
            || clean.split('/').any(|seg| seg == "..")
        {
            return Err(ManifestError::InvalidField {
                field,
                reason: format!(
                    "invalid bundle_include glob '{clean}' (must be a relative forward-slash pattern without '..' or leading '/')"
                ),
            });
        }
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    Ok(out)
}
