//! Zero-allocation inline hex color parser (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) and
//! contrast-safe swatch border solver reusing shared `nativeview_abi` hex decoding, WCAG
//! luminance, and `nativeview_style::color::composite` math.

use nativeview_abi::num::parse_hex_byte;
use nativeview_abi::{ColorRgba, hex_nibble, wcag_contrast_ratio, wcag_relative_luminance};
use nativeview_style::color::composite;

/// Parsed sRGB hex color token with metadata about its source precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedHexColor {
    /// Decoded 8-bit sRGB + alpha color.
    pub rgba: ColorRgba,
    /// Number of hex digits (`3`, `4`, `6`, or `8`).
    pub digit_count: u8,
    /// `true` when the token carried an explicit alpha channel (`#RGBA` or `#RRGGBBAA`).
    pub has_alpha: bool,
}

/// Byte span and decoded color of one hex token discovered inside an arbitrary string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HexTokenSpan {
    /// Inclusive byte start (`#`).
    pub start: usize,
    /// Exclusive byte end.
    pub end: usize,
    /// Decoded color payload.
    pub color: ParsedHexColor,
}

/// Borrowed segment emitted by [`split_hex_color_segments`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexTextSegment<'a> {
    /// Plain surrounding text containing no matched hex color token.
    Text(&'a str),
    /// Matched inline hex color token slice alongside its parsed RGBA value.
    Color {
        /// Exact raw slice from the input (e.g. `"#3B82F6"`).
        raw: &'a str,
        /// Parsed color metadata.
        parsed: ParsedHexColor,
    },
}

/// Parses a single hex color literal (`#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA`) with zero
/// heap allocations, reusing `nativeview_abi::{hex_nibble, parse_hex_byte}`.
pub const fn parse_hex_color(token: &str) -> Option<ParsedHexColor> {
    let bytes = token.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if start >= end || bytes[start] != b'#' {
        return None;
    }
    let h = start + 1;
    match end - h {
        3 => {
            let (Some(r), Some(g), Some(b)) = (
                hex_nibble(bytes[h]),
                hex_nibble(bytes[h + 1]),
                hex_nibble(bytes[h + 2]),
            ) else {
                return None;
            };
            Some(ParsedHexColor {
                rgba: ColorRgba::rgb((r << 4) | r, (g << 4) | g, (b << 4) | b),
                digit_count: 3,
                has_alpha: false,
            })
        }
        4 => {
            let (Some(r), Some(g), Some(b), Some(a)) = (
                hex_nibble(bytes[h]),
                hex_nibble(bytes[h + 1]),
                hex_nibble(bytes[h + 2]),
                hex_nibble(bytes[h + 3]),
            ) else {
                return None;
            };
            Some(ParsedHexColor {
                rgba: ColorRgba::rgba((r << 4) | r, (g << 4) | g, (b << 4) | b, (a << 4) | a),
                digit_count: 4,
                has_alpha: true,
            })
        }
        6 => {
            let (Some(r), Some(g), Some(b)) = (
                parse_hex_byte(bytes[h], bytes[h + 1]),
                parse_hex_byte(bytes[h + 2], bytes[h + 3]),
                parse_hex_byte(bytes[h + 4], bytes[h + 5]),
            ) else {
                return None;
            };
            Some(ParsedHexColor {
                rgba: ColorRgba::rgb(r, g, b),
                digit_count: 6,
                has_alpha: false,
            })
        }
        8 => {
            let (Some(r), Some(g), Some(b), Some(a)) = (
                parse_hex_byte(bytes[h], bytes[h + 1]),
                parse_hex_byte(bytes[h + 2], bytes[h + 3]),
                parse_hex_byte(bytes[h + 4], bytes[h + 5]),
                parse_hex_byte(bytes[h + 6], bytes[h + 7]),
            ) else {
                return None;
            };
            Some(ParsedHexColor {
                rgba: ColorRgba::rgba(r, g, b, a),
                digit_count: 8,
                has_alpha: true,
            })
        }
        _ => None,
    }
}

#[inline]
const fn is_valid_leading_boundary(prev: u8) -> bool {
    prev.is_ascii_whitespace()
        || matches!(
            prev,
            b'(' | b'[' | b'{' | b':' | b',' | b';' | b'=' | b'"' | b'\'' | b'`'
        )
}

#[inline]
const fn is_valid_trailing_boundary(next: u8) -> bool {
    !next.is_ascii_alphanumeric() && next != b'_'
}

