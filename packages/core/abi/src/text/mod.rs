//! Shared text visibility predicates and bounded UTF-8/hex byte preview formatters consumed by
//! capability modules and DevTools inspectors.

use core::fmt::Write as _;

/// Returns `true` for zero-width and invisible formatting characters that carry no visible glyph
/// (`U+00AD`, `U+034F`, `U+180E`, `U+200B..=U+200D`, `U+2060`, `U+FEFF`).
#[must_use]
#[inline]
pub const fn is_zero_width_or_invisible_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}' | '\u{034F}' | '\u{180E}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}'
    )
}

/// Returns `true` when `s` contains at least one visible non-control, non-whitespace character
/// (excluding Unicode C1 controls and Bidi overrides/isolates; optionally also excluding
/// zero-width / invisible formatting characters when `reject_zero_width` is `true`).
#[must_use]
#[inline]
pub fn has_visible_text(s: &str, reject_zero_width: bool) -> bool {
    if s.is_ascii() {
        return s.bytes().any(|b| b > 0x20 && b != 0x7F);
    }
    s.chars().any(|ch| {
        !ch.is_control()
            && !ch.is_whitespace()
            && !nativeview_codec::is_unicode_disallowed_control_or_bidi(ch)
            && (!reject_zero_width || !is_zero_width_or_invisible_format(ch))
    })
}

/// Returns `true` when `name` is a single safe, non-traversal filename component across
/// Unix, Windows, and WASM targets: non-empty, not `.`, containing no `..` sequence, no path
/// separators or NUL bytes (`/`, `\`, `\0`), and no Windows drive prefix (`C:` / `C:foo`).
#[must_use]
#[inline]
pub fn is_single_filename_component(name: &str) -> bool {
    let bytes = name.as_bytes();
    let has_drive_prefix =
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    !name.is_empty()
        && name != "."
        && !has_drive_prefix
        && !name.contains("..")
        && !name.contains(['/', '\\', '\0'])
}

/// Formats `bytes` as a bounded human-readable preview, returning `(preview, is_utf8)`.
///
/// - Empty slices return `("", true)`.
/// - Valid UTF-8 containing no control characters other than `\n`, `\r`, `\t` is returned with
///   those whitespace controls escaped (`\n`, `\r`, `\t`), truncated to `max_chars` Unicode scalar
///   values with a trailing `"..."` when truncated (`is_utf8 = true`).
/// - All other binary payloads are formatted as lowercase `"0x..."` hex up to
///   `(max_chars / 2).max(8)` bytes with `"..."` appended when truncated (`is_utf8 = false`).
#[must_use]
pub fn format_bytes_preview(bytes: &[u8], max_chars: usize) -> (String, bool) {
    if bytes.is_empty() {
        return (String::new(), true);
    }
    if let Ok(text) = core::str::from_utf8(bytes)
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
    {
        let mut chars = text.chars();
        let mut out = String::with_capacity(text.len().min(max_chars.saturating_add(3)));
        for ch in chars.by_ref().take(max_chars) {
            match ch {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                other => out.push(other),
            }
        }
        if chars.next().is_some() {
            out.push_str("...");
        }
        return (out, true);
    }
    let max_bytes = (max_chars / 2).max(8);
    let shown = bytes.len().min(max_bytes);
    let extra = if bytes.len() > max_bytes { 3 } else { 0 };
    let mut hex = String::with_capacity(2 + shown.saturating_mul(2) + extra);
    hex.push_str("0x");
    for &b in &bytes[..shown] {
        let _ = write!(&mut hex, "{b:02x}");
    }
    if bytes.len() > max_bytes {
        hex.push_str("...");
    }
    (hex, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_visible_text_handles_ascii_bidi_whitespace_and_zero_width() {
        assert!(!has_visible_text("", true));
        assert!(!has_visible_text("   \t\r\n", false));
        assert!(has_visible_text("  a  ", true));
        assert!(!has_visible_text("\u{00A0}\u{202E}", false));
        assert!(!has_visible_text("\u{200B}\u{FEFF}", true));
        assert!(has_visible_text("\u{200B}", false));
        assert!(has_visible_text("\u{200B}ok", true));
    }

    #[test]
    fn format_bytes_preview_handles_empty_utf8_controls_truncation_and_hex() {
        assert_eq!(format_bytes_preview(&[], 16), (String::new(), true));
        assert_eq!(
            format_bytes_preview(b"a\nb\tc\rd", 16),
            ("a\\nb\\tc\\rd".to_owned(), true)
        );
        assert_eq!(format_bytes_preview(b"abcdef", 4), ("abcd...".to_owned(), true));
        assert_eq!(
            format_bytes_preview(&[0x00, 0xAB, 0xFF], 16),
            ("0x00abff".to_owned(), false)
        );
        assert_eq!(
            format_bytes_preview(&[1, 2, 3, 4, 5, 6, 7, 8, 9], 8),
            ("0x0102030405060708...".to_owned(), false)
        );
    }

    #[test]
    fn is_single_filename_component_enforces_cross_platform_safety() {
        for valid in ["demo_guest", "app.wasm", "app.wasm.br", ".hidden", "a-b_1.2", "foo:bar"] {
            assert!(is_single_filename_component(valid), "expected valid: {valid:?}");
        }
        for invalid in [
            "",
            ".",
            "..",
            "../escape",
            "a/b",
            "a\\b",
            "/abs",
            "\\abs",
            "foo..bar",
            "..hidden",
            "trail..",
            "bad\0name",
            "C:",
            "C:foo",
            "z:bar.wasm",
            "C:\\windows",
            "\\\\?\\C:\\foo",
        ] {
            assert!(!is_single_filename_component(invalid), "expected invalid: {invalid:?}");
        }
    }
}
