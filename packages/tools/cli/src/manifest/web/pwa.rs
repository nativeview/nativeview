//! Declarative `[web.pwa]` and `[web.images]` sections of `nativeview.toml` and strict URL/path
//! validation for PWA manifest fields, icons, and origin-root Service Workers.

use std::path::Path;

use nativeview_web_delivery::manifest::validate_same_origin_web_path;
use serde::Deserialize;

use crate::manifest::validate::{validate_non_empty_label, validate_rel_asset_path};
use crate::manifest::ManifestError;

/// W3C Web App Manifest `display` mode (`[web.pwa].display`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WebPwaDisplay {
    /// Fullscreen without browser chrome.
    Fullscreen,
    /// App-like standalone window (default).
    #[default]
    Standalone,
    /// Minimal navigation controls.
    MinimalUi,
    /// Standard browser tab.
    Browser,
}

impl WebPwaDisplay {
    /// Parses a W3C `display` mode (`fullscreen`, `standalone`, `minimal-ui`, `browser`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("fullscreen") {
            Ok(Self::Fullscreen)
        } else if trimmed.eq_ignore_ascii_case("standalone") {
            Ok(Self::Standalone)
        } else if trimmed.eq_ignore_ascii_case("minimal-ui") {
            Ok(Self::MinimalUi)
        } else if trimmed.eq_ignore_ascii_case("browser") {
            Ok(Self::Browser)
        } else {
            Err(ManifestError::InvalidField {
                field: "web.pwa.display",
                reason: format!(
                    "invalid display mode '{raw}' (expected one of: fullscreen, standalone, minimal-ui, browser)"
                ),
            })
        }
    }

    /// Canonical lowercase W3C `display` string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fullscreen => "fullscreen",
            Self::Standalone => "standalone",
            Self::MinimalUi => "minimal-ui",
            Self::Browser => "browser",
        }
    }
}

/// One `[[web.pwa.icons]]` icon entry emitted into `manifest.webmanifest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPwaIcon {
    /// Validated relative or root-relative URL/path (e.g. `"icons/maskable-512.png"`).
    pub src: String,
    /// Optional W3C `sizes` token list (e.g. `"512x512"`, `"192x192 512x512"`, `"any"`).
    pub sizes: Option<String>,
    /// Optional MIME type (e.g. `"image/png"`, `"image/webp"`, `"image/svg+xml"`).
    pub mime_type: Option<String>,
    /// Optional W3C `purpose` token list (e.g. `"maskable"`, `"any"`, `"any maskable"`).
    pub purpose: Option<String>,
}

/// Origin-root PWA Service Worker configuration (`[web.pwa].service_worker` or `[web].service_worker`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPwaServiceWorker {
    /// Optional relative path to a user-authored Service Worker script (validated against path
    /// traversal). When `None`, `nv build -t web` emits a push- and `NV_SKIP_WAITING`-ready `sw.js`.
    pub src: Option<String>,
    /// Optional registration scope (defaults to `[web.pwa].scope` or `"/"`).
    pub scope: Option<String>,
    /// Call `self.skipWaiting()` immediately during `install` (default `false`; opt-in via
    /// `{ type: "NV_SKIP_WAITING" }` message).
    pub immediate_skip_waiting: bool,
    /// Emit safe same-origin Web Push and `notificationclick` handlers in generated `sw.js`
    /// (default `true`).
    pub push_hooks: bool,
}

impl Default for WebPwaServiceWorker {
    fn default() -> Self {
        Self {
            src: None,
            scope: None,
            immediate_skip_waiting: false,
            push_hooks: true,
        }
    }
}

