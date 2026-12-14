//! OpenType Variable Font axis primitives ([`FontAxisTag`], [`FontVariationAxis`],
//! [`FontVariations`], [`FontVariationsView`]) stored as a canonical flat `FlatResource`
//! (`"nv.res.font_variations"`, 2 `u32` words/axis: `[tag_be_u32, value_bits]`).
//!
//! Single-sourced for Web (`font-variation-settings`), Skia (`FourByteTag` / `Coordinate`),
//! HarfBuzz (`hb_variation_t`), CoreText (`kCTFontVariationAttribute`), and DirectWrite
//! (`DWRITE_FONT_AXIS_VALUE`).

use core::fmt;
use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

/// Maximum number of OpenType variation axes encoded in a single [`FontVariations`] resource.
pub const MAX_FONT_VARIATION_AXES: usize = 32;

#[inline]
const fn canonical_f32(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

/// Validated 4-byte OpenType variation axis tag (big-endian FourCC, printable ASCII `0x20..=0x7E`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontAxisTag([u8; 4]);

impl FontAxisTag {
    /// Weight axis (`'wght'`, typically `100.0..=900.0`).
    pub const WGHT: Self = Self(*b"wght");
    /// Width axis (`'wdth'`, typically `50.0..=200.0`).
    pub const WDTH: Self = Self(*b"wdth");
    /// Slant axis (`'slnt'`, typically `-90.0..=90.0`).
    pub const SLNT: Self = Self(*b"slnt");
    /// Italic axis (`'ital'`, `0.0` or `1.0`).
    pub const ITAL: Self = Self(*b"ital");
    /// Optical size axis (`'opsz'`, typically font size in points).
    pub const OPSZ: Self = Self(*b"opsz");
    /// Grade axis (`'GRAD'`, dark/light stroke adjustment without changing advance width).
    pub const GRAD: Self = Self(*b"GRAD");

    /// Validates and constructs a [`FontAxisTag`] from four printable ASCII bytes (`0x20..=0x7E`).
    #[inline]
    pub const fn new(bytes: [u8; 4]) -> Option<Self> {
        let mut i = 0;
        while i < 4 {
            if bytes[i] < 0x20 || bytes[i] > 0x7E {
                return None;
            }
            i += 1;
        }
        Some(Self(bytes))
    }

    /// Parses a 4-byte ASCII string slice (e.g. `"wght"`) into a [`FontAxisTag`].
    #[inline]
    pub const fn from_str_ascii(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        if b.len() != 4 {
            return None;
        }
        Self::new([b[0], b[1], b[2], b[3]])
    }

    /// Raw 4-byte ASCII tag.
    #[inline]
    pub const fn bytes(self) -> [u8; 4] {
        self.0
    }

    /// Packs this tag into a big-endian OpenType `u32` FourCC (matching CoreText, Skia, HarfBuzz,
    /// and DirectWrite).
    #[inline]
    pub const fn to_be_u32(self) -> u32 {
        u32::from_be_bytes(self.0)
    }

    /// Unpacks and validates a big-endian OpenType `u32` FourCC.
    #[inline]
    pub const fn from_be_u32(raw: u32) -> Option<Self> {
        Self::new(raw.to_be_bytes())
    }

    /// Returns the tag as a valid UTF-8 `&str` (guaranteed ASCII).
    #[inline]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.0).unwrap_or("????")
    }
}

