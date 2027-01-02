//! Portable RFC 2483 / RFC 3986 `text/uri-list` codec shared by Linux Wayland and X11 clipboards.
//! Compiled and unit-tested on every OS.

use nativeview_abi::codec::percent::{decode_utf8_no_nul, PercentDecodeError};
use nativeview_host_services::ServiceError;

use crate::contract::{MAX_FILE_LIST_COUNT, MAX_IMAGE_PNG_BYTES};

/// Encodes a list of filesystem paths or `file://` URIs into an RFC 2483 `text/uri-list` payload
/// (`\r\n`-terminated lines with RFC 3986 percent-encoding for raw paths).
#[must_use]
pub fn encode_uri_list(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(paths.iter().map(|p| p.len() + 16).sum());
    for entry in paths {
        if entry.starts_with("file://") {
            // Preserve already-formed file:// URIs while stripping any raw CR/LF.
            for &b in entry.as_bytes() {
                if b == b'\r' || b == b'\n' {
                    push_pct(&mut out, b);
                } else {
                    out.push(b);
                }
            }
        } else {
            out.extend_from_slice(b"file://");
            if !entry.starts_with('/') {
                out.push(b'/');
            }
            for &b in entry.as_bytes() {
                if is_uri_path_unreserved(b) {
                    out.push(b);
                } else {
                    push_pct(&mut out, b);
                }
            }
        }
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// Decodes an RFC 2483 `text/uri-list` payload into UTF-8 filesystem paths (for `file://` URIs)
/// or preserved non-`file://` URIs, skipping empty lines and `#` comments.
pub fn decode_uri_list(bytes: &[u8]) -> Result<Vec<String>, ServiceError> {
    if bytes.len() > MAX_IMAGE_PNG_BYTES {
        return Err(ServiceError::IoError(
            "remote clipboard uri-list exceeds 64 MiB limit".to_owned(),
        ));
    }
    let text = core::str::from_utf8(bytes)
        .map_err(|_| ServiceError::Codec("clipboard text/uri-list is not valid UTF-8".to_owned()))?;
    let mut paths = Vec::new();
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line).trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if paths.len() >= MAX_FILE_LIST_COUNT {
            return Err(ServiceError::IoError(
                "clipboard file list exceeds maximum entry count".to_owned(),
            ));
        }
        let decoded = if let Some(rest) = strip_file_uri_prefix(line) {
            percent_decode_utf8(rest)?
        } else {
            if line.as_bytes().contains(&0) {
                return Err(ServiceError::Codec(
                    "clipboard URI contains embedded NUL byte".to_owned(),
                ));
            }
            line.to_owned()
        };
        if !decoded.is_empty() {
            paths.push(decoded);
        }
    }
    Ok(paths)
}

#[inline]
const fn is_uri_path_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~' | b':')
}

#[inline]
fn push_pct(out: &mut Vec<u8>, b: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'%');
    out.push(HEX[(b >> 4) as usize]);
    out.push(HEX[(b & 0x0F) as usize]);
}

fn strip_file_uri_prefix(uri: &str) -> Option<&str> {
    let rest = uri
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("file://"))
        .map(|_| &uri[7..])?;
    if let Some(after_localhost) = rest
        .get(..9)
        .filter(|p| p.eq_ignore_ascii_case("localhost"))
        .and_then(|_| rest.get(9..))
        && after_localhost.starts_with('/')
    {
        return Some(after_localhost);
    }
    if rest.starts_with('/') {
        Some(rest)
    } else {
        None
    }
}

fn percent_decode_utf8(input: &str) -> Result<String, ServiceError> {
    decode_utf8_no_nul(input)
        .map(std::borrow::Cow::into_owned)
        .map_err(|err| match err {
            PercentDecodeError::TruncatedEscape(_) => {
                ServiceError::Codec("truncated percent-escape in file URI".to_owned())
            }
            PercentDecodeError::InvalidHex { .. } => {
                ServiceError::Codec("invalid hex digit in file URI percent-escape".to_owned())
            }
            PercentDecodeError::NulByte { escaped: true, .. } => {
                ServiceError::Codec("decoded file URI path contains NUL byte".to_owned())
            }
            PercentDecodeError::NulByte { escaped: false, .. } => {
                ServiceError::Codec("file URI contains embedded NUL byte".to_owned())
            }
            PercentDecodeError::InvalidUtf8 => {
                ServiceError::Codec("decoded file URI path is not valid UTF-8".to_owned())
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_roundtrip_spaces_unicode_comments_and_localhost() {
        let paths = vec![
            "/tmp/simple.png".to_owned(),
            "/tmp/My Photos/café 🚀 100%.png".to_owned(),
            "file:///var/data/pre%20encoded.txt".to_owned(),
        ];
        let encoded = encode_uri_list(&paths);
        let encoded_str = core::str::from_utf8(&encoded).unwrap();
        assert!(encoded_str.contains("file:///tmp/simple.png\r\n"));
        assert!(encoded_str.contains("My%20Photos/caf%C3%A9%20%F0%9F%9A%80%20100%25.png\r\n"));
        assert!(encoded_str.contains("file:///var/data/pre%20encoded.txt\r\n"));

        let decoded = decode_uri_list(&encoded).unwrap();
        assert_eq!(
            decoded,
            vec![
                "/tmp/simple.png".to_owned(),
                "/tmp/My Photos/café 🚀 100%.png".to_owned(),
                "/var/data/pre encoded.txt".to_owned(),
            ]
        );

        let with_comments = b"# comment line\r\n\r\nfile://localhost/tmp/a%20b.txt\n# trailing\n";
        assert_eq!(
            decode_uri_list(with_comments).unwrap(),
            vec!["/tmp/a b.txt".to_owned()]
        );
    }

    #[test]
    fn uri_list_rejects_malformed_escapes_and_nul() {
        for (bad, expected) in [
            (
                b"file:///tmp/bad%2\r\n".as_slice(),
                "truncated percent-escape in file URI",
            ),
            (
                b"file:///tmp/bad%ZZ.txt\r\n".as_slice(),
                "invalid hex digit in file URI percent-escape",
            ),
            (
                b"file:///tmp/bad%00.txt\r\n".as_slice(),
                "decoded file URI path contains NUL byte",
            ),
            (
                b"file:///tmp/bad\0.txt\r\n".as_slice(),
                "file URI contains embedded NUL byte",
            ),
            (
                b"file:///tmp/a%20b\0.txt\r\n".as_slice(),
                "file URI contains embedded NUL byte",
            ),
            (
                b"file:///tmp/bad%FF.txt\r\n".as_slice(),
                "decoded file URI path is not valid UTF-8",
            ),
        ] {
            assert_eq!(
                decode_uri_list(bad),
                Err(ServiceError::Codec(expected.to_owned())),
                "expected exact Codec error for {bad:?}"
            );
        }
        assert_eq!(
            decode_uri_list(b"file:///tmp/a+b.txt\r\n").unwrap(),
            vec!["/tmp/a+b.txt".to_owned()]
        );
    }
}
