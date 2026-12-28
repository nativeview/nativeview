//! URL resolution, HTML preload tag formatting, RFC 8288 Link URI escaping, and byte formatting
//! helpers shared by [`crate::manifest`] and [`crate::boot_plan`].

use crate::manifest::AssetRecord;

/// Joins `base_prefix` with a slash-separated relative asset path (`"assets/app.abc123.js"`).
pub fn resolve_asset_url(base_prefix: &str, rel_path: &str) -> String {
    let rel = rel_path.trim_start_matches('/');
    let trimmed = base_prefix.trim();
    if trimmed.is_empty() || trimmed == "/" {
        format!("/{rel}")
    } else if trimmed == "." || trimmed == "./" {
        format!("./{rel}")
    } else {
        format!("{}/{rel}", trimmed.trim_end_matches('/'))
    }
}

pub(crate) fn format_modulepreload(
    base_prefix: &str,
    record: &AssetRecord,
) -> (String, String, String) {
    format_modulepreload_tag(base_prefix, &record.path, record.integrity.as_deref())
}

pub(crate) fn format_modulepreload_tag(
    base_prefix: &str,
    rel_path: &str,
    integrity: Option<&str>,
) -> (String, String, String) {
    let href = resolve_asset_url(base_prefix, rel_path);
    let escaped = escape_attr(&href);
    let tag = match integrity {
        Some(sri) => format!(
            "<link rel=\"modulepreload\" href=\"{escaped}\" integrity=\"{}\" crossorigin=\"anonymous\">",
            escape_attr(sri),
        ),
        None => format!("<link rel=\"modulepreload\" href=\"{escaped}\">"),
    };
    (href, escaped, tag)
}

pub(crate) fn format_wasm_preload(
    base_prefix: &str,
    record: &AssetRecord,
) -> (String, String, String) {
    format_wasm_preload_tag(base_prefix, &record.path, record.integrity.as_deref())
}

pub(crate) fn format_wasm_preload_tag(
    base_prefix: &str,
    rel_path: &str,
    integrity: Option<&str>,
) -> (String, String, String) {
    let href = resolve_asset_url(base_prefix, rel_path);
    let escaped = escape_attr(&href);
    let tag = match integrity {
        Some(sri) => format!(
            "<link rel=\"preload\" href=\"{escaped}\" as=\"fetch\" integrity=\"{}\" crossorigin>",
            escape_attr(sri),
        ),
        None => format!("<link rel=\"preload\" href=\"{escaped}\" as=\"fetch\" crossorigin>"),
    };
    (href, escaped, tag)
}

pub(crate) fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Returns `true` if `value` contains any ASCII control byte (`< 0x20` or `0x7f`), including
/// `\r` and `\n`, which must never appear in HTTP headers or `_headers` files.
#[must_use]
pub fn contains_header_control_chars(value: &str) -> bool {
    value.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// Normalizes a public URL `base_path` into a root-relative prefix (either `""` for root or
/// `"/<segment/path>"` without a trailing slash), stripping leading `.` / `./` and ensuring a
/// leading `/`.
pub fn normalize_root_base_path(base_path: &str) -> String {
    let mut s = base_path.trim();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    if s == "." {
        s = "";
    }
    let trimmed = s.trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("/{trimmed}")
    }
}

/// Joins a normalized root-relative `base_path` with `rel_path`, always starting with `/`.
pub fn resolve_root_asset_url(base_path: &str, rel_path: &str) -> String {
    let base = normalize_root_base_path(base_path);
    let rel = rel_path.trim_start_matches('/');
    if rel.is_empty() {
        if base.is_empty() {
            "/".to_owned()
        } else {
            format!("{base}/")
        }
    } else {
        format!("{base}/{rel}")
    }
}

pub(crate) fn format_link_target_uri(base_path: &str, rel_path: &str) -> Option<String> {
    if contains_header_control_chars(base_path) || contains_header_control_chars(rel_path) {
        return None;
    }
    let trimmed = base_path.trim();
    let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        resolve_asset_url(trimmed, rel_path)
    } else {
        resolve_root_asset_url(trimmed, rel_path)
    };
    if contains_header_control_chars(&url) {
        return None;
    }
    let mut escaped = String::with_capacity(url.len());
    for ch in url.chars() {
        match ch {
            '<' => escaped.push_str("%3C"),
            '>' => escaped.push_str("%3E"),
            ' ' => escaped.push_str("%20"),
            _ => escaped.push(ch),
        }
    }
    Some(escaped)
}

pub(crate) fn escape_rfc8941_string(value: &str) -> Option<String> {
    if contains_header_control_chars(value) {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    Some(out)
}

pub(crate) fn fmt_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    }
}
