//! RFC 3986 percent-decoding (`%XX`) and its `application/x-www-form-urlencoded` variant, in which
//! `+` stands for a space (query parameters, HTML form bodies), and `file:` URIs of local paths.

use std::borrow::Cow;
use std::fmt;

use crate::hex_nibble;

/// Error returned when percent-decoding encounters malformed escapes or invalid UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PercentDecodeError {
    /// A `%` escape did not have two following hex characters at byte offset `usize`.
    TruncatedEscape(usize),
    /// A `%` escape contained a non-hex character at byte offset `usize`.
    InvalidHex(usize),
    /// Decoded byte sequence was not valid UTF-8.
    InvalidUtf8,
}

impl fmt::Display for PercentDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedEscape(idx) => {
                write!(f, "truncated percent-escape at byte offset {idx}")
            }
            Self::InvalidHex(idx) => write!(f, "invalid hex digit in percent-escape at byte {idx}"),
            Self::InvalidUtf8 => write!(f, "percent-decoded bytes are not valid UTF-8"),
        }
    }
}

impl std::error::Error for PercentDecodeError {}

/// Strictly decodes RFC 3986 `%XX` escapes in `input`, returning `Cow::Borrowed` with zero
/// allocation when no `%` is present.
pub fn percent_decode(input: &str) -> Result<Cow<'_, str>, PercentDecodeError> {
    decode_strict(input, false)
}

/// Strictly decodes one `application/x-www-form-urlencoded` name or value: `%XX` escapes, and `+`
/// as a space.
pub fn form_decode(input: &str) -> Result<Cow<'_, str>, PercentDecodeError> {
    decode_strict(input, true)
}

/// Decodes one `application/x-www-form-urlencoded` name or value the way browsers do: a malformed
/// escape stays as written and invalid UTF-8 becomes U+FFFD.
#[must_use]
pub fn form_decode_lossy(input: &str) -> Cow<'_, str> {
    match decode(input, true, |_| None) {
        Ok(None) => Cow::Borrowed(input),
        Ok(Some(bytes)) => Cow::Owned(match String::from_utf8(bytes) {
            Ok(valid) => valid,
            Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
        }),
        // `on_malformed` returned `None` for every escape.
        Err(_) => Cow::Borrowed(input),
    }
}

fn decode_strict(input: &str, plus_is_space: bool) -> Result<Cow<'_, str>, PercentDecodeError> {
    match decode(input, plus_is_space, Some)? {
        None => Ok(Cow::Borrowed(input)),
        Some(bytes) => String::from_utf8(bytes)
            .map(Cow::Owned)
            .map_err(|_| PercentDecodeError::InvalidUtf8),
    }
}

/// The decoded bytes, or `None` when `input` has nothing to decode. `on_malformed` turns a malformed
/// escape into the error to return, or into `None` to keep its `%` as written.
fn decode(
    input: &str,
    plus_is_space: bool,
    on_malformed: impl Fn(PercentDecodeError) -> Option<PercentDecodeError>,
) -> Result<Option<Vec<u8>>, PercentDecodeError> {
    let bytes = input.as_bytes();
    let Some(first) = bytes.iter().position(|&b| b == b'%' || (plus_is_space && b == b'+')) else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..first]);
    let mut i = first;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => match escaped_byte(bytes, i) {
                Ok(byte) => {
                    out.push(byte);
                    i += 3;
                }
                Err(malformed) => {
                    if let Some(error) = on_malformed(malformed) {
                        return Err(error);
                    }
                    out.push(b'%');
                    i += 1;
                }
            },
            b'+' if plus_is_space => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    Ok(Some(out))
}

/// The byte written as `%XX` at `at`.
fn escaped_byte(bytes: &[u8], at: usize) -> Result<u8, PercentDecodeError> {
    let (Some(&hi), Some(&lo)) = (bytes.get(at + 1), bytes.get(at + 2)) else {
        return Err(PercentDecodeError::TruncatedEscape(at));
    };
    let hi = hex_nibble(hi).ok_or(PercentDecodeError::InvalidHex(at + 1))?;
    let lo = hex_nibble(lo).ok_or(PercentDecodeError::InvalidHex(at + 2))?;
    Ok((hi << 4) | lo)
}

/// The `file://` URI of an absolute local path, the inverse of `FileAssetSource::resolve_path` in `nativeview-resources`:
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_decoding_borrows_or_reports_the_offset() {
        assert!(matches!(percent_decode("a+b"), Ok(Cow::Borrowed("a+b"))));
        assert!(matches!(form_decode("plain"), Ok(Cow::Borrowed("plain"))));
        assert_eq!(percent_decode("a%2Fb+c").as_deref(), Ok("a/b+c"));
        assert_eq!(form_decode("foo%2Bbar+baz").as_deref(), Ok("foo+bar baz"));
        assert_eq!(form_decode("%C3%A4+").as_deref(), Ok("ä "));
        assert_eq!(percent_decode("%41").as_deref(), Ok("A"));
        for (input, error) in [
            ("ab%", PercentDecodeError::TruncatedEscape(2)),
            ("ab%4", PercentDecodeError::TruncatedEscape(2)),
            ("%G0", PercentDecodeError::InvalidHex(1)),
            ("%0G", PercentDecodeError::InvalidHex(2)),
            ("%FF", PercentDecodeError::InvalidUtf8),
        ] {
            assert_eq!(percent_decode(input), Err(error.clone()), "{input}");
            assert_eq!(form_decode(input), Err(error), "{input}");
        }
    }

    #[test]
    fn lossy_decoding_keeps_malformed_escapes() {
        for (input, decoded) in [
            ("Ship+docs", "Ship docs"),
            ("%", "%"),
            ("%4", "%4"),
            ("%ZZ+%41", "%ZZ A"),
            ("100%+sure", "100% sure"),
            ("%FF", "\u{FFFD}"),
            ("", ""),
        ] {
            assert_eq!(form_decode_lossy(input), decoded, "{input}");
        }
    }
}