/// `[web.pwa]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WebPwaSection {
    /// Optional PWA manifest `name` override (defaults to `[app].name`).
    pub name: Option<String>,
    /// Optional PWA manifest `short_name` override (defaults to resolved `name`).
    pub short_name: Option<String>,
    /// Optional W3C Web App Manifest `id`.
    pub id: Option<String>,
    /// Optional human-readable app description.
    pub description: Option<String>,
    /// Optional `start_url` (defaults to `"."` when omitted).
    pub start_url: Option<String>,
    /// Optional navigation `scope` (e.g. `"/"` or `"/app/"`).
    pub scope: Option<String>,
    /// Optional `display` mode override (defaults to `standalone`).
    pub display: Option<WebPwaDisplay>,
    /// Optional `#RGB` / `#RRGGBB` / `#RRGGBBAA` `theme_color` override.
    pub theme_color: Option<String>,
    /// Optional `#RGB` / `#RRGGBB` / `#RRGGBBAA` `background_color` override.
    pub background_color: Option<String>,
    /// Additional declared manifest icons (including `purpose = "maskable"`).
    pub icons: Vec<WebPwaIcon>,
    /// Optional origin-root Service Worker (`sw.js`) staging configuration.
    pub service_worker: Option<WebPwaServiceWorker>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum RawWebPwaServiceWorker {
    Bool(bool),
    Path(String),
    Table(RawWebPwaServiceWorkerTable),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebPwaServiceWorkerTable {
    enabled: Option<bool>,
    src: Option<String>,
    scope: Option<String>,
    #[serde(default)]
    immediate_skip_waiting: bool,
    push_hooks: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebPwaIcon {
    src: String,
    sizes: Option<String>,
    #[serde(rename = "type")]
    mime_type: Option<String>,
    purpose: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebPwaSection {
    name: Option<String>,
    short_name: Option<String>,
    id: Option<String>,
    description: Option<String>,
    start_url: Option<String>,
    scope: Option<String>,
    display: Option<String>,
    theme_color: Option<String>,
    background_color: Option<String>,
    #[serde(default)]
    icons: Vec<RawWebPwaIcon>,
    service_worker: Option<RawWebPwaServiceWorker>,
}

/// Validates a PWA manifest URL/path (`start_url`, `scope`, `id`, `icons[].src`) via the
/// unified `nativeview-web-delivery` URL validator.
pub(crate) fn validate_pwa_url(
    field: &'static str,
    raw: &str,
    allow_http_absolute: bool,
) -> Result<String, ManifestError> {
    let trimmed = validate_same_origin_web_path(raw, allow_http_absolute).map_err(|reason| {
        ManifestError::InvalidField {
            field,
            reason: format!("invalid URL/path '{raw}': {reason}"),
        }
    })?;
    Ok(trimmed.to_owned())
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn validate_pwa_hex_color(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    let valid_len = matches!(bytes.len(), 4 | 5 | 7 | 9);
    if !valid_len || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid hex color '{raw}' (expected #RGB, #RGBA, #RRGGBB, or #RRGGBBAA)"
            ),
        });
    }
    Ok(trimmed.to_ascii_uppercase())
}

fn validate_pwa_icon_purpose(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("web.pwa.icons.purpose", raw)?;
    let mut tokens: Vec<&'static str> = Vec::new();
    for tok in trimmed.split_ascii_whitespace() {
        let canonical = if tok.eq_ignore_ascii_case("any") {
            "any"
        } else if tok.eq_ignore_ascii_case("maskable") {
            "maskable"
        } else if tok.eq_ignore_ascii_case("monochrome") {
            "monochrome"
        } else {
            return Err(ManifestError::InvalidField {
                field: "web.pwa.icons.purpose",
                reason: format!(
                    "invalid icon purpose token '{tok}' (expected any, maskable, or monochrome)"
                ),
            });
        };
        if !tokens.contains(&canonical) {
            tokens.push(canonical);
        }
    }
    if tokens.is_empty() {
        return Err(ManifestError::InvalidField {
            field: "web.pwa.icons.purpose",
            reason: "must not be empty".to_owned(),
        });
    }
    Ok(tokens.join(" "))
}

fn validate_pwa_icon_sizes(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("web.pwa.icons.sizes", raw)?;
    let mut tokens: Vec<String> = Vec::new();
    for tok in trimmed.split_ascii_whitespace() {
        if tok.eq_ignore_ascii_case("any") {
            tokens.push("any".to_owned());
            continue;
        }
        let Some((w, h)) = tok.split_once(['x', 'X']) else {
            return Err(ManifestError::InvalidField {
                field: "web.pwa.icons.sizes",
                reason: format!("invalid icon size '{tok}' (expected WxH like '512x512' or 'any')"),
            });
        };
        let valid_num = |s: &str| {
            !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_digit())
                && s.parse::<u32>().is_ok_and(|n| n > 0 && n <= 16_384)
        };
        if !valid_num(w) || !valid_num(h) {
            return Err(ManifestError::InvalidField {
                field: "web.pwa.icons.sizes",
                reason: format!("invalid icon dimensions '{tok}'"),
            });
        }
        tokens.push(format!("{w}x{h}"));
    }
    if tokens.is_empty() {
        return Err(ManifestError::InvalidField {
            field: "web.pwa.icons.sizes",
            reason: "must not be empty".to_owned(),
        });
    }
    Ok(tokens.join(" "))
}

fn validate_pwa_icon_mime(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("web.pwa.icons.type", raw)?;
    let valid = starts_with_ascii_ci(&trimmed, "image/")
        && trimmed.len() > "image/".len()
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'-' | b'.'));
    if !valid {
        return Err(ManifestError::InvalidField {
            field: "web.pwa.icons.type",
            reason: format!("invalid image MIME type '{raw}' (expected image/*)"),
        });
    }
    let mut lower = String::with_capacity(trimmed.len());
    for b in trimmed.bytes() {
        lower.push(b.to_ascii_lowercase() as char);
    }
    Ok(lower)
}

/// Infers a canonical image MIME type from a file path extension when `icons[].type` is omitted.
#[must_use]
pub fn infer_pwa_icon_mime(src: &str) -> Option<&'static str> {
    let path_only = src.split(['?', '#']).next().unwrap_or(src);
    let ext = Path::new(path_only).extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("png") {
        Some("image/png")
    } else if ext.eq_ignore_ascii_case("webp") {
        Some("image/webp")
    } else if ext.eq_ignore_ascii_case("avif") {
        Some("image/avif")
    } else if ext.eq_ignore_ascii_case("svg") {
        Some("image/svg+xml")
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        Some("image/jpeg")
    } else if ext.eq_ignore_ascii_case("ico") {
        Some("image/x-icon")
    } else {
        None
    }
}