impl fmt::Display for FontAxisTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Single OpenType variable-font axis coordinate (`tag`, `value`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontVariationAxis {
    /// Four-character OpenType axis identifier (e.g. [`FontAxisTag::WGHT`]).
    pub tag: FontAxisTag,
    /// Coordinate value along this axis (finite; `-0.0` canonicalized to `0.0`).
    pub value: f32,
}

impl FontVariationAxis {
    /// Creates a [`FontVariationAxis`] if `value` is finite (canonicalizing `-0.0` to `0.0`).
    #[inline]
    pub const fn new(tag: FontAxisTag, value: f32) -> Option<Self> {
        if value.is_finite() {
            Some(Self {
                tag,
                value: canonical_f32(value),
            })
        } else {
            None
        }
    }

    /// Convenience constructor for `'wght'`.
    #[inline]
    pub const fn weight(value: f32) -> Option<Self> {
        Self::new(FontAxisTag::WGHT, value)
    }

    /// Convenience constructor for `'opsz'`.
    #[inline]
    pub const fn optical_size(value: f32) -> Option<Self> {
        Self::new(FontAxisTag::OPSZ, value)
    }
}

/// Canonical, strictly-sorted, deduplicated OpenType variation settings stored as a flat `FlatResource`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontVariations(Arc<[FontVariationAxis]>);

impl FontVariations {
    /// Constructs canonical [`FontVariations`] sorted strictly ascending by tag; duplicate tags
    /// keep the last value (matching CSS `font-variation-settings`), `-0.0` is canonicalized to
    /// `0.0`, non-finite values are skipped, and length is capped at [`MAX_FONT_VARIATION_AXES`].
    pub fn from_axes(axes: impl IntoIterator<Item = FontVariationAxis>) -> Self {
        let mut list: Vec<FontVariationAxis> = Vec::new();
        for mut axis in axes {
            if !axis.value.is_finite() {
                continue;
            }
            axis.value = canonical_f32(axis.value);
            if let Some(existing) = list.iter_mut().find(|a| a.tag == axis.tag) {
                existing.value = axis.value;
            } else if list.len() < MAX_FONT_VARIATION_AXES {
                list.push(axis);
            }
        }
        list.sort_unstable_by_key(|a| a.tag);
        Self(Arc::from(list))
    }

    /// Returns the slice of canonical axes.
    #[inline]
    pub fn axes(&self) -> &[FontVariationAxis] {
        &self.0
    }

    /// Returns `true` when no variation axes are set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns a new [`FontVariations`] with `axis` inserted or updated (preserving canonical order).
    pub fn with_axis(&self, axis: FontVariationAxis) -> Self {
        Self::from_axes(self.0.iter().copied().chain(core::iter::once(axis)))
    }

    /// Writes a CSS `font-variation-settings` value into `out` (`"normal"` when empty) with zero
    /// intermediate allocations.
    pub fn write_css(&self, out: &mut impl fmt::Write) -> fmt::Result {
        write_axes_css(self.0.iter().copied(), out)
    }

    /// Formats a CSS `font-variation-settings` value (`"normal"` when empty).
    pub fn to_css_string(&self) -> String {
        format_axes_css(self.0.iter().copied())
    }
}

/// Writes an iterator of [`FontVariationAxis`] values as a CSS `font-variation-settings` value
/// (`"normal"` when empty), escaping `\` and `"` inside quoted tags per CSS Syntax Level 3.
pub fn write_axes_css(
    axes: impl IntoIterator<Item = FontVariationAxis>,
    out: &mut impl fmt::Write,
) -> fmt::Result {
    let mut wrote = false;
    for axis in axes {
        if !axis.value.is_finite() {
            continue;
        }
        if wrote {
            out.write_str(", ")?;
        }
        wrote = true;
        let v = canonical_f32(axis.value);
        out.write_char('"')?;
        for &b in &axis.tag.bytes() {
            match b {
                b'\\' => out.write_str("\\\\")?,
                b'"' => out.write_str("\\\"")?,
                _ => out.write_char(b as char)?,
            }
        }
        let mut buf = [0u8; 24];
        out.write_str("\" ")?;
        out.write_str(nativeview_abi::num::format_f64(&mut buf, f64::from(v)))?;
    }
    if !wrote {
        out.write_str("normal")?;
    }
    Ok(())
}

/// Formats an iterator of [`FontVariationAxis`] values as a CSS `font-variation-settings` string,
/// escaping `\` and `"` inside quoted tags per CSS Syntax Level 3.
pub fn format_axes_css(axes: impl IntoIterator<Item = FontVariationAxis>) -> String {
    let mut out = String::new();
    let _ = write_axes_css(axes, &mut out);
    out
}

/// Zero-copy borrowed view over flat [`FontVariations`] words (`[count, (tag_be_u32, value_bits)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontVariationsView<'a>(&'a [u32]);

impl<'a> FontVariationsView<'a> {
    /// Number of encoded variation axes.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() {
            0
        } else {
            let max_fit = (self.0.len() - 1) / 2;
            let count = self.0[0] as usize;
            if count < max_fit { count } else { max_fit }
        }
    }

    /// Returns `true` when no variation axes are present.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes axis `index`, or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<FontVariationAxis> {
        if index >= self.len() {
            return None;
        }
        let base = 1 + index * 2;
        let tag = FontAxisTag::from_be_u32(self.0[base])?;
        let val = f32::from_bits(self.0[base + 1]);
        FontVariationAxis::new(tag, val)
    }

    /// Zero-allocation iterator over every [`FontVariationAxis`] in this view.
    #[inline]
    pub fn iter(self) -> impl ExactSizeIterator<Item = FontVariationAxis> + 'a {
        (0..self.len()).map(move |i| {
            let base = 1 + i * 2;
            FontVariationAxis {
                tag: FontAxisTag::from_be_u32(self.0[base]).unwrap_or(FontAxisTag::WGHT),
                value: canonical_f32(f32::from_bits(self.0[base + 1])),
            }
        })
    }

    /// Writes this view directly as CSS `font-variation-settings` into `out` with zero allocs.
    pub fn write_css(self, out: &mut impl fmt::Write) -> fmt::Result {
        write_axes_css(self.iter(), out)
    }

    /// Formats this view directly into a CSS `font-variation-settings` string.
    pub fn to_css_string(self) -> String {
        format_axes_css(self.iter())
    }
}

