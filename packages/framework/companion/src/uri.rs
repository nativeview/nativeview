//! Canonical URI router for every Native View Companion entry point:
//! - `nv://pair?host=<addr>&quic=<udp>&wss=<tcp>&token=<tok>&w=<width>&h=<height>&cert_hash=<hex>`
//! - `nv://open?url=https%3A%2F%2F...`
//! - `https://<origin>/<path>` (Universal Link / Android App Link)
//! - `nv://home`

use std::fmt;

use nativeview_codec::hex_nibble;
use nativeview_guest_wasm::NormalizedTargetUrl;
use nativeview_wire_core::{parse_wire_uri, NvWireUri};

/// Maximum accepted raw URI byte length (8 KiB).
pub const MAX_COMPANION_URI_BYTES: usize = 8 * 1024;

/// Zero-allocation classification of an incoming URI string before full parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UriSchemeKind {
    /// `nv://home`
    NvHome,
    /// `nv://open?...`
    NvOpen,
    /// `nv://pair?...`
    NvPair,
    /// `https://...` Universal / App Link
    Https,
    /// `http://...` (permitted only for loopback targets in explicit local dev mode)
    Http,
    /// Empty or unrecognized scheme.
    Unknown,
}

/// Classifies the leading scheme/action of `raw` with zero heap allocations.
#[must_use]
pub fn classify_uri_scheme(raw: &str) -> UriSchemeKind {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_COMPANION_URI_BYTES {
        return UriSchemeKind::Unknown;
    }
    if let Some(rest) = strip_ascii_prefix(trimmed, "nv://") {
        let host = rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("");
        if host.eq_ignore_ascii_case("home") {
            return UriSchemeKind::NvHome;
        }
        if host.eq_ignore_ascii_case("open") {
            return UriSchemeKind::NvOpen;
        }
        if host.eq_ignore_ascii_case("pair") {
            return UriSchemeKind::NvPair;
        }
        return UriSchemeKind::Unknown;
    }
    if strip_ascii_prefix(trimmed, "https://").is_some() {
        return UriSchemeKind::Https;
    }
    if strip_ascii_prefix(trimmed, "http://").is_some() {
        return UriSchemeKind::Http;
    }
    UriSchemeKind::Unknown
}

/// Errors produced while parsing or validating a Companion URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UriError {
    /// Input was empty or exceeded [`MAX_COMPANION_URI_BYTES`].
    EmptyOrTooLong,
    /// Unrecognized URI scheme or `nv://` command.
    UnsupportedScheme(String),
    /// Missing required `url` or `route` parameter on `nv://open`.
    MissingUrlParam,
    /// Invalid route value supplied to `nv://open?route=...`.
    InvalidRouteParam(String),
    /// Invalid `%XX` percent-encoding or non-UTF-8 decoded sequence.
    InvalidPercentEncoding(String),
    /// Target URL failed normalization (`userinfo@`, non-HTTPS outside local dev, etc.).
    InvalidTargetUrl(String),
    /// `nv://pair` URI failed validation.
    InvalidPairUri(String),
}

impl fmt::Display for UriError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOrTooLong => write!(f, "URI is empty or exceeds {MAX_COMPANION_URI_BYTES} bytes"),
            Self::UnsupportedScheme(s) => write!(f, "unsupported URI scheme or command: {s}"),
            Self::MissingUrlParam => write!(
                f,
                "nv://open URI requires a non-empty `url` or `route` query parameter"
            ),
            Self::InvalidRouteParam(m) => write!(f, "invalid route parameter in nv://open: {m}"),
            Self::InvalidPercentEncoding(m) => write!(f, "invalid percent-encoding: {m}"),
            Self::InvalidTargetUrl(m) => write!(f, "invalid target URL: {m}"),
            Self::InvalidPairUri(m) => write!(f, "invalid nv://pair URI: {m}"),
        }
    }
}

impl std::error::Error for UriError {}

