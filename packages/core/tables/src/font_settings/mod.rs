//! OpenType font settings: variable-font axis coordinates ([`FontVariations`], CSS
//! `font-variation-settings`) and feature settings ([`FontFeatures`], CSS `font-feature-settings`).
//!
//! Both are canonical, strictly tag-sorted lists of `(FourCC tag, value)` pairs with one shared
//! flat `FlatResource` wire format — `[count, (tag_be_u32, value_f32_bits)*]` — under two resource
//! kinds (`"nv.res.font_variations"`, `"nv.res.font_features"`), so every host decodes both with one
//! decoder. Axis values are finite coordinates; feature values are integers (`0` = off, `1` = on,
//! `n` = alternate index) that `f32` represents exactly.
//!
//! Single-sourced for Web (`font-variation-settings` / `font-feature-settings`), Skia
//! (`FourByteTag`), HarfBuzz (`hb_variation_t` / `hb_feature_t`), CoreText
//! (`kCTFontVariationAttribute` / `kCTFontFeatureSettingsAttribute`), and DirectWrite
//! (`DWRITE_FONT_AXIS_VALUE` / `DWRITE_FONT_FEATURE`).

use core::fmt;
use core::marker::PhantomData;
use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

/// Maximum number of settings encoded in a single [`FontVariations`] or [`FontFeatures`] resource.
pub const MAX_FONT_SETTINGS: usize = 32;

/// Largest feature value (OpenType alternate indices are 16-bit).
pub const MAX_FONT_FEATURE_VALUE: u32 = u16::MAX as u32;