pub(super) fn parse_service_worker(
    field_prefix: &'static str,
    raw: RawWebPwaServiceWorker,
) -> Result<Option<WebPwaServiceWorker>, ManifestError> {
    match raw {
        RawWebPwaServiceWorker::Bool(false) => Ok(None),
        RawWebPwaServiceWorker::Bool(true) => Ok(Some(WebPwaServiceWorker::default())),
        RawWebPwaServiceWorker::Path(path) => {
            let clean = validate_rel_asset_path(field_prefix, &path)?;
            Ok(Some(WebPwaServiceWorker {
                src: Some(clean),
                ..WebPwaServiceWorker::default()
            }))
        }
        RawWebPwaServiceWorker::Table(tbl) => {
            if tbl.enabled == Some(false) {
                return Ok(None);
            }
            let src = tbl
                .src
                .as_deref()
                .map(|p| validate_rel_asset_path("web.pwa.service_worker.src", p))
                .transpose()?;
            let scope = tbl
                .scope
                .as_deref()
                .map(|s| validate_pwa_url("web.pwa.service_worker.scope", s, false))
                .transpose()?;
            Ok(Some(WebPwaServiceWorker {
                src,
                scope,
                immediate_skip_waiting: tbl.immediate_skip_waiting,
                push_hooks: tbl.push_hooks.unwrap_or(true),
            }))
        }
    }
}

pub(super) fn parse_web_pwa_section(
    raw: Option<RawWebPwaSection>,
    top_level_sw: Option<RawWebPwaServiceWorker>,
) -> Result<Option<WebPwaSection>, ManifestError> {
    let top_sw = top_level_sw
        .map(|sw| parse_service_worker("web.service_worker", sw))
        .transpose()?
        .flatten();

    let Some(raw) = raw else {
        return Ok(top_sw.map(|sw| WebPwaSection {
            service_worker: Some(sw),
            ..WebPwaSection::default()
        }));
    };

    let pwa_sw = raw
        .service_worker
        .map(|sw| parse_service_worker("web.pwa.service_worker", sw))
        .transpose()?
        .flatten();
    if top_sw.is_some() && pwa_sw.is_some() {
        return Err(ManifestError::InvalidField {
            field: "web.pwa.service_worker",
            reason: "cannot set both [web].service_worker and [web.pwa].service_worker".to_owned(),
        });
    }

    let name = raw
        .name
        .as_deref()
        .map(|v| validate_non_empty_label("web.pwa.name", v))
        .transpose()?;
    let short_name = raw
        .short_name
        .as_deref()
        .map(|v| validate_non_empty_label("web.pwa.short_name", v))
        .transpose()?;
    let id = raw
        .id
        .as_deref()
        .map(|v| validate_pwa_url("web.pwa.id", v, true))
        .transpose()?;
    let description = raw
        .description
        .as_deref()
        .map(|v| validate_non_empty_label("web.pwa.description", v))
        .transpose()?;
    let start_url = raw
        .start_url
        .as_deref()
        .map(|v| validate_pwa_url("web.pwa.start_url", v, false))
        .transpose()?;
    let scope = raw
        .scope
        .as_deref()
        .map(|v| validate_pwa_url("web.pwa.scope", v, false))
        .transpose()?;
    let display = raw
        .display
        .as_deref()
        .map(WebPwaDisplay::parse)
        .transpose()?;
    let theme_color = raw
        .theme_color
        .as_deref()
        .map(|v| validate_pwa_hex_color("web.pwa.theme_color", v))
        .transpose()?;
    let background_color = raw
        .background_color
        .as_deref()
        .map(|v| validate_pwa_hex_color("web.pwa.background_color", v))
        .transpose()?;

    let mut icons = Vec::with_capacity(raw.icons.len());
    for icon in raw.icons {
        let src = validate_pwa_url("web.pwa.icons.src", &icon.src, false)?;
        let sizes = icon
            .sizes
            .as_deref()
            .map(validate_pwa_icon_sizes)
            .transpose()?;
        let mime_type = icon
            .mime_type
            .as_deref()
            .map(validate_pwa_icon_mime)
            .transpose()?
            .or_else(|| infer_pwa_icon_mime(&src).map(str::to_owned));
        let purpose = icon
            .purpose
            .as_deref()
            .map(validate_pwa_icon_purpose)
            .transpose()?;
        icons.push(WebPwaIcon {
            src,
            sizes,
            mime_type,
            purpose,
        });
    }

    Ok(Some(WebPwaSection {
        name,
        short_name,
        id,
        description,
        start_url,
        scope,
        display,
        theme_color,
        background_color,
        icons,
        service_worker: pwa_sw.or(top_sw),
    }))
}
