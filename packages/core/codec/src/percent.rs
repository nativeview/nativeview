//! Single RFC 3986 percent-encoding and `application/x-www-form-urlencoded` decoder with a typed
//! error and zero-allocation borrowing when the input needs no decoding.

use core::fmt;
use core::ops::ControlFlow;
use std::borrow::Cow;

use crate::hex_nibble;

/// Error returned when strict percent-decoding rejects malformed input, a forbidden NUL byte,
/// or decoded bytes that are not valid UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PercentDecodeError {
    /// A `%` escape did not have two following hex characters at byte offset `usize`.
    TruncatedEscape(usize),
    /// A `%` escape contained a non-hex character.
    InvalidHex {
        /// Byte offset of the invalid character in the input.
        offset: usize,
        /// `false` for the high nibble immediately after `%`, `true` for the low nibble.
        is_low: bool,
    },
    /// The input contained a forbidden NUL byte (`0x00` or `%00`).
    NulByte {
        /// Byte offset of the literal NUL byte (or the `%` of `%00`) in the input.
        offset: usize,
        /// `true` when produced by a `%00` escape, `false` for a literal `0x00` byte.
        escaped: bool,
    },
    /// Decoded byte sequence was not valid UTF-8.
    InvalidUtf8,
}

impl fmt::Display for PercentDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedEscape(idx) => {
                write!(f, "truncated percent-escape at byte offset {idx}")
            }
            Self::InvalidHex { offset, .. } => {
                write!(f, "invalid hex digit in percent-escape at byte {offset}")
            }
            Self::NulByte { offset, .. } => {
                write!(f, "percent-decoded input contains NUL byte at byte offset {offset}")
            }
            Self::InvalidUtf8 => f.write_str("percent-decoded bytes are not valid UTF-8"),
        }
    }
}

impl std::error::Error for PercentDecodeError {}

/// Policy controlling strict percent-decoding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PercentDecodeOptions {
    /// Decode `'+'` as ASCII space (`0x20`), as in `application/x-www-form-urlencoded`.
    pub plus_as_space: bool,
    /// Reject literal NUL (`0x00`) and `%00` escapes with [`PercentDecodeError::NulByte`].
    pub reject_nul: bool,
}

impl PercentDecodeOptions {
    /// Strict RFC 3986 percent-decoding (`'+'` stays literal, NUL bytes permitted).
    pub const RFC3986: Self = Self {
        plus_as_space: false,
        reject_nul: false,
    };
    /// Strict RFC 3986 percent-decoding rejecting literal and `%00`-encoded NUL bytes.
    pub const NO_NUL: Self = Self {
        plus_as_space: false,
        reject_nul: true,
    };
    /// Strict `application/x-www-form-urlencoded` decoding (`'+'` becomes ASCII space).
    pub const FORM: Self = Self {
        plus_as_space: true,
        reject_nul: false,
    };
}

#[inline]
fn decode_escape_strict(bytes: &[u8], i: usize) -> Result<u8, PercentDecodeError> {
    if i + 2 >= bytes.len() {
        return Err(PercentDecodeError::TruncatedEscape(i));
    }
    let hi = hex_nibble(bytes[i + 1]).ok_or(PercentDecodeError::InvalidHex {
        offset: i + 1,
        is_low: false,
    })?;
    let lo = hex_nibble(bytes[i + 2]).ok_or(PercentDecodeError::InvalidHex {
        offset: i + 2,
        is_low: true,
    })?;
    Ok((hi << 4) | lo)
}

#[inline]
fn decode_escape_lossy(bytes: &[u8], i: usize) -> Option<u8> {
    let hi = hex_nibble(*bytes.get(i + 1)?)?;
    let lo = hex_nibble(*bytes.get(i + 2)?)?;
    Some((hi << 4) | lo)
}

#[inline]
const fn shift_error(err: PercentDecodeError, delta: usize) -> PercentDecodeError {
    match err {
        PercentDecodeError::TruncatedEscape(i) => PercentDecodeError::TruncatedEscape(i + delta),
        PercentDecodeError::InvalidHex { offset, is_low } => PercentDecodeError::InvalidHex {
            offset: offset + delta,
            is_low,
        },
        PercentDecodeError::NulByte { offset, escaped } => PercentDecodeError::NulByte {
            offset: offset + delta,
            escaped,
        },
        PercentDecodeError::InvalidUtf8 => PercentDecodeError::InvalidUtf8,
    }
}

