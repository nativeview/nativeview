//! URI path decoding and the single hardened relative-path validator shared by every
//! directory-rooted [`super::AssetSource`] (`file://`, `asset://`, `nv-path://`).

use super::AssetError;

/// Validates a relative asset path (e.g. `"icons/logo.png"`), rejecting empty strings, absolute
/// paths, any `\`, NUL bytes, `.`/`..` components, empty segments, and Windows drive prefixes.
pub fn validate_relative_asset_path(rel: &str) -> Result<&str, AssetError> {
    if rel.is_empty() {
        return Err(AssetError::InvalidUri("empty relative asset path".into()));
    }
    let bytes = rel.as_bytes();
    if bytes.contains(&0) || bytes[0] == b'/' || bytes.contains(&b'\\') {
        return Err(AssetError::PathTraversal);
    }
    for segment in rel.split('/') {
        if segment.is_empty() {
            return Err(AssetError::InvalidUri(format!("empty path segment in '{rel}'")));
        }
        let sb = segment.as_bytes();
        if segment == ".." || segment == "." || (sb.len() >= 2 && sb[0].is_ascii_alphabetic() && sb[1] == b':') {
            return Err(AssetError::PathTraversal);
        }
    }
    Ok(rel)
}

/// Percent-decodes a URI path (`%XX`), rejecting malformed escapes ([`AssetError::InvalidUri`]),
/// NUL bytes ([`AssetError::PathTraversal`]), and non-UTF-8 results
/// ([`AssetError::InvalidEncoding`]) instead of substituting replacement characters.
pub fn percent_decode_path(input: &str) -> Result<String, AssetError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = if bytes[i] == b'%' {
            let hex = input
                .get(i + 1..i + 3)
                .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| AssetError::InvalidUri(format!("malformed percent escape in '{input}'")))?;
            i += 3;
            u8::from_str_radix(hex, 16).map_err(|_| AssetError::InvalidEncoding)?
        } else {
            i += 1;
            bytes[i - 1]
        };
        if byte == 0 {
            return Err(AssetError::PathTraversal);
        }
        out.push(byte);
    }
    String::from_utf8(out).map_err(|_| AssetError::InvalidEncoding)
}

/// Percent-decodes then validates a relative asset path (`asset://` / `nv-path://` payloads), so
/// `%2e%2e` and `%2f` escapes cannot bypass [`validate_relative_asset_path`].
pub fn decode_relative_asset_path(rel: &str) -> Result<String, AssetError> {
    let decoded = percent_decode_path(rel)?;
    validate_relative_asset_path(&decoded)?;
    Ok(decoded)
}