#[inline]
const fn canonical_f32(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

/// Validated 4-byte OpenType tag (big-endian FourCC, printable ASCII `0x20..=0x7E`) naming a
/// variation axis or a layout feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontTag([u8; 4]);

impl FontTag {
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

    /// Tabular (fixed-width) figures (`'tnum'`).
    pub const TNUM: Self = Self(*b"tnum");
    /// Proportional figures (`'pnum'`).
    pub const PNUM: Self = Self(*b"pnum");
    /// Lining figures (`'lnum'`).
    pub const LNUM: Self = Self(*b"lnum");
    /// Old-style figures (`'onum'`).
    pub const ONUM: Self = Self(*b"onum");
    /// Slashed zero (`'zero'`).
    pub const ZERO: Self = Self(*b"zero");
    /// Diagonal fractions (`'frac'`).
    pub const FRAC: Self = Self(*b"frac");
    /// Stacked fractions (`'afrc'`).
    pub const AFRC: Self = Self(*b"afrc");
    /// Ordinals (`'ordn'`).
    pub const ORDN: Self = Self(*b"ordn");
    /// Superior (superscript) glyphs (`'sups'`).
    pub const SUPS: Self = Self(*b"sups");
    /// Inferior (subscript) glyphs (`'subs'`).
    pub const SUBS: Self = Self(*b"subs");
    /// Lowercase to small capitals (`'smcp'`).
    pub const SMCP: Self = Self(*b"smcp");
    /// Uppercase to small capitals (`'c2sc'`).
    pub const C2SC: Self = Self(*b"c2sc");
    /// Standard ligatures (`'liga'`).
    pub const LIGA: Self = Self(*b"liga");
    /// Discretionary ligatures (`'dlig'`).
    pub const DLIG: Self = Self(*b"dlig");
    /// Contextual alternates (`'calt'`).
    pub const CALT: Self = Self(*b"calt");
    /// Kerning (`'kern'`).
    pub const KERN: Self = Self(*b"kern");

    /// Validates and constructs a [`FontTag`] from four printable ASCII bytes (`0x20..=0x7E`).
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

    /// Parses a 4-byte ASCII string slice (e.g. `"wght"`) into a [`FontTag`].
    #[inline]
    pub const fn from_str_ascii(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        if b.len() != 4 {
            return None;
        }
        Self::new([b[0], b[1], b[2], b[3]])
    }

    /// Stylistic set `'ss01'..='ss20'` (`None` outside `1..=20`).
    #[inline]
    pub const fn stylistic_set(n: u8) -> Option<Self> {
        if n == 0 || n > 20 {
            return None;
        }
        Some(Self([b's', b's', b'0' + n / 10, b'0' + n % 10]))
    }

    /// Character variant `'cv01'..='cv99'` (`None` outside `1..=99`).
    #[inline]
    pub const fn character_variant(n: u8) -> Option<Self> {
        if n == 0 || n > 99 {
            return None;
        }
        Some(Self([b'c', b'v', b'0' + n / 10, b'0' + n % 10]))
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

impl fmt::Display for FontTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a [`FontSettings`] list holds: its value type, resource kind, and value canonicalization.
pub trait FontSettingKind: 'static {
    /// The per-tag value (`f32` axis coordinate or `u32` feature value).
    type Value: Copy + PartialEq + fmt::Debug;
    /// Resource kind of the list.
    const KIND: Key64;
    /// The canonical value, or `None` when `value` is not representable.
    fn canonical(value: Self::Value) -> Option<Self::Value>;
    /// The `f32` wire word of a canonical value.
    fn to_word(value: Self::Value) -> u32;
    /// Decodes and validates a wire word (`None` when malformed or non-canonical).
    fn from_word(word: u32) -> Option<Self::Value>;
    /// Writes the CSS value that follows the quoted tag.
    fn write_css_value(value: Self::Value, out: &mut impl fmt::Write) -> fmt::Result;
}

/// Variable-font axis coordinates (`f32`, finite, `-0.0` canonicalized to `0.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Axes;

/// OpenType feature values (`u32`, `0..=`[`MAX_FONT_FEATURE_VALUE`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Features;

impl FontSettingKind for Axes {
    type Value = f32;
    const KIND: Key64 = Key64::of("nv.res.font_variations");

    #[inline]
    fn canonical(value: f32) -> Option<f32> {
        value.is_finite().then_some(canonical_f32(value))
    }

    #[inline]
    fn to_word(value: f32) -> u32 {
        canonical_f32(value).to_bits()
    }

    #[inline]
    fn from_word(word: u32) -> Option<f32> {
        let v = f32::from_bits(word);
        (v.is_finite() && !(v == 0.0 && v.is_sign_negative())).then_some(v)
    }

    fn write_css_value(value: f32, out: &mut impl fmt::Write) -> fmt::Result {
        let mut buf = [0u8; 24];
        out.write_str(nativeview_abi::num::format_f64(&mut buf, f64::from(value)))
    }
}

impl FontSettingKind for Features {
    type Value = u32;
    const KIND: Key64 = Key64::of("nv.res.font_features");

    #[inline]
    fn canonical(value: u32) -> Option<u32> {
        (value <= MAX_FONT_FEATURE_VALUE).then_some(value)
    }

    #[inline]
    fn to_word(value: u32) -> u32 {
        (value as f32).to_bits()
    }

    #[inline]
    fn from_word(word: u32) -> Option<u32> {
        let v = f32::from_bits(word);
        let ok = v.is_finite()
            && v >= 0.0
            && !v.is_sign_negative()
            && v <= MAX_FONT_FEATURE_VALUE as f32
            && v.fract() == 0.0;
        ok.then_some(v as u32)
    }

    fn write_css_value(value: u32, out: &mut impl fmt::Write) -> fmt::Result {
        write!(out, "{value}")
    }
}

/// One OpenType setting: a [`FontTag`] and its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSetting<V> {
    /// Four-character OpenType tag (e.g. [`FontTag::WGHT`], [`FontTag::TNUM`]).
    pub tag: FontTag,
    /// Axis coordinate (`f32`) or feature value (`u32`).
    pub value: V,
}

/// One variable-font axis coordinate.
pub type FontVariationAxis = FontSetting<f32>;
/// One OpenType feature setting.
pub type FontFeature = FontSetting<u32>;

impl FontSetting<f32> {
    /// Creates an axis coordinate if `value` is finite (canonicalizing `-0.0` to `0.0`).
    #[inline]
    pub fn new(tag: FontTag, value: f32) -> Option<Self> {
        Axes::canonical(value).map(|value| Self { tag, value })
    }

    /// Convenience constructor for `'wght'`.
    #[inline]
    pub fn weight(value: f32) -> Option<Self> {
        Self::new(FontTag::WGHT, value)
    }

    /// Convenience constructor for `'opsz'`.
    #[inline]
    pub fn optical_size(value: f32) -> Option<Self> {
        Self::new(FontTag::OPSZ, value)
    }
}

impl FontSetting<u32> {
    /// Creates a feature setting if `value <= `[`MAX_FONT_FEATURE_VALUE`].
    #[inline]
    pub fn new(tag: FontTag, value: u32) -> Option<Self> {
        Features::canonical(value).map(|value| Self { tag, value })
    }

    /// Turns feature `tag` on (`1`).
    #[inline]
    pub const fn on(tag: FontTag) -> Self {
        Self { tag, value: 1 }
    }

    /// Turns feature `tag` off (`0`).
    #[inline]
    pub const fn off(tag: FontTag) -> Self {
        Self { tag, value: 0 }
    }
}

/// One CSS `font-variant-numeric` keyword as an edit of a [`FontFeatures`] list. Opposing keywords
/// (`tabular` / `proportional`, `lining` / `oldstyle`, `diagonal` / `stacked` fractions) replace
/// each other; the rest add up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontNumeric {
    /// `normal-nums`: drops every numeric feature.
    Normal,
    /// `tabular-nums` (`'tnum'`): every digit has the same advance, so changing values keep their width.
    Tabular,
    /// `proportional-nums` (`'pnum'`).
    Proportional,
    /// `lining-nums` (`'lnum'`).
    Lining,
    /// `oldstyle-nums` (`'onum'`).
    Oldstyle,
    /// `slashed-zero` (`'zero'`).
    SlashedZero,
    /// `diagonal-fractions` (`'frac'`).
    DiagonalFractions,
    /// `stacked-fractions` (`'afrc'`).
    StackedFractions,
    /// `ordinal` (`'ordn'`).
    Ordinal,
}