/// Streams each strictly decoded byte of `input` to `visit(offset, byte, was_percent_escaped)`.
///
/// Stops early and returns `Ok(ControlFlow::Break(val))` if `visit` breaks. Performs zero heap
/// allocations.
pub fn visit_strict_bytes<B>(
    input: &str,
    opts: PercentDecodeOptions,
    mut visit: impl FnMut(usize, u8, bool) -> ControlFlow<B>,
) -> Result<ControlFlow<B>, PercentDecodeError> {
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let start = i;
        let (byte, escaped) = if bytes[i] == b'%' {
            let b = decode_escape_strict(bytes, i)?;
            i += 3;
            (b, true)
        } else {
            let raw = bytes[i];
            i += 1;
            let b = if opts.plus_as_space && raw == b'+' {
                b' '
            } else {
                raw
            };
            (b, false)
        };
        if opts.reject_nul && byte == 0 {
            return Err(PercentDecodeError::NulByte {
                offset: start,
                escaped,
            });
        }
        if let ControlFlow::Break(stop) = visit(start, byte, escaped) {
            return Ok(ControlFlow::Break(stop));
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Strictly percent-decodes `input` into UTF-8 under `opts`.
///
/// Borrows `input` with zero heap allocation when nothing requires decoding (and no forbidden NUL
/// byte is present).
pub fn decode_utf8_with(
    input: &str,
    opts: PercentDecodeOptions,
) -> Result<Cow<'_, str>, PercentDecodeError> {
    let bytes = input.as_bytes();
    let mut first_special = None;
    for (i, &b) in bytes.iter().enumerate() {
        if opts.reject_nul && b == 0 {
            return Err(PercentDecodeError::NulByte {
                offset: i,
                escaped: false,
            });
        }
        if b == b'%' || (opts.plus_as_space && b == b'+') {
            first_special = Some(i);
            break;
        }
    }
    let Some(first) = first_special else {
        return Ok(Cow::Borrowed(input));
    };
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..first]);
    match visit_strict_bytes(&input[first..], opts, |_, byte, _| {
        out.push(byte);
        ControlFlow::<core::convert::Infallible>::Continue(())
    })
    .map_err(|err| shift_error(err, first))?
    {
        ControlFlow::Continue(()) => {}
        ControlFlow::Break(never) => match never {},
    }
    String::from_utf8(out)
        .map(Cow::Owned)
        .map_err(|_| PercentDecodeError::InvalidUtf8)
}

/// Strictly decodes RFC 3986 `%XX` escapes into UTF-8, borrowing when no `%` is present.
pub fn decode_utf8(input: &str) -> Result<Cow<'_, str>, PercentDecodeError> {
    decode_utf8_with(input, PercentDecodeOptions::RFC3986)
}

/// Strictly decodes RFC 3986 `%XX` escapes into UTF-8 while rejecting literal and `%00` NUL
/// bytes, borrowing when no `%` is present.
pub fn decode_utf8_no_nul(input: &str) -> Result<Cow<'_, str>, PercentDecodeError> {
    decode_utf8_with(input, PercentDecodeOptions::NO_NUL)
}

/// Strictly decodes one `application/x-www-form-urlencoded` name or value (`+` -> space, strict
/// `%XX` and UTF-8), borrowing when neither `%` nor `+` is present.
pub fn decode_form_utf8(input: &str) -> Result<Cow<'_, str>, PercentDecodeError> {
    decode_utf8_with(input, PercentDecodeOptions::FORM)
}

/// Strictly percent-decodes `input` into caller-owned `dst` without heap allocation.
///
/// Returns `Ok(None)` when `dst` is too small for the decoded bytes.
pub fn decode_utf8_into<'a>(
    input: &str,
    opts: PercentDecodeOptions,
    dst: &'a mut [u8],
) -> Result<Option<&'a str>, PercentDecodeError> {
    let mut len = 0usize;
    let flow = visit_strict_bytes(input, opts, |_, byte, _| {
        if len >= dst.len() {
            return ControlFlow::Break(());
        }
        dst[len] = byte;
        len += 1;
        ControlFlow::Continue(())
    })?;
    if flow.is_break() {
        return Ok(None);
    }
    core::str::from_utf8(&dst[..len])
        .map(Some)
        .map_err(|_| PercentDecodeError::InvalidUtf8)
}

fn decode_bytes_lossy_with(input: &str, plus_as_space: bool) -> Cow<'_, [u8]> {
    let bytes = input.as_bytes();
    let mut first_change = None;
    for (i, &b) in bytes.iter().enumerate() {
        if (plus_as_space && b == b'+')
            || (b == b'%' && decode_escape_lossy(bytes, i).is_some())
        {
            first_change = Some(i);
            break;
        }
    }
    let Some(first) = first_change else {
        return Cow::Borrowed(bytes);
    };
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..first]);
    let mut i = first;
    while i < bytes.len() {
        let b = bytes[i];
        if plus_as_space && b == b'+' {
            out.push(b' ');
            i += 1;
        } else if b == b'%'
            && let Some(decoded) = decode_escape_lossy(bytes, i)
        {
            out.push(decoded);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    Cow::Owned(out)
}

fn decode_utf8_lossy_with(input: &str, plus_as_space: bool) -> Cow<'_, str> {
    match decode_bytes_lossy_with(input, plus_as_space) {
        Cow::Borrowed(_) => Cow::Borrowed(input),
        Cow::Owned(bytes) => match String::from_utf8(bytes) {
            Ok(s) => Cow::Owned(s),
            Err(err) => Cow::Owned(String::from_utf8_lossy(err.as_bytes()).into_owned()),
        },
    }
}

/// Lossily percent-decodes `%XX` escapes into raw bytes, keeping malformed escapes verbatim.
///
/// Borrows `input.as_bytes()` with zero heap allocation when no valid `%XX` escape is present.
#[must_use]
pub fn decode_bytes_lossy(input: &str) -> Cow<'_, [u8]> {
    decode_bytes_lossy_with(input, false)
}

/// Lossily percent-decodes `%XX` escapes into UTF-8 (malformed escapes stay literal; invalid
/// UTF-8 sequences become U+FFFD). Borrows `input` with zero heap allocation when nothing changes.
#[must_use]
pub fn decode_utf8_lossy(input: &str) -> Cow<'_, str> {
    decode_utf8_lossy_with(input, false)
}

/// Lossily decodes an `application/x-www-form-urlencoded` name or value (`+` -> space, malformed
/// escapes stay literal, invalid UTF-8 becomes U+FFFD). Borrows with zero heap allocation when
/// nothing changes.
#[must_use]
pub fn decode_form_utf8_lossy(input: &str) -> Cow<'_, str> {
    decode_utf8_lossy_with(input, true)
}
