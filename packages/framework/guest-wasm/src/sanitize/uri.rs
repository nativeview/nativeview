//! Zero-allocation URI, SSRF, `data:`, `asset://`, font-family, webview, and link validation.

use std::borrow::Cow;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use nativeview_codec::hex_nibble;
use nativeview_http::{parse_url, SsrfPolicy};

use crate::error::SanitizeError;

use super::{Nv02Sanitizer, MAX_SANITIZED_URI_BYTES};

/// Canonical local verified-slot asset base preserving sanitized `asset://<rel>` URIs so OTA
/// guests resolve images and fonts directly through [`VerifiedSlotAssetSource`] with zero network.
pub const OTA_VERIFIED_ASSET_BASE: &str = "asset://";

/// Allowed inline `data:` MIME types (explicitly excludes `image/svg+xml` and `text/html`).
const ALLOWED_DATA_MEDIA_PREFIXES: &[&str] = &[
    "data:image/png",
    "data:image/jpeg",
    "data:image/webp",
    "data:image/gif",
    "data:font/woff2",
    "data:font/woff",
    "data:font/ttf",
    "data:font/otf",
    "data:application/font-woff",
];

impl Nv02Sanitizer {
    /// Validates and optionally rewrites one `ImageSrc`, video, or font URI string.
    ///
    /// Performs zero heap allocations when `raw` is an allowed `https://`, dev-loopback `http://`,
    /// or `data:` URI requiring no rewrite.
    pub fn sanitize_uri<'a>(
        &self,
        context: &'static str,
        raw: &'a str,
    ) -> Result<Cow<'a, str>, SanitizeError> {
        if raw.is_empty() {
            return Ok(Cow::Borrowed(""));
        }
        if raw.len() > self.config.max_data_uri_bytes.max(MAX_SANITIZED_URI_BYTES) {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URI exceeds maximum byte length".into(),
            });
        }
        if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URI contains ASCII control characters".into(),
            });
        }
        let trimmed = raw.trim();
        if trimmed.len() != raw.len() {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URI must not contain leading or trailing whitespace".into(),
            });
        }

        if starts_with_ascii_ci(trimmed, "asset://") {
            let rel = &trimmed[8..];
            let clean_rel = validate_asset_rel(context, rel)?;
            let base = self.normalized_asset_base.as_deref().ok_or_else(|| {
                SanitizeError::InvalidAssetBase(
                    "asset:// URI used without manifest.asset_base".into(),
                )
            })?;
            if base == OTA_VERIFIED_ASSET_BASE {
                if trimmed.starts_with(OTA_VERIFIED_ASSET_BASE) {
                    return Ok(Cow::Borrowed(trimmed));
                }
                return Ok(Cow::Owned(format!("{OTA_VERIFIED_ASSET_BASE}{clean_rel}")));
            }
            let rewritten = format!("{base}{clean_rel}");
            validate_http_or_https(context, &rewritten, self.config.allow_local_dev)?;
            return Ok(Cow::Owned(rewritten));
        }

        if starts_with_ascii_ci(trimmed, "data:") {
            if trimmed.len() > self.config.max_data_uri_bytes {
                return Err(SanitizeError::OversizedDataUri {
                    len: trimmed.len(),
                    max: self.config.max_data_uri_bytes,
                });
            }
            let allowed_mime = ALLOWED_DATA_MEDIA_PREFIXES.iter().any(|p| {
                starts_with_ascii_ci(trimmed, p)
                    && matches!(trimmed.as_bytes().get(p.len()), Some(b';' | b','))
            });
            if !allowed_mime {
                return Err(SanitizeError::ForbiddenUri {
                    context,
                    reason: "disallowed data: MIME type".into(),
                });
            }
            return Ok(Cow::Borrowed(trimmed));
        }

        if starts_with_ascii_ci(trimmed, "https://") || starts_with_ascii_ci(trimmed, "http://") {
            if trimmed.len() > MAX_SANITIZED_URI_BYTES {
                return Err(SanitizeError::ForbiddenUri {
                    context,
                    reason: "URL exceeds maximum length".into(),
                });
            }
            validate_http_or_https(context, trimmed, self.config.allow_local_dev)?;
            return Ok(Cow::Borrowed(trimmed));
        }

        Err(SanitizeError::ForbiddenUri {
            context,
            reason: format!(
                "disallowed URI scheme or relative path `{}`",
                trimmed.chars().take(24).collect::<String>()
            ),
        })
    }

    /// Sanitizes an `nv.typography.font_family` CSS fallback list: plain family names pass through
    /// with zero allocations; every comma-separated item that resembles a URI or filesystem path
    /// (trimmed or quoted, relative `./`/`../`, `/`, `\`, `:`, or `url(...)`) is validated through
    /// [`Self::sanitize_uri`].
    pub fn sanitize_font_family<'a>(&self, val: &'a str) -> Result<Cow<'a, str>, SanitizeError> {
        if val.is_empty() {
            return Ok(Cow::Borrowed(""));
        }
        if val.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(SanitizeError::ForbiddenUri {
                context: "nv.typography.font_family",
                reason: "font family contains ASCII control characters".into(),
            });
        }

        let mut rewritten_parts: Option<Vec<Cow<'a, str>>> = None;
        for (idx, part) in val.split(',').enumerate() {
            let trimmed = part.trim();
            let unquoted = strip_matching_quotes(trimmed);
            let looks_like_uri_or_path = unquoted.contains(':')
                || unquoted.contains("..")
                || unquoted.contains('/')
                || unquoted.contains('\\')
                || starts_with_ascii_ci(unquoted, "url(");

            if !looks_like_uri_or_path {
                if let Some(ref mut parts) = rewritten_parts {
                    parts.push(Cow::Borrowed(trimmed));
                }
                continue;
            }

            let sanitized = self.sanitize_uri("nv.typography.font_family", unquoted)?;
            match sanitized {
                Cow::Borrowed(_) => {
                    if let Some(ref mut parts) = rewritten_parts {
                        parts.push(Cow::Borrowed(trimmed));
                    }
                }
                Cow::Owned(new_uri) => {
                    let parts = rewritten_parts.get_or_insert_with(|| {
                        val.split(',')
                            .take(idx)
                            .map(|p| Cow::Borrowed(p.trim()))
                            .collect()
                    });
                    parts.push(Cow::Owned(new_uri));
                }
            }
        }

        match rewritten_parts {
            None => Ok(Cow::Borrowed(val)),
            Some(parts) => {
                let mut out = String::new();
                for (i, p) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(p);
                }
                Ok(Cow::Owned(out))
            }
        }
    }

    /// Validates an `nv.web_view.initial_url` string: allows `""`, `"about:blank"`, or a valid
    /// `https://` URL (or loopback `http://` in local dev mode) passing SSRF policy checks.
    pub fn sanitize_webview_initial_url<'a>(
        &self,
        raw: &'a str,
    ) -> Result<Cow<'a, str>, SanitizeError> {
        if raw.is_empty() || raw == "about:blank" {
            return Ok(Cow::Borrowed(raw));
        }
        validate_http_or_https("nv.web_view.initial_url", raw, self.config.allow_local_dev)?;
        Ok(Cow::Borrowed(raw))
    }

    /// Validates an `nv.link.href` string: allows `""`, `https://`, `http://`, `mailto:`, `tel:`,
    /// root-relative in-app routes (`/` excluding protocol-relative `//` and `/\`), fragment
    /// anchors (`#...`), and query-relative links (`?...`); blocks `nv://`, `file://`,
    /// `javascript:`, `data:`, protocol-relative smuggling, backslashes, and custom schemes.
    pub fn sanitize_link_href<'a>(&self, raw: &'a str) -> Result<Cow<'a, str>, SanitizeError> {
        if raw.is_empty() {
            return Ok(Cow::Borrowed(""));
        }
        if raw.len() > MAX_SANITIZED_URI_BYTES {
            return Err(SanitizeError::ForbiddenUri {
                context: "nv.link.href",
                reason: "link href exceeds maximum length".into(),
            });
        }
        if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(SanitizeError::ForbiddenUri {
                context: "nv.link.href",
                reason: "link href contains ASCII control characters".into(),
            });
        }
        let trimmed = raw.trim();
        if trimmed.len() != raw.len() {
            return Err(SanitizeError::ForbiddenUri {
                context: "nv.link.href",
                reason: "link href must not contain leading or trailing whitespace".into(),
            });
        }
        if starts_with_ascii_ci(trimmed, "https://") || starts_with_ascii_ci(trimmed, "http://") {
            let _ = parse_http_url_zero_alloc("nv.link.href", trimmed)?;
            return Ok(Cow::Borrowed(trimmed));
        }
        if starts_with_ascii_ci(trimmed, "mailto:") {
            let rest = &trimmed[7..];
            if !rest.is_empty() {
                return Ok(Cow::Borrowed(trimmed));
            }
        }
        if starts_with_ascii_ci(trimmed, "tel:") {
            let rest = &trimmed[4..];
            if !rest.is_empty() {
                return Ok(Cow::Borrowed(trimmed));
            }
        }
        if !trimmed.contains('\\')
            && ((trimmed.starts_with('/') && !trimmed.starts_with("//"))
                || trimmed.starts_with('#')
                || trimmed.starts_with('?'))
        {
            return Ok(Cow::Borrowed(trimmed));
        }
        Err(SanitizeError::ForbiddenUri {
            context: "nv.link.href",
            reason: format!(
                "disallowed link href scheme `{}`",
                trimmed.chars().take(24).collect::<String>()
            ),
        })
    }
}