/// Canonical parsed action produced by [`CompanionUri::parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionUri {
    /// Detach any active guest or paired session and return to the Companion Launcher.
    Home,
    /// Load a sandboxed WASM guest from a validated origin URL.
    OpenUrl {
        /// Validated, normalized target URL (origin + route path).
        target: NormalizedTargetUrl,
    },
    /// Navigate the active app or workbench directly to an internal route (`nv://open?route=...`).
    OpenRoute {
        /// Normalized internal route starting with `'/'` (may include a `#fragment`).
        route: String,
    },
    /// Connect `SurfaceRuntime::pair_connect` to a local `cargo nv dev` workstation.
    Pair {
        /// Original validated `nv://pair?...` URI string passed to `pair_connect`.
        raw_uri: String,
        /// Structured `nativeview-wire-core` pair URI fields.
        parsed: NvWireUri,
    },
}

impl CompanionUri {
    /// Parses any supported Companion URI (`nv://home`, `nv://open?url=...`, `nv://pair?...`,
    /// `https://...`, or loopback `http://...` when `allow_local_dev` is `true`).
    pub fn parse(raw: &str, allow_local_dev: bool) -> Result<Self, UriError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_COMPANION_URI_BYTES {
            return Err(UriError::EmptyOrTooLong);
        }

        match classify_uri_scheme(trimmed) {
            UriSchemeKind::NvHome => Ok(Self::Home),
            UriSchemeKind::NvOpen => parse_nv_open(trimmed, allow_local_dev),
            UriSchemeKind::NvPair => parse_nv_pair(trimmed),
            UriSchemeKind::Https | UriSchemeKind::Http => {
                let target = NormalizedTargetUrl::parse(trimmed, allow_local_dev)
                    .map_err(|e| UriError::InvalidTargetUrl(e.to_string()))?;
                Ok(Self::OpenUrl { target })
            }
            UriSchemeKind::Unknown => {
                let prefix = trimmed.split("://").next().unwrap_or(trimmed);
                Err(UriError::UnsupportedScheme(prefix.to_owned()))
            }
        }
    }

    /// Formats a shareable canonical `nv://` deep link for this action (used by Dev Sheet
    /// "Copy Deep Link").
    #[must_use]
    pub fn to_deep_link(&self) -> String {
        match self {
            Self::Home => "nv://home".to_owned(),
            Self::OpenUrl { target } => format_open_deep_link(&target.full_url),
            Self::OpenRoute { route } => format_open_route_deep_link(route),
            Self::Pair { raw_uri, .. } => raw_uri.clone(),
        }
    }
}

/// Formats `nv://open?url=<percent-encoded-url>`.
#[must_use]
pub fn format_open_deep_link(target_url: &str) -> String {
    let mut out = String::with_capacity(14 + target_url.len() * 2);
    out.push_str("nv://open?url=");
    percent_encode_component(target_url, &mut out);
    out
}

/// Formats `nv://open?route=<percent-encoded-route>`.
#[must_use]
pub fn format_open_route_deep_link(route: &str) -> String {
    let trimmed = route.trim();
    let normalized = if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    };
    let mut out = String::with_capacity(16 + normalized.len() * 2);
    out.push_str("nv://open?route=");
    percent_encode_component(&normalized, &mut out);
    out
}

/// Strict RFC 3986 percent-decoding into a validated UTF-8 `String`.
///
/// Rejects truncated `%` escapes, non-hex digits, and invalid UTF-8 byte sequences.
pub fn percent_decode_utf8(input: &str) -> Result<String, UriError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(UriError::InvalidPercentEncoding(
                        "truncated `%` escape sequence".into(),
                    ));
                }
                let hi = hex_nibble(bytes[i + 1]).ok_or_else(|| {
                    UriError::InvalidPercentEncoding("non-hex high nibble in `%XX`".into())
                })?;
                let lo = hex_nibble(bytes[i + 2]).ok_or_else(|| {
                    UriError::InvalidPercentEncoding("non-hex low nibble in `%XX`".into())
                })?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
        .map_err(|_| UriError::InvalidPercentEncoding("decoded bytes are not valid UTF-8".into()))
}

