//! Single-source same-origin web URL/path validation, HTML `srcset` URL safety checks, and HTTP
//! header control-character detection shared across `nativeview-app`, `nativeview-web-delivery`,
//! `nativeview-web-pack`, and `nativeview-cli`.

/// Returns `true` if `value` contains any ASCII control byte (`< 0x20` or `0x7f`), including
/// `\r` and `\n`, which must never appear in HTTP headers, `_headers` files, or web URLs.
#[must_use]
pub fn contains_header_control_chars(value: &str) -> bool {
    value.bytes().any(|b| b < 0x20 || b == 0x7F)
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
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
        .any(|s| starts_with_ascii_ci(path_and_prefix, s))
    {
        return Err("forbidden URI scheme in URL/path");
    }
    let path_to_check = if starts_with_ascii_ci(path_and_prefix, "https://")
        || starts_with_ascii_ci(path_and_prefix, "http://")
    {
        if !allow_http_absolute {
            return Err("expected same-origin relative path, got absolute URL");
        }
        let after_scheme = path_and_prefix.split_once("://").map_or("", |(_, rest)| rest);
        let (authority, path_rest) = match after_scheme.find('/') {
            Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
            None => (after_scheme, ""),
        };
        if authority.is_empty() || authority.contains('@') {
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
