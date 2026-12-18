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

/// Returns `true` for Unicode C1 controls (`U+0080..=U+009F`), Bidi overrides/isolates/marks
/// (`U+061C`, `U+200E..=U+200F`, `U+202A..=U+202E`, `U+2066..=U+2069`), and Unicode line/paragraph
/// separators (`U+2028..=U+2029`).
#[inline]
pub(super) const fn is_unicode_disallowed_control_or_bidi(ch: char) -> bool {
    matches!(
        ch,
        '\u{0080}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Returns `true` for zero-width and invisible formatting characters that carry no visible glyph.
#[inline]
pub(super) const fn is_zero_width_or_invisible_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}' | '\u{034F}' | '\u{180E}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}'
    )
}

#[inline]
pub(super) fn has_visible_content(s: &str) -> bool {
    if s.is_ascii() {
        return s.bytes().any(|b| !is_ascii_control(b) && b != b' ');
    }
    s.chars().any(|ch| {
        !ch.is_control()
            && !ch.is_whitespace()
            && !is_unicode_disallowed_control_or_bidi(ch)
            && !is_zero_width_or_invisible_format(ch)
    })
}

/// Strips ASCII control characters, Unicode C1 controls (`U+0080..=U+009F`), Bidi
/// overrides/isolates/marks, and `U+2028`/`U+2029` from single-line notification text
/// (`title`, `subtitle`, action labels, channel names).
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` contains no disallowed
/// characters (single byte scan for ASCII inputs).
#[inline]
pub fn sanitize_single_line(input: &str) -> Cow<'_, str> {
    if input.is_ascii() {
        if !input.bytes().any(is_ascii_control) {
            return Cow::Borrowed(input);
        }
        let mut out = String::with_capacity(input.len());
        for &b in input.as_bytes() {
            if !is_ascii_control(b) {
                out.push(b as char);
            }
        }
        return Cow::Owned(out);
    }
    if !input.chars().any(|ch| {
        (ch.is_ascii() && is_ascii_control(ch as u8)) || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if (ch.is_ascii() && is_ascii_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
        {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}

/// Strips disallowed ASCII control characters, Unicode C1 controls, Bidi overrides/isolates/marks,
/// and `U+2028`/`U+2029` from notification `body` or reply text while preserving `\n` and `\t`.
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` is already clean.
#[inline]
pub fn sanitize_body(input: &str) -> Cow<'_, str> {
    if input.is_ascii() {
        if !input.bytes().any(is_body_disallowed_control) {
            return Cow::Borrowed(input);
        }
        let mut out = String::with_capacity(input.len());
        for &b in input.as_bytes() {
            if !is_body_disallowed_control(b) {
                out.push(b as char);
            }
        }
        return Cow::Owned(out);
    }
    if !input.chars().any(|ch| {
        (ch.is_ascii() && is_body_disallowed_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if (ch.is_ascii() && is_body_disallowed_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
        {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}