fn percent_encode_component(input: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
}

fn strip_ascii_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    debug_assert!(prefix.is_ascii());
    if s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn parse_nv_open(trimmed: &str, allow_local_dev: bool) -> Result<CompanionUri, UriError> {
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let query = without_fragment
        .split_once('?')
        .map(|(_, q)| q)
        .ok_or(UriError::MissingUrlParam)?;

    let mut raw_url_param: Option<&str> = None;
    let mut raw_route_param: Option<&str> = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "url" && raw_url_param.is_none() {
                raw_url_param = Some(v);
            } else if k == "route" && raw_route_param.is_none() {
                raw_route_param = Some(v);
            }
        }
    }

    if let Some(encoded) = raw_url_param.filter(|s| !s.is_empty()) {
        let decoded = percent_decode_utf8(encoded)?;
        if decoded.len() > MAX_COMPANION_URI_BYTES {
            return Err(UriError::EmptyOrTooLong);
        }
        let target = NormalizedTargetUrl::parse(&decoded, allow_local_dev)
            .map_err(|e| UriError::InvalidTargetUrl(e.to_string()))?;
        return Ok(CompanionUri::OpenUrl { target });
    }

    if let Some(encoded_route) = raw_route_param.filter(|s| !s.is_empty()) {
        let decoded = percent_decode_utf8(encoded_route)?;
        let route = validate_open_route(&decoded)?;
        return Ok(CompanionUri::OpenRoute { route });
    }

    Err(UriError::MissingUrlParam)
}

fn validate_open_route(raw: &str) -> Result<String, UriError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_COMPANION_URI_BYTES {
        return Err(UriError::InvalidRouteParam("route must be non-empty".into()));
    }
    if trimmed.bytes().any(|b| b.is_ascii_control() || b == b'\\') {
        return Err(UriError::InvalidRouteParam(
            "route contains control characters or backslashes".into(),
        ));
    }
    if trimmed.starts_with("//") || trimmed.contains("://") || trimmed.contains("..") {
        return Err(UriError::InvalidRouteParam(
            "route must be an app-internal path without schemes or `..` traversal".into(),
        ));
    }
    let path_only = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    if path_only.contains(':') && !path_only.starts_with('/') {
        return Err(UriError::InvalidRouteParam(
            "route must not start with a URI scheme".into(),
        ));
    }
    Ok(if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    })
}

fn parse_nv_pair(trimmed: &str) -> Result<CompanionUri, UriError> {
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    if without_fragment
        .bytes()
        .any(|b| b.is_ascii_control() || b == b'\\')
    {
        return Err(UriError::InvalidPairUri(
            "nv://pair URI contains forbidden control or backslash characters".into(),
        ));
    }
    // Normalize leading scheme casing for `parse_wire_uri` which expects lowercase `nv://`.
    let normalized = if without_fragment.starts_with("nv://") {
        without_fragment.to_owned()
    } else if let Some(rest) = strip_ascii_prefix(without_fragment, "nv://") {
        format!("nv://{rest}")
    } else {
        return Err(UriError::InvalidPairUri("expected nv://pair scheme".into()));
    };

    let parsed = parse_wire_uri(&normalized)
        .map_err(|e| UriError::InvalidPairUri(e.to_string()))?;
    if parsed.host.is_empty()
        || parsed.host.bytes().any(|b| {
            b.is_ascii_control() || matches!(b, b'@' | b'/' | b' ' | b'?' | b'\\')
        })
        || parsed.token.bytes().any(|b| b.is_ascii_control())
    {
        return Err(UriError::InvalidPairUri(
            "invalid host or token in nv://pair URI".into(),
        ));
    }
    Ok(CompanionUri::Pair {
        raw_uri: normalized,
        parsed,
    })
}