impl FlatResource for FontVariations {
    const KIND: Key64 = Key64::of("nv.res.font_variations");
    type View<'a> = FontVariationsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_FONT_VARIATION_AXES {
            return false;
        }
        let mut prev_tag: Option<FontAxisTag> = None;
        for axis in self.0.iter() {
            if !axis.value.is_finite() {
                return false;
            }
            if let Some(prev) = prev_tag
                && axis.tag <= prev
            {
                return false;
            }
            prev_tag = Some(axis.tag);
        }
        out.reserve(1 + self.0.len() * 2);
        out.push(self.0.len() as u32);
        for axis in self.0.iter() {
            out.push(axis.tag.to_be_u32());
            out.push(canonical_f32(axis.value).to_bits());
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > MAX_FONT_VARIATION_AXES || words.len() != 1 + count * 2 {
            return false;
        }
        let mut prev_tag: Option<FontAxisTag> = None;
        for i in 0..count {
            let base = 1 + i * 2;
            let Some(tag) = FontAxisTag::from_be_u32(words[base]) else {
                return false;
            };
            if let Some(prev) = prev_tag
                && tag <= prev
            {
                return false;
            }
            prev_tag = Some(tag);
            let val = f32::from_bits(words[base + 1]);
            if !val.is_finite() || (val == 0.0 && val.is_sign_negative()) {
                return false;
            }
        }
        true
    }

    #[inline(always)]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        FontVariationsView(words.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_variations_canonicalizes_validates_escapes_and_rejects_malformed_words() {
        assert!(FontAxisTag::from_str_ascii("wght").is_some());
        assert!(FontAxisTag::from_str_ascii("wgt").is_none());
        assert!(FontAxisTag::new([0x1F, b'a', b'b', b'c']).is_none());

        let vars = FontVariations::from_axes([
            FontVariationAxis::new(FontAxisTag::OPSZ, 24.0).unwrap(),
            FontVariationAxis::new(FontAxisTag::WGHT, 400.0).unwrap(),
            FontVariationAxis::new(FontAxisTag::WGHT, 650.0).unwrap(),
        ]);
        assert_eq!(vars.axes().len(), 2);
        assert_eq!(vars.axes()[0].tag, FontAxisTag::OPSZ);
        assert_eq!(vars.axes()[1].tag, FontAxisTag::WGHT);
        assert_eq!(vars.axes()[1].value, 650.0);
        assert_eq!(vars.to_css_string(), "\"opsz\" 24, \"wght\" 650");

        let mut words = Vec::new();
        assert!(vars.write_words(&mut words));
        assert!(FontVariations::validate(&words));
        let view = FontVariationsView(&words);
        assert_eq!(view.len(), 2);
        assert_eq!(view.get(1).unwrap().value, 650.0);
        assert_eq!(view.to_css_string(), "\"opsz\" 24, \"wght\" 650");

        // CSS escaping for `"` and `\` prevents CSS/HTML attribute breakout.
        let tricky = FontAxisTag::new(*b"a\"\\z").unwrap();
        let tricky_vars = FontVariations::from_axes([FontVariationAxis::new(tricky, 1.0).unwrap()]);
        assert_eq!(tricky_vars.to_css_string(), "\"a\\\"\\\\z\" 1");

        // `-0.0` canonicalizes to `+0.0` bits so wire deduplication matches PartialEq.
        let neg_z = FontVariations::from_axes([FontVariationAxis::new(FontAxisTag::SLNT, -0.0).unwrap()]);
        let pos_z = FontVariations::from_axes([FontVariationAxis::new(FontAxisTag::SLNT, 0.0).unwrap()]);
        let (mut w_neg, mut w_pos) = (Vec::new(), Vec::new());
        assert!(neg_z.write_words(&mut w_neg));
        assert!(pos_z.write_words(&mut w_pos));
        assert_eq!(w_neg, w_pos);
        assert_eq!(w_neg[2], 0.0_f32.to_bits());
        // Raw wire word containing -0.0 is rejected by validate.
        assert!(!FontVariations::validate(&[1, FontAxisTag::SLNT.to_be_u32(), (-0.0_f32).to_bits()]));

        // Duplicate or unsorted axis tags are rejected by validate.
        assert!(!FontVariations::validate(&[
            2,
            FontAxisTag::WGHT.to_be_u32(), 400.0_f32.to_bits(),
            FontAxisTag::WGHT.to_be_u32(), 700.0_f32.to_bits(),
        ]));
        assert!(!FontVariations::validate(&[
            2,
            FontAxisTag::WGHT.to_be_u32(), 400.0_f32.to_bits(),
            FontAxisTag::OPSZ.to_be_u32(), 16.0_f32.to_bits(),
        ]));

        // > MAX_FONT_VARIATION_AXES (33 unique axes) caps cleanly at 32.
        let many = (0u8..33).map(|i| {
            let tag = FontAxisTag::new([b'a', b'a', b'a' + (i / 26), b'a' + (i % 26)]).unwrap();
            FontVariationAxis::new(tag, i as f32).unwrap()
        });
        assert_eq!(FontVariations::from_axes(many).axes().len(), MAX_FONT_VARIATION_AXES);

        // Truncated view slice degrades safely without panicking.
        let trunc = FontVariationsView(&[5, FontAxisTag::WGHT.to_be_u32()]);
        assert_eq!(trunc.len(), 0);
        assert!(trunc.get(0).is_none());

        // Rejects NaN axis coordinate and non-ASCII tag.
        let mut bad = words.clone();
        bad[2] = f32::NAN.to_bits();
        assert!(!FontVariations::validate(&bad));
        let mut bad_tag = words;
        bad_tag[1] = u32::from_be_bytes([0x00, b'a', b'b', b'c']);
        assert!(!FontVariations::validate(&bad_tag));
    }
}
