//! URI trimming, scheme stripping, path decoding, and the single hardened relative-path validator
//! shared by every directory-rooted [`super::AssetSource`] (`file://`, `asset://`, `nv-path://`).
//! Native ports (`path.h`, `NvAssetPath.java`, Dart `NvAssetPath`) mirror these rules
//! exactly; `packages/modules/assets/tests/fixtures/*.tsv` holds the shared parity vectors.

use nativeview_abi::strip_prefix_ignore_ascii_case;

use super::AssetError;

/// The directory every platform resolves `asset://<rel>` under: `<exe dir>/assets` on desktop,
/// the app crate's `assets/` shipped next to the web document (`nv build --target web`, `nv dev`),
/// Flutter's `assets/<rel>` bundle keys, and Android's `AssetManager` root.
pub const APP_ASSET_DIR: &str = "assets";

/// The whitespace every URI consumer trims: ASCII space, `\t`, `\n`, `\v` (0x0B), `\f`, `\r`.
/// Deliberately not [`str::trim`] (which also strips Unicode spaces such as NBSP or U+2003), so
/// every platform port agrees byte for byte.
#[inline]
pub const fn is_uri_ascii_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// `uri` without leading/trailing [`is_uri_ascii_space`] bytes.
#[inline]
pub fn trim_uri_ascii(uri: &str) -> &str {
    uri.trim_matches(|c: char| c.is_ascii() && is_uri_ascii_space(c as u8))
}

/// The payload after `scheme` (e.g. `"asset://"`, matched ASCII case-insensitively) of the
/// [`trim_uri_ascii`]-trimmed `uri`, or `None` for any other URI.
#[inline]
pub fn strip_uri_scheme<'a>(uri: &'a str, scheme: &str) -> Option<&'a str> {
    strip_prefix_ignore_ascii_case(trim_uri_ascii(uri), scheme)
}

/// `true` for a Windows reserved device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0`-`COM9`,
/// `LPT0`-`LPT9`, `COM¹²³`, `LPT¹²³`; ASCII case-insensitive), judged on the segment's stem before
/// its first `.` with trailing spaces ignored, as Windows does (`nul.txt`, `con .log`).
pub fn is_windows_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or_default().trim_end_matches(' ');
    let (Some(head), Some(tail)) = (stem.get(..3), stem.get(3..)) else {
        return false;
    };
    let named = ["con", "prn", "aux", "nul"].iter().any(|n| head.eq_ignore_ascii_case(n));
    if tail.is_empty() {
        return named;
    }
    (head.eq_ignore_ascii_case("com") || head.eq_ignore_ascii_case("lpt"))
        && (matches!(tail.as_bytes(), [b'0'..=b'9']) || matches!(tail, "¹" | "²" | "³"))
}

/// Validates a relative asset path (e.g. `"icons/logo.png"`). In this order: empty →
/// [`AssetError::InvalidUri`]; a NUL byte, a leading `/`, any `\`, or any `:` (drive prefixes,
/// NTFS alternate data streams) → [`AssetError::PathTraversal`]; then per segment: empty →
/// [`AssetError::InvalidUri`]; `.`, `..`, or a [Windows device name](is_windows_device_name) →
/// [`AssetError::PathTraversal`].
pub fn validate_relative_asset_path(rel: &str) -> Result<&str, AssetError> {
    if rel.is_empty() {
        return Err(AssetError::InvalidUri("empty relative asset path".into()));
    }
    let bytes = rel.as_bytes();
    if bytes[0] == b'/' || bytes.iter().any(|b| matches!(b, 0 | b'\\' | b':')) {
        return Err(AssetError::PathTraversal);
    }
    for segment in rel.split('/') {
        if segment.is_empty() {
            return Err(AssetError::InvalidUri(format!("empty path segment in '{rel}'")));
        }
        if segment == ".." || segment == "." || is_windows_device_name(segment) {
            return Err(AssetError::PathTraversal);
        }
    }
    Ok(rel)
}

/// The `file://` URI of an absolute local path, the inverse of `FileAssetSource::resolve_path`:
/// hosts that hand out bare paths (a captured photo in the temp directory) become loadable image
/// or asset sources. `windows` selects Windows path rules (`C:\dir\a b.jpg` →
/// `file:///C:/dir/a%20b.jpg`; pass `cfg!(windows)` for this platform). Windows extended-length
/// paths lose their `\\?\` prefix (`\\?\UNC\server\share` becomes the UNC path
/// `\\server\share`), and only the `:` of a drive letter (`X:` at the start) stays literal. Bytes
/// outside RFC 3986 unreserved characters and `/` are percent-encoded, so `#`, `?`, `%` and any
/// other `:` in file names survive.
pub fn file_uri_for_path(path: &str, windows: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let path = if windows {
        let path = match path.strip_prefix(r"\\?\UNC\") {
            Some(unc) => format!(r"\\{unc}"),
            None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
        };
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let has_drive = windows && matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
    let mut uri = String::with_capacity(path.len() + 8);
    uri.push_str(if path.starts_with('/') { "file://" } else { "file:///" });
    for (i, byte) in path.bytes().enumerate() {
        let drive_colon = has_drive && i == 1;
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') || drive_colon {
            uri.push(char::from(byte));
        } else {
            uri.push('%');
            uri.push(char::from(HEX[usize::from(byte >> 4)]));
            uri.push(char::from(HEX[usize::from(byte & 0xF)]));
        }
    }
    uri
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