impl FontNumeric {
    /// Every feature tag a `font-variant-numeric` keyword controls.
    pub const TAGS: [FontTag; 8] = [
        FontTag::TNUM, FontTag::PNUM, FontTag::LNUM, FontTag::ONUM,
        FontTag::ZERO, FontTag::FRAC, FontTag::AFRC, FontTag::ORDN,
    ];

    /// `(feature turned on, opposing feature removed)`.
    const fn edit(self) -> Option<(FontTag, Option<FontTag>)> {
        Some(match self {
            Self::Normal => return None,
            Self::Tabular => (FontTag::TNUM, Some(FontTag::PNUM)),
            Self::Proportional => (FontTag::PNUM, Some(FontTag::TNUM)),
            Self::Lining => (FontTag::LNUM, Some(FontTag::ONUM)),
            Self::Oldstyle => (FontTag::ONUM, Some(FontTag::LNUM)),
            Self::SlashedZero => (FontTag::ZERO, None),
            Self::DiagonalFractions => (FontTag::FRAC, Some(FontTag::AFRC)),
            Self::StackedFractions => (FontTag::AFRC, Some(FontTag::FRAC)),
            Self::Ordinal => (FontTag::ORDN, None),
        })
    }

    /// `features` with this keyword applied.
    pub fn apply(self, features: &FontFeatures) -> FontFeatures {
        match self.edit() {
            None => features.without(|t| Self::TAGS.contains(&t)),
            Some((on, opposite)) => features
                .without(|t| Some(t) == opposite)
                .with(FontFeature::on(on)),
        }
    }

    /// Parses a Tailwind / CSS keyword (`tabular-nums`, `slashed-zero`, `ordinal`, ...).
    pub fn parse(keyword: &str) -> Option<Self> {
        Some(match keyword {
            "normal-nums" => Self::Normal,
            "tabular-nums" => Self::Tabular,
            "proportional-nums" => Self::Proportional,
            "lining-nums" => Self::Lining,
            "oldstyle-nums" => Self::Oldstyle,
            "slashed-zero" => Self::SlashedZero,
            "diagonal-fractions" => Self::DiagonalFractions,
            "stacked-fractions" => Self::StackedFractions,
            "ordinal" => Self::Ordinal,
            _ => return None,
        })
    }
}