#[inline]
fn strip_matching_quotes(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2 && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\'')) {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// ASCII case-insensitive prefix test without heap allocation.
#[inline]
pub(crate) fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// Validates and normalizes `manifest.asset_base`, accepting either `"asset://"` (for locally
/// verified OTA slot assets) or an HTTPS (or dev loopback) base URL passing SSRF policy.
pub(crate) fn normalize_asset_base(raw: &str, allow_local_dev: bool) -> Result<String, SanitizeError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case(OTA_VERIFIED_ASSET_BASE) {
        return Ok(OTA_VERIFIED_ASSET_BASE.to_owned());
    }
    validate_http_or_https("manifest.asset_base", trimmed, allow_local_dev)
        .map_err(|e| SanitizeError::InvalidAssetBase(e.to_string()))?;
    let parsed = parse_url(trimmed, MAX_SANITIZED_URI_BYTES)
        .map_err(|e| SanitizeError::InvalidAssetBase(e.to_string()))?;
    let mut out = parsed.to_url_string();
    if !out.ends_with('/') {
        out.push('/');
    }
    Ok(out)
}

/// Enforces `SsrfPolicy` on a host literal (IPv4/IPv6/loopback hostname) without allocation.
pub(crate) fn check_host_ssrf(host: &str, allow_local_dev: bool) -> bool {
    let stripped = host.trim_start_matches('[').trim_end_matches(']');
    let stripped = stripped.strip_suffix('.').unwrap_or(stripped);
    if !allow_local_dev && is_loopback_host(stripped) {
        return false;
    }
    if let Ok(ip) = stripped.parse::<IpAddr>() {
        let ssrf = if allow_local_dev {
            SsrfPolicy::AllowLoopback
        } else {
            SsrfPolicy::BlockNonGlobal
        };
        return nativeview_http::is_ip_allowed(ip, ssrf);
    }
    is_plain_hostname(stripped)
}

