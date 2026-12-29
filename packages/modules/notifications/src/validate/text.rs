//! Control, bidi, and invisible-character classes, and the sanitizers that strip them from
//! titles and bodies.

use std::borrow::Cow;

#[inline]
pub(super) const fn is_ascii_control(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}

#[inline]
const fn is_body_disallowed_control(b: u8) -> bool {
    (b < 0x20 && b != b'\n' && b != b'\t') || b == 0x7F
}

#[inline]
pub(super) const fn is_id_byte_disallowed(b: u8) -> bool {
    b <= 0x20 || b == 0x7F
}

pub(super) use nativeview_abi::codec::is_unicode_disallowed_control_or_bidi;
pub(super) use nativeview_abi::is_zero_width_or_invisible_format;

#[inline]
pub(super) fn has_visible_content(s: &str) -> bool {
    nativeview_abi::has_visible_text(s, true)
}

#[inline]
fn sanitize_text(input: &str, allow_multiline: bool) -> Cow<'_, str> {
    let disallowed_ascii = if allow_multiline {
        is_body_disallowed_control
    } else {
        is_ascii_control
    };
    if input.is_ascii() {
        if !input.bytes().any(disallowed_ascii) {
            return Cow::Borrowed(input);
        }
        let mut out = String::with_capacity(input.len());
        for &b in input.as_bytes() {
            if !disallowed_ascii(b) {
                out.push(b as char);
            }
        }
        return Cow::Owned(out);
    }
    let disallowed_char = |ch: char| {
        (ch.is_ascii() && disallowed_ascii(ch as u8)) || is_unicode_disallowed_control_or_bidi(ch)
    };
    if !input.chars().any(disallowed_char) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if !disallowed_char(ch) {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

/// Strips ASCII control characters, Unicode C1 controls (`U+0080..=U+009F`), Bidi
/// overrides/isolates/marks, and `U+2028`/`U+2029` from single-line notification text
/// (`title`, `subtitle`, action labels, channel names).
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` contains no disallowed
/// characters (single byte scan for ASCII inputs).
#[inline]
pub fn sanitize_single_line(input: &str) -> Cow<'_, str> {
    sanitize_text(input, false)
}

/// Strips disallowed ASCII control characters, Unicode C1 controls, Bidi overrides/isolates/marks,
/// and `U+2028`/`U+2029` from notification `body` or reply text while preserving `\n` and `\t`.
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` is already clean.
#[inline]
pub fn sanitize_body(input: &str) -> Cow<'_, str> {
    sanitize_text(input, true)
}