/// Canonical, strictly tag-sorted, deduplicated OpenType settings stored as a flat `FlatResource`.
pub struct FontSettings<K: FontSettingKind>(Arc<[FontSetting<K::Value>]>, PhantomData<fn() -> K>);

/// Variable-font axis coordinates (CSS `font-variation-settings`).
pub type FontVariations = FontSettings<Axes>;
/// OpenType feature settings (CSS `font-feature-settings`).
pub type FontFeatures = FontSettings<Features>;

impl<K: FontSettingKind> Clone for FontSettings<K> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0), PhantomData)
    }
}

impl<K: FontSettingKind> PartialEq for FontSettings<K> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<K: FontSettingKind> Default for FontSettings<K> {
    fn default() -> Self {
        Self(Arc::from([]), PhantomData)
    }
}

impl<K: FontSettingKind> fmt::Debug for FontSettings<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.iter()).finish()
    }
}

impl<K: FontSettingKind> FontSettings<K> {
    /// Canonical settings sorted strictly ascending by tag: a repeated tag keeps the last value
    /// (matching CSS), unrepresentable values are skipped, and the length is capped at
    /// [`MAX_FONT_SETTINGS`].
    pub fn new(settings: impl IntoIterator<Item = FontSetting<K::Value>>) -> Self {
        let mut list: Vec<FontSetting<K::Value>> = Vec::new();
        for s in settings {
            let Some(value) = K::canonical(s.value) else { continue };
            if let Some(existing) = list.iter_mut().find(|e| e.tag == s.tag) {
                existing.value = value;
            } else if list.len() < MAX_FONT_SETTINGS {
                list.push(FontSetting { tag: s.tag, value });
            }
        }
        list.sort_unstable_by_key(|s| s.tag);
        Self(Arc::from(list), PhantomData)
    }

    /// The canonical settings.
    #[inline]
    pub fn as_slice(&self) -> &[FontSetting<K::Value>] {
        &self.0
    }

    /// `true` when no setting is present.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value set for `tag`, if any.
    #[inline]
    pub fn get(&self, tag: FontTag) -> Option<K::Value> {
        self.0.iter().find(|s| s.tag == tag).map(|s| s.value)
    }

    /// A copy with `setting` inserted or replaced.
    pub fn with(&self, setting: FontSetting<K::Value>) -> Self {
        Self::new(self.0.iter().copied().chain(core::iter::once(setting)))
    }

    /// A copy with every setting in `settings` inserted or replaced, in order.
    pub fn with_all(&self, settings: impl IntoIterator<Item = FontSetting<K::Value>>) -> Self {
        Self::new(self.0.iter().copied().chain(settings))
    }

    /// A copy without the settings whose tag `drop` accepts.
    pub fn without(&self, drop: impl Fn(FontTag) -> bool) -> Self {
        Self::new(self.0.iter().copied().filter(|s| !drop(s.tag)))
    }

    /// Writes the CSS value (`"normal"` when empty) into `out` with zero intermediate allocations.
    pub fn write_css(&self, out: &mut impl fmt::Write) -> fmt::Result {
        write_settings_css::<K>(self.0.iter().copied(), out)
    }

    /// The CSS value (`"normal"` when empty).
    pub fn to_css_string(&self) -> String {
        let mut out = String::new();
        let _ = self.write_css(&mut out);
        out
    }
}

