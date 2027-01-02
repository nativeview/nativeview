//! Single-source same-origin web URL/path validation, HTML `srcset` URL safety checks, and HTTP
//! header control-character detection shared across `nativeview-app`, `nativeview-web-delivery`,
//! `nativeview-web-pack`, and `nativeview-cli`.

/// Returns `true` if `value` contains any ASCII control byte (`< 0x20` or `0x7f`), including
/// `\r` and `\n`, which must never appear in HTTP headers, `_headers` files, or web URLs.
#[must_use]
pub fn contains_header_control_chars(value: &str) -> bool {
    value.bytes().any(|b| b < 0x20 || b == 0x7F)
}

const RASTER_IMAGE_DATA_PREFIXES: &[&str] = &[
    "data:image/png;", "data:image/jpeg;", "data:image/jpg;",
    "data:image/webp;", "data:image/gif;", "data:image/avif;",
];

/// ASCII case-insensitive prefix test without allocation.
#[must_use]
#[inline]
pub fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Returns `true` when `url` is a raster-only `data:image/{png,jpeg,jpg,webp,gif,avif};...,...`
/// URI carrying a comma payload delimiter (rejecting SVG, non-image, and comma-less `data:` URIs).
#[must_use]
#[inline]
pub fn is_safe_raster_image_data_url(url: &str) -> bool {
    RASTER_IMAGE_DATA_PREFIXES
        .iter()
        .any(|p| starts_with_ignore_ascii_case(url, p) && url.get(p.len()..).is_some_and(|rest| rest.contains(',')))
}

#[inline]
fn is_valid_port(port: &str) -> bool {
    port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

#[inline]
fn is_invisible_or_format_host_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3002}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FF01}'..='\u{FF0F}'
            | '\u{FF1A}'..='\u{FF20}'
            | '\u{FF3B}'..='\u{FF40}'
            | '\u{FF5B}'..='\u{FF65}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFF}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[inline]
fn is_allowed_host_char(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')
    } else {
        !c.is_control() && !c.is_whitespace() && !is_invisible_or_format_host_char(c)
    }
}

fn is_valid_http_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((ipv6, after)) = rest.split_once(']') else {
            return false;
        };
        if ipv6.parse::<core::net::Ipv6Addr>().is_err() {
            return false;
        }
        after.is_empty() || after.strip_prefix(':').is_some_and(is_valid_port)
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(h, p)| (h, Some(p)));
        let labels = host.strip_suffix('.').unwrap_or(host);
        !labels.is_empty()
            && !labels.starts_with('.')
            && !labels.ends_with('.')
            && !labels.contains("..")
            && labels.chars().all(is_allowed_host_char)
            && labels.chars().any(char::is_alphanumeric)
            && port.is_none_or(is_valid_port)
    }
}

/// Security helper for document `<head>` and asset resource URLs (`canonical`, `manifest`,
/// `apple-touch-icon`, `icon`, stylesheets, scripts, and preloads).
///
/// Permits only safe relative URLs, well-formed `http://` / `https://` URLs with a valid
/// userinfo-free host (strict IPv6 via [`core::net::Ipv6Addr`] or valid ASCII/IDNA domain host)
/// and optional port, and (when `allow_image_data` is `true`) raster-only
/// `data:image/{png,jpeg,jpg,webp,gif,avif};...,...` URIs. Rejects control characters and
/// non-ASCII whitespace anywhere in `raw` (before ASCII space trimming), backslashes,
/// protocol-relative `//` URLs, non-HTTP(S) schemes, and empty or malformed authorities.
/// Always performs zero heap allocations.
#[must_use]
pub fn is_safe_resource_url(raw: &str, allow_image_data: bool) -> bool {
    if raw.chars().any(|c| c.is_control() || (c.is_whitespace() && c != ' ')) {
        return false;
    }
    let url = raw.trim_matches(' ');
    if url.is_empty() || url.contains('\\') || url.starts_with("//") {
        return false;
    }
    let first = url.split(['/', '?', '#']).next().unwrap_or("");
    let Some((scheme, _)) = first.split_once(':') else {
        return true;
    };
    if allow_image_data && scheme.eq_ignore_ascii_case("data") {
        return is_safe_raster_image_data_url(url);
    }
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let Some(rest) = url.get(scheme.len()..).and_then(|s| s.strip_prefix("://")) else {
        return false;
    };
    is_valid_http_authority(rest.split(['/', '?', '#']).next().unwrap_or(""))
}

fn has_encoded_traversal(path: &str) -> bool {
    path.as_bytes().windows(3).any(|w| {
        w[0] == b'%'
            && (w.eq_ignore_ascii_case(b"%2e")
                || w.eq_ignore_ascii_case(b"%2f")
                || w.eq_ignore_ascii_case(b"%5c")
                || w == b"%00")
    })
}

/// Validates a same-origin relative web URL/path (or optional `http(s)://` URL when
/// `allow_http_absolute` is `true`). Rejects control chars (before trimming), whitespace,
/// backslashes, protocol-relative `//`, `..` traversal (literal or percent-encoded), and
/// dangerous URI schemes (`javascript:`, `data:`, `vbscript:`, `file:`, `blob:`, etc.).
pub fn validate_same_origin_web_path(
    raw: &str,
    allow_http_absolute: bool,
) -> Result<&str, &'static str> {
    if contains_header_control_chars(raw) {
        return Err("URL/path must not contain ASCII control characters");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL/path must not be empty");
    }
    if trimmed.len() > 256 * 1024 {
        return Err("URL/path exceeds maximum length");
    }
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err("URL/path must not contain whitespace or control characters");
    }
    if trimmed.contains('\\') || trimmed.starts_with("//") {
        return Err("URL/path must not contain backslashes or protocol-relative '//'");
    }
    let path_and_prefix = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    if ["javascript:", "data:", "vbscript:", "file:", "blob:"]
        .iter()
        .any(|s| starts_with_ignore_ascii_case(path_and_prefix, s))
    {
        return Err("forbidden URI scheme in URL/path");
    }
    let path_to_check = if starts_with_ignore_ascii_case(path_and_prefix, "https://")
        || starts_with_ignore_ascii_case(path_and_prefix, "http://")
    {
        if !allow_http_absolute {
            return Err("expected same-origin relative path, got absolute URL");
        }
        let after_scheme = path_and_prefix.split_once("://").map_or("", |(_, rest)| rest);
        let (authority, path_rest) = match after_scheme.find('/') {
            Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
            None => (after_scheme, ""),
        };
        if !is_valid_http_authority(authority) {
            return Err("invalid authority in URL");
        }
        path_rest
    } else {
        let first_seg = path_and_prefix.split('/').next().unwrap_or("");
        if first_seg.contains(':') {
            return Err("unsupported URI scheme in URL/path");
        }
        path_and_prefix
    };
    if has_encoded_traversal(path_to_check) {
        return Err("URL/path must not contain percent-encoded traversal sequences");
    }
    if path_to_check.split('/').any(|seg| seg == "..") {
        return Err("URL/path must not contain '..' path traversal");
    }
    Ok(trimmed)
}

/// Returns `true` when `url` is safe to embed inside an HTML `srcset` / `imagesrcset` candidate
/// (rejecting commas, whitespace, control chars, `javascript:`, `//`, backslashes, and `..`).
#[must_use]
pub fn is_safe_srcset_url(url: &str) -> bool {
    !url.contains(',') && validate_same_origin_web_path(url, true).is_ok()
}