/// Whether every URL parser reads `host` as this name. WebViews and media players also take
/// `127.1`, `2130706433`, `0x7f.1`, percent-encoded and full-width digits for an IP address, so a
/// name has only unreserved ASCII, and its last label is no number (WHATWG URL, "ends in a number").
fn is_plain_hostname(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or(host);
    let number = last.bytes().all(|b| b.is_ascii_digit())
        || last.strip_prefix(['0']).and_then(|rest| rest.strip_prefix(['x', 'X'])).is_some_and(|hex| {
            hex.bytes().all(|b| b.is_ascii_hexdigit())
        });
    !number && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Zero-allocation syntax + scheme + SSRF validation for `https://` / `http://` URLs.
pub(crate) fn validate_http_or_https(
    context: &'static str,
    url: &str,
    allow_local_dev: bool,
) -> Result<(), SanitizeError> {
    let (is_https, host) = parse_http_url_zero_alloc(context, url)?;
    if !is_https && (!allow_local_dev || !is_loopback_host(host)) {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "plain http:// is forbidden outside local dev loopback".into(),
        });
    }
    if !check_host_ssrf(host, allow_local_dev) {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "target host or IP address is blocked by SSRF policy".into(),
        });
    }
    Ok(())
}

/// Zero-allocation structural HTTP/HTTPS URL parser returning `(is_https, host_without_brackets)`.
fn parse_http_url_zero_alloc<'a>(
    context: &'static str,
    url: &'a str,
) -> Result<(bool, &'a str), SanitizeError> {
    if url.is_empty() || url.len() > MAX_SANITIZED_URI_BYTES {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL is empty or exceeds maximum length".into(),
        });
    }
    if url.bytes().any(|b| b <= 0x1F || b == 0x7F) {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL contains ASCII control characters".into(),
        });
    }
    let (is_https, rest) = if starts_with_ascii_ci(url, "https://") {
        (true, &url[8..])
    } else if starts_with_ascii_ci(url, "http://") {
        (false, &url[7..])
    } else {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL must use http:// or https:// scheme".into(),
        });
    };

    let without_frag = rest.split('#').next().unwrap_or(rest);
    let (authority, tail) = match without_frag.find(['/', '?']) {
        Some(idx) => (&without_frag[..idx], &without_frag[idx..]),
        None => (without_frag, ""),
    };
    if authority.is_empty() {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL is missing host authority".into(),
        });
    }
    if authority.contains('@') {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL userinfo credentials are forbidden".into(),
        });
    }
    if authority.bytes().any(|b| b == b' ' || b == b'\\') {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL authority contains illegal whitespace or backslash".into(),
        });
    }
    if tail.bytes().any(|b| b == b' ') {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "URL path/query contains unencoded space".into(),
        });
    }

    let (host, port_opt) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "unterminated IPv6 host literal".into(),
            });
        };
        let ip_str = &after_open[..close];
        if ip_str.parse::<Ipv6Addr>().is_err() {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "invalid IPv6 host literal".into(),
            });
        }
        let after_close = &after_open[close + 1..];
        let port = if after_close.is_empty() {
            None
        } else if let Some(p) = after_close.strip_prefix(':') {
            Some(p)
        } else {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "unexpected characters after IPv6 host literal".into(),
            });
        };
        (ip_str, port)
    } else if let Some((h, p)) = authority.split_once(':') {
        if p.contains(':') {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "invalid authority with multiple colons".into(),
            });
        }
        (h, Some(p))
    } else {
        (authority, None)
    };

    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
    {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "invalid URL host".into(),
        });
    }
    if let Some(p_str) = port_opt {
        let Ok(p) = p_str.parse::<u16>() else {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "invalid URL port".into(),
            });
        };
        if p == 0 {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "URL port must be non-zero".into(),
            });
        }
    }
    Ok((is_https, host))
}