/// Writes settings as a CSS `font-variation-settings` / `font-feature-settings` value (`"normal"`
/// when empty), escaping `\` and `"` inside quoted tags per CSS Syntax Level 3.
pub fn write_settings_css<K: FontSettingKind>(
    settings: impl IntoIterator<Item = FontSetting<K::Value>>,
    out: &mut impl fmt::Write,
) -> fmt::Result {
    let mut wrote = false;
    for s in settings {
        let Some(value) = K::canonical(s.value) else { continue };
        if wrote {
            out.write_str(", ")?;
        }
        wrote = true;
        out.write_char('"')?;
        for &b in &s.tag.bytes() {
            match b {
                b'\\' => out.write_str("\\\\")?,
                b'"' => out.write_str("\\\"")?,
                _ => out.write_char(b as char)?,
            }
        }
        out.write_str("\" ")?;
        K::write_css_value(value, out)?;
    }
    if !wrote {
        out.write_str("normal")?;
    }
    Ok(())
}

/// Zero-copy view over flat [`FontSettings`] words (`[count, (tag_be_u32, value_bits)*]`).
pub struct FontSettingsView<'a, K: FontSettingKind>(&'a [u32], PhantomData<fn() -> K>);

/// View over [`FontVariations`] words.
pub type FontVariationsView<'a> = FontSettingsView<'a, Axes>;
/// View over [`FontFeatures`] words.
pub type FontFeaturesView<'a> = FontSettingsView<'a, Features>;

impl<K: FontSettingKind> Clone for FontSettingsView<'_, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: FontSettingKind> Copy for FontSettingsView<'_, K> {}

impl<K: FontSettingKind> fmt::Debug for FontSettingsView<'_, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<K: FontSettingKind> PartialEq for FontSettingsView<'_, K> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<'a, K: FontSettingKind> FontSettingsView<'a, K> {
    /// A view over raw words (malformed tails read as fewer settings, never panic).
    #[inline]
    pub const fn from_words(words: &'a [u32]) -> Self {
        Self(words, PhantomData)
    }

    /// Number of encoded settings.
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

    /// `true` when no setting is present.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes setting `index`, or `None` if out of bounds or malformed.
    #[inline]
    pub fn get(self, index: usize) -> Option<FontSetting<K::Value>> {
        if index >= self.len() {
            return None;
        }
        let base = 1 + index * 2;
        Some(FontSetting {
            tag: FontTag::from_be_u32(self.0[base])?,
            value: K::from_word(self.0[base + 1])?,
        })
    }

    /// Zero-allocation iterator over every well-formed setting.
    #[inline]
    pub fn iter(self) -> impl Iterator<Item = FontSetting<K::Value>> + 'a {
        (0..self.len()).filter_map(move |i| self.get(i))
    }

    /// Writes this view as a CSS value into `out` with zero allocations.
    pub fn write_css(self, out: &mut impl fmt::Write) -> fmt::Result {
        write_settings_css::<K>(self.iter(), out)
    }

    /// The CSS value (`"normal"` when empty).
    pub fn to_css_string(self) -> String {
        let mut out = String::new();
        let _ = self.write_css(&mut out);
        out
    }
}

impl<K: FontSettingKind> FlatResource for FontSettings<K> {
    const KIND: Key64 = K::KIND;
    type View<'a> = FontSettingsView<'a, K>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_FONT_SETTINGS {
            return false;
        }
        let mut prev: Option<FontTag> = None;
        for s in self.0.iter() {
            if K::canonical(s.value).is_none() || prev.is_some_and(|p| s.tag <= p) {
                return false;
            }
            prev = Some(s.tag);
        }
        out.reserve(1 + self.0.len() * 2);
        out.push(self.0.len() as u32);
        for s in self.0.iter() {
            out.push(s.tag.to_be_u32());
            out.push(K::to_word(s.value));
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count) = words.first() else {
            return false;
        };
        let count = count as usize;
        if count > MAX_FONT_SETTINGS || words.len() != 1 + count * 2 {
            return false;
        }
        let mut prev: Option<FontTag> = None;
        for pair in words[1..].chunks_exact(2) {
            let Some(tag) = FontTag::from_be_u32(pair[0]) else {
                return false;
            };
            if prev.is_some_and(|p| tag <= p) || K::from_word(pair[1]).is_none() {
                return false;
            }
            prev = Some(tag);
        }
        true
    }

    #[inline(always)]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        FontSettingsView::from_words(words.as_slice())
    }
}

#[cfg(test)]
mod tests;