/// Zero-allocation streaming iterator over valid hex color tokens in a string.
#[derive(Debug, Clone)]
pub struct HexTokenIter<'a> {
    src: &'a str,
    cursor: usize,
}

impl Iterator for HexTokenIter<'_> {
    type Item = HexTokenSpan;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.src.as_bytes();
        while self.cursor < bytes.len() {
            let rel = bytes[self.cursor..].iter().position(|&b| b == b'#')?;
            let hash_pos = self.cursor + rel;
            self.cursor = hash_pos + 1;

            if hash_pos > 0 && !is_valid_leading_boundary(bytes[hash_pos - 1]) {
                continue;
            }

            let mut end = hash_pos + 1;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            if end < bytes.len() && !is_valid_trailing_boundary(bytes[end]) {
                self.cursor = end;
                continue;
            }

            let digits = end - (hash_pos + 1);
            if matches!(digits, 3 | 4 | 6 | 8)
                && let Some(color) = parse_hex_color(&self.src[hash_pos..end])
            {
                self.cursor = end;
                return Some(HexTokenSpan {
                    start: hash_pos,
                    end,
                    color,
                });
            }
            self.cursor = end;
        }
        None
    }
}

/// Scans `text` for inline hex color tokens (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) with zero
/// heap allocations.
#[inline]
pub fn scan_hex_color_tokens(text: &str) -> HexTokenIter<'_> {
    HexTokenIter {
        src: text,
        cursor: 0,
    }
}

/// Zero-allocation iterator splitting `text` into alternating plain text and parsed color chips.
#[derive(Debug, Clone)]
pub struct HexSegmentIter<'a> {
    src: &'a str,
    emitted_until: usize,
    tokens: HexTokenIter<'a>,
    pending: Option<HexTokenSpan>,
}

impl<'a> Iterator for HexSegmentIter<'a> {
    type Item = HexTextSegment<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(span) = self.pending.take() {
            self.emitted_until = span.end;
            return Some(HexTextSegment::Color {
                raw: &self.src[span.start..span.end],
                parsed: span.color,
            });
        }
        if let Some(span) = self.tokens.next() {
            if span.start > self.emitted_until {
                let text = &self.src[self.emitted_until..span.start];
                self.emitted_until = span.start;
                self.pending = Some(span);
                return Some(HexTextSegment::Text(text));
            }
            self.emitted_until = span.end;
            return Some(HexTextSegment::Color {
                raw: &self.src[span.start..span.end],
                parsed: span.color,
            });
        }
        if self.emitted_until < self.src.len() {
            let tail = &self.src[self.emitted_until..];
            self.emitted_until = self.src.len();
            return Some(HexTextSegment::Text(tail));
        }
        None
    }
}

/// Splits `text` into alternating [`HexTextSegment::Text`] and [`HexTextSegment::Color`] spans
/// without allocating.
#[inline]
pub fn split_hex_color_segments(text: &str) -> HexSegmentIter<'_> {
    HexSegmentIter {
        src: text,
        emitted_until: 0,
        tokens: scan_hex_color_tokens(text),
        pending: None,
    }
}

/// Resolves a contrast-safe 1px swatch hairline border using theme-provided `strong_border` (used
/// when the swatch blends into `surface`, WCAG contrast `< 2.2:1`) and `subtle_border` (used when
/// the swatch already contrasts clearly with `surface`).
///
/// Reuses `nativeview_style::color::composite` and `nativeview_abi::wcag_contrast_ratio` with zero
/// heap allocations.
#[inline]
pub const fn contrast_safe_swatch_border_with_tokens(
    swatch: ColorRgba,
    surface: ColorRgba,
    strong_border: ColorRgba,
    subtle_border: ColorRgba,
) -> ColorRgba {
    let effective = composite(swatch, surface);
    if wcag_contrast_ratio(effective, surface) < 2.2 {
        strong_border
    } else {
        subtle_border
    }
}

/// Headless convenience wrapper selecting opposing monochrome hairline tokens from `surface`
/// luminance via [`contrast_safe_swatch_border_with_tokens`]. Prefer
/// [`contrast_safe_swatch_border_with_tokens`] with theme border tokens in styled UIs.
#[inline]
pub const fn contrast_safe_swatch_border(swatch: ColorRgba, surface: ColorRgba) -> ColorRgba {
    let ink = if wcag_relative_luminance(surface) < 0.25 {
        ColorRgba::WHITE
    } else {
        ColorRgba::BLACK
    };
    contrast_safe_swatch_border_with_tokens(
        swatch,
        surface,
        ink.with_alpha(110),
        ink.with_alpha(40),
    )
}
