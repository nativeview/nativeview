//! Unicode mathematical alphabets (`\mathbb`, `\mathcal`, `\mathfrak`) and safe color parsing.

use nativeview_codec::hex_nibble;

use crate::ast::MathFontStyle;

use super::NAMED_COLOR_RGBA;

/// Maps an ASCII character to its Unicode blackboard-bold equivalent (`\mathbb{R}` → `ℝ`).
#[must_use]
pub const fn blackboard_bold_char(ch: char) -> Option<char> {
    match ch {
        'C' => Some('ℂ'),
        'H' => Some('ℍ'),
        'N' => Some('ℕ'),
        'P' => Some('ℙ'),
        'Q' => Some('ℚ'),
        'R' => Some('ℝ'),
        'Z' => Some('ℤ'),
        'A'..='Z' => char::from_u32(0x1D538 + (ch as u32 - 'A' as u32)),
        'a'..='z' => char::from_u32(0x1D552 + (ch as u32 - 'a' as u32)),
        '0'..='9' => char::from_u32(0x1D7D8 + (ch as u32 - '0' as u32)),
        _ => None,
    }
}

/// Maps an ASCII letter to its Unicode Mathematical Script (`\mathcal`) equivalent.
#[must_use]
pub const fn calligraphic_char(ch: char) -> Option<char> {
    match ch {
        'B' => Some('ℬ'),
        'E' => Some('ℰ'),
        'F' => Some('ℱ'),
        'H' => Some('ℋ'),
        'I' => Some('ℐ'),
        'L' => Some('ℒ'),
        'M' => Some('ℳ'),
        'R' => Some('ℛ'),
        'A'..='Z' => char::from_u32(0x1D49C + (ch as u32 - 'A' as u32)),
        _ => None,
    }
}

/// Maps an ASCII letter to its Unicode Mathematical Fraktur code point (`\mathfrak`).
#[must_use]
pub const fn fraktur_char(ch: char) -> Option<char> {
    match ch {
        'A' => Some('𝔄'),
        'B' => Some('𝔅'),
        'C' => Some('ℭ'),
        'D' => Some('𝔇'),
        'E' => Some('𝔈'),
        'F' => Some('𝔉'),
        'G' => Some('𝔊'),
        'H' => Some('ℌ'),
        'I' => Some('ℑ'),
        'J' => Some('𝔍'),
        'K' => Some('𝔎'),
        'L' => Some('𝔏'),
        'M' => Some('𝔐'),
        'N' => Some('𝔑'),
        'O' => Some('𝔒'),
        'P' => Some('𝔓'),
        'Q' => Some('𝔔'),
        'R' => Some('ℜ'),
        'S' => Some('𝔖'),
        'T' => Some('𝔗'),
        'U' => Some('𝔘'),
        'V' => Some('𝔙'),
        'W' => Some('𝔚'),
        'X' => Some('𝔛'),
        'Y' => Some('𝔜'),
        'Z' => Some('ℨ'),
        'a'..='z' => char::from_u32(0x1D51E + (ch as u32 - 'a' as u32)),
        _ => None,
    }
}

/// Converts text using Unicode mathematical alphabet code points when `style` requires it
/// (`\mathbb`, `\mathcal`, and `\mathfrak`). Other styles are applied via typography attributes.
#[must_use]
pub fn apply_unicode_math_alphabet(text: &str, style: MathFontStyle) -> String {
    match style {
        MathFontStyle::BlackboardBold => text
            .chars()
            .map(|ch| blackboard_bold_char(ch).unwrap_or(ch))
            .collect(),
        MathFontStyle::Calligraphic => text
            .chars()
            .map(|ch| calligraphic_char(ch).unwrap_or(ch))
            .collect(),
        MathFontStyle::Fraktur => text
            .chars()
            .map(|ch| fraktur_char(ch).unwrap_or(ch))
            .collect(),
        _ => text.to_owned(),
    }
}

/// Validates a color string from `\color{...}` / `\textcolor{...}` without allocating.
///
/// Accepts only safe CSS named colors and strict `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` hex
/// tokens so SVG attributes and CSS values can never be injected.
#[must_use]
pub fn validate_color(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return false;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if trimmed.eq_ignore_ascii_case("currentcolor") {
        return true;
    }
    NAMED_COLOR_RGBA
        .iter()
        .any(|(named, _)| named.eq_ignore_ascii_case(trimmed))
}

/// Parses a validated CSS color token into `(r, g, b, a)` bytes when it is a hex color or known name.
#[must_use]
pub fn parse_color_rgba(raw: &str) -> Option<(u8, u8, u8, u8)> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        let bytes = hex.as_bytes();
        return match bytes.len() {
            3 => Some((
                hex_nibble(bytes[0])? * 17,
                hex_nibble(bytes[1])? * 17,
                hex_nibble(bytes[2])? * 17,
                255,
            )),
            4 => Some((
                hex_nibble(bytes[0])? * 17,
                hex_nibble(bytes[1])? * 17,
                hex_nibble(bytes[2])? * 17,
                hex_nibble(bytes[3])? * 17,
            )),
            6 => Some((
                hex_byte(bytes[0], bytes[1])?,
                hex_byte(bytes[2], bytes[3])?,
                hex_byte(bytes[4], bytes[5])?,
                255,
            )),
            8 => Some((
                hex_byte(bytes[0], bytes[1])?,
                hex_byte(bytes[2], bytes[3])?,
                hex_byte(bytes[4], bytes[5])?,
                hex_byte(bytes[6], bytes[7])?,
            )),
            _ => None,
        };
    }
    NAMED_COLOR_RGBA
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(trimmed))
        .map(|(_, [r, g, b, a])| (*r, *g, *b, *a))
}

const fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo)) else {
        return None;
    };
    Some((h << 4) | l)
}