/// Validates `<rel>` from `asset://<rel>` against raw and percent-encoded path traversal.
pub(crate) fn validate_asset_rel<'a>(
    context: &'static str,
    rel: &'a str,
) -> Result<&'a str, SanitizeError> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains('?')
        || rel.contains('#')
    {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "asset:// path must be a non-empty relative path without query/fragment".into(),
        });
    }
    let decoded = percent_decode_strict(rel).ok_or_else(|| SanitizeError::ForbiddenUri {
        context,
        reason: "malformed percent-encoding in asset:// path".into(),
    })?;
    if decoded.bytes().any(|b| b < 0x20 || b == 0x7F || b == b'\\') {
        return Err(SanitizeError::ForbiddenUri {
            context,
            reason: "forbidden control or backslash byte in asset:// path".into(),
        });
    }
    for seg in decoded.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(SanitizeError::ForbiddenUri {
                context,
                reason: "path traversal or empty segment in asset:// path".into(),
            });
        }
    }
    Ok(rel)
}

/// Strictly percent-decodes UTF-8 bytes, rejecting malformed `%` sequences or invalid UTF-8.
pub(crate) fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Returns `true` if `host` is a loopback hostname (`localhost`, `*.localhost`) or loopback IP.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if h.len() > ".localhost".len()
        && h.as_bytes()[h.len() - ".localhost".len()..].eq_ignore_ascii_case(b".localhost")
    {
        return true;
    }
    if let Ok(v4) = h.parse::<Ipv4Addr>() {
        return v4.is_loopback();
    }
    if let Ok(v6) = h.parse::<Ipv6Addr>() {
        return v6.is_loopback();
    }
    false
}
