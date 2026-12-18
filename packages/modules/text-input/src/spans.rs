//! Zero-allocation styled attributed-string spans ([`TextInputSpan`], [`TextInputSpans`],
//! [`TextInputSpansView`]) stored as a canonical flat [`FlatResource`]
//! (`"nv.res.text_input_spans"`).
//!
//! ## Wire Layout (Little-Endian `u32` Words)
//!
//! Fixed-stride flat word buffer designed for zero-allocation decoding in Rust, C++, Swift, Java,
//! Kotlin, Dart, and JavaScript:
//!
//! - **Header (3 `u32` words = 12 bytes)**:
//!   - `word[0]`: `count: u32` (`0..=MAX_TEXT_INPUT_SPANS`)
//!   - `word[1]`: `hash_lo: u32` (low 32 bits of `xxh64_words(&words[3..], KIND.0)`)
//!   - `word[2]`: `hash_hi: u32` (high 32 bits of `xxh64_words(&words[3..], KIND.0)`)
//! - **Per-span entry (5 `u32` words = 20 bytes, at `base = 3 + index * 5`)**:
//!   - `words[base + 0]`: `start_byte: u32` (inclusive UTF-8 byte offset)
//!   - `words[base + 1]`: `end_byte: u32` (exclusive UTF-8 byte offset, strictly `start_byte < end_byte`)
//!   - `words[base + 2]`: `color_rgba: u32` (`0` = inherit input text color, else packed LE `[r, g, b, a]`)
//!   - `words[base + 3]`: `background_rgba: u32` (`0` = transparent/none, else packed LE `[r, g, b, a]`)
//!   - `words[base + 4]`: `font_weight: u16` (low 16 bits: `0` = inherit, `1..=1000` = CSS weight) |
//!     `(flags: u16) << 16` (high 16 bits: [`TextInputSpanFlags`]).
//!
//! ## Canonical Invariants
//!
//! - `count <= MAX_TEXT_INPUT_SPANS` (`2_048`)
//! - `words.len() == 3 + count * 5`
//! - Every span satisfies `start_byte < end_byte`, `font_weight <= 1000`, and `flags` contains only
//!   known bits (`0x000F`).
//! - Spans are strictly ordered and non-overlapping: `prev.end_byte <= next.start_byte`.
//! - `hash_lo | (hash_hi << 32) == xxh64_words(&words[3..], TextInputSpans::KIND.0)`.

use core::ops::{BitAnd, BitOr, BitOrAssign};

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::{ColorRgba, Key64};
use nativeview_hash::xxh64_words;
use nativeview_store::{FlatResource, ValidatedWords};

nativeview_abi::nv_policy! {
    /// Wire limits and style bitflags for `nv.res.text_input_spans`.
    pub policy TEXT_INPUT_SPANS_POLICY = "text-input-spans" in PolicyHome::Module("text-input"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/text-input/cxx/include/nv/text_input/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/text-input/apple/Sources/NativeViewTextInputApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/text-input/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/text-input/dart/lib/",
        },
    ];
    /// Maximum number of styled spans encoded in a single `TextInputSpans` resource.
    pub const MAX_TEXT_INPUT_SPANS: usize = 2_048;
    /// Number of `u32` words in the `nv.res.text_input_spans` header (`[count, hash_lo, hash_hi]`).
    pub const TEXT_INPUT_SPANS_HEADER_WORDS: usize = 3;
    /// Number of `u32` words per encoded `TextInputSpan` entry.
    pub const TEXT_INPUT_SPAN_ENTRY_WORDS: usize = 5;
    /// Maximum valid explicit CSS font weight (`1..=1000`; `0` = inherit).
    pub const MAX_TEXT_INPUT_SPAN_FONT_WEIGHT: u16 = 1_000;
    /// Render glyphs in italic / oblique slant.
    pub const TEXT_INPUT_SPAN_FLAG_ITALIC: u32 = 1 << 0;
    /// Render a baseline underline beneath the span.
    pub const TEXT_INPUT_SPAN_FLAG_UNDERLINE: u32 = 1 << 1;
    /// Render a horizontal strikethrough across the span.
    pub const TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH: u32 = 1 << 2;
    /// Render glyphs with a monospace font family.
    pub const TEXT_INPUT_SPAN_FLAG_MONOSPACE: u32 = 1 << 3;
}

const KNOWN_FLAGS_MASK: u16 = (TEXT_INPUT_SPAN_FLAG_ITALIC
    | TEXT_INPUT_SPAN_FLAG_UNDERLINE
    | TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH
    | TEXT_INPUT_SPAN_FLAG_MONOSPACE) as u16;

/// Bitflags controlling inline typography and decorations on a [`TextInputSpan`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextInputSpanFlags(u16);

impl TextInputSpanFlags {
    /// No style flags set (inherit font style, family, and decorations).
    pub const EMPTY: Self = Self(0);
    /// Render glyphs in italic / oblique slant.
    pub const ITALIC: Self = Self(TEXT_INPUT_SPAN_FLAG_ITALIC as u16);
    /// Render a baseline underline beneath the span.
    pub const UNDERLINE: Self = Self(TEXT_INPUT_SPAN_FLAG_UNDERLINE as u16);
    /// Render a horizontal strikethrough across the span.
    pub const STRIKETHROUGH: Self = Self(TEXT_INPUT_SPAN_FLAG_STRIKETHROUGH as u16);
    /// Render glyphs with a monospace font family.
    pub const MONOSPACE: Self = Self(TEXT_INPUT_SPAN_FLAG_MONOSPACE as u16);

    /// Constructs flags from raw bits, truncating unknown high bits.
    #[inline] pub const fn from_bits_truncate(bits: u16) -> Self { Self(bits & KNOWN_FLAGS_MASK) }

    /// Constructs flags from raw bits, returning `None` if any unknown bit is set.
    #[inline]
    pub const fn from_bits(bits: u16) -> Option<Self> {
        if (bits & !KNOWN_FLAGS_MASK) == 0 { Some(Self(bits)) } else { None }
    }

    /// Raw packed `u16` bitmask.
    #[inline] pub const fn bits(self) -> u16 { self.0 }
    /// Returns `true` when no flags are set.
    #[inline] pub const fn is_empty(self) -> bool { self.0 == 0 }
    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline] pub const fn contains(self, other: Self) -> bool { (self.0 & other.0) == other.0 }
    /// Returns `true` when [`Self::ITALIC`] is set.
    #[inline] pub const fn italic(self) -> bool { self.contains(Self::ITALIC) }
    /// Returns `true` when [`Self::UNDERLINE`] is set.
    #[inline] pub const fn underline(self) -> bool { self.contains(Self::UNDERLINE) }
    /// Returns `true` when [`Self::STRIKETHROUGH`] is set.
    #[inline] pub const fn strikethrough(self) -> bool { self.contains(Self::STRIKETHROUGH) }
    /// Returns `true` when [`Self::MONOSPACE`] is set.
    #[inline] pub const fn monospace(self) -> bool { self.contains(Self::MONOSPACE) }
}

impl BitOr for TextInputSpanFlags {
    type Output = Self;
    #[inline] fn bitor(self, rhs: Self) -> Self::Output { Self((self.0 | rhs.0) & KNOWN_FLAGS_MASK) }
}

impl BitOrAssign for TextInputSpanFlags {
    #[inline] fn bitor_assign(&mut self, rhs: Self) { self.0 = (self.0 | rhs.0) & KNOWN_FLAGS_MASK; }
}

impl BitAnd for TextInputSpanFlags {
    type Output = Self;
    #[inline] fn bitand(self, rhs: Self) -> Self::Output { Self(self.0 & rhs.0) }
}

/// One styled UTF-8 byte range inside a [`crate::TextInput`] value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextInputSpan {
    /// Inclusive UTF-8 byte start offset in the input text.
    pub start_byte: u32,
    /// Exclusive UTF-8 byte end offset in the input text (`start_byte < end_byte`).
    pub end_byte: u32,
    /// Packed little-endian RGBA foreground color (`0` = inherit input text color).
    pub color_rgba: u32,
    /// Packed little-endian RGBA background highlight color (`0` = transparent / none).
    pub background_rgba: u32,
    /// Explicit CSS font weight (`0` = inherit, `1..=1000` = explicit weight).
    pub font_weight: u16,
    /// Inline style/decoration flags.
    pub flags: TextInputSpanFlags,
}

impl TextInputSpan {
    /// Creates an unstyled span covering `[start_byte, end_byte)`.
    #[inline]
    pub const fn new(start_byte: u32, end_byte: u32) -> Self {
        Self {
            start_byte,
            end_byte,
            color_rgba: 0,
            background_rgba: 0,
            font_weight: 0,
            flags: TextInputSpanFlags::EMPTY,
        }
    }

    /// Sets the foreground text color (`ColorRgba::TRANSPARENT` inherits the input text color).
    #[inline]
    pub const fn with_color(mut self, color: ColorRgba) -> Self {
        self.color_rgba = if color.a == 0 { 0 } else { color.to_u32() };
        self
    }

    /// Sets the background highlight color (`ColorRgba::TRANSPARENT` clears highlight).
    #[inline]
    pub const fn with_background(mut self, color: ColorRgba) -> Self {
        self.background_rgba = if color.a == 0 { 0 } else { color.to_u32() };
        self
    }

    /// Sets an explicit CSS font weight (`0` = inherit; values `> 1000` clamp to `1000`).
    #[inline]
    pub const fn with_font_weight(mut self, weight: u16) -> Self {
        self.font_weight = if weight > MAX_TEXT_INPUT_SPAN_FONT_WEIGHT {
            MAX_TEXT_INPUT_SPAN_FONT_WEIGHT
        } else {
            weight
        };
        self
    }

    /// Sets the full [`TextInputSpanFlags`] bitmask.
    #[inline]
    pub const fn with_flags(mut self, flags: TextInputSpanFlags) -> Self {
        self.flags = TextInputSpanFlags::from_bits_truncate(flags.bits());
        self
    }

    #[inline]
    const fn with_flag(mut self, flag: TextInputSpanFlags) -> Self {
        self.flags = TextInputSpanFlags::from_bits_truncate(self.flags.bits() | flag.bits());
        self
    }

    /// Adds [`TextInputSpanFlags::ITALIC`].
    #[inline] pub const fn italic(self) -> Self { self.with_flag(TextInputSpanFlags::ITALIC) }
    /// Adds [`TextInputSpanFlags::UNDERLINE`].
    #[inline] pub const fn underline(self) -> Self { self.with_flag(TextInputSpanFlags::UNDERLINE) }
    /// Adds [`TextInputSpanFlags::STRIKETHROUGH`].
    #[inline] pub const fn strikethrough(self) -> Self { self.with_flag(TextInputSpanFlags::STRIKETHROUGH) }
    /// Adds [`TextInputSpanFlags::MONOSPACE`].
    #[inline] pub const fn monospace(self) -> Self { self.with_flag(TextInputSpanFlags::MONOSPACE) }

    /// Unpacks [`Self::color_rgba`] as `Some(ColorRgba)` when its alpha channel is non-zero
    /// (`alpha == 0` inherits the input text color across every host).
    #[inline]
    pub const fn color(self) -> Option<ColorRgba> {
        if (self.color_rgba >> 24) == 0 { None } else { Some(ColorRgba::from_u32(self.color_rgba)) }
    }

    /// Unpacks [`Self::background_rgba`] as `Some(ColorRgba)` when its alpha channel is non-zero
    /// (`alpha == 0` renders no background highlight across every host).
    #[inline]
    pub const fn background(self) -> Option<ColorRgba> {
        if (self.background_rgba >> 24) == 0 {
            None
        } else {
            Some(ColorRgba::from_u32(self.background_rgba))
        }
    }

    /// Returns `true` when at least one visual style attribute is set on this span.
    #[inline]
    pub const fn has_style(self) -> bool {
        (self.color_rgba >> 24) != 0
            || (self.background_rgba >> 24) != 0
            || self.font_weight != 0
            || !self.flags.is_empty()
    }

    #[inline]
    const fn sanitized(mut self) -> Self {
        if (self.color_rgba >> 24) == 0 {
            self.color_rgba = 0;
        }
        if (self.background_rgba >> 24) == 0 {
            self.background_rgba = 0;
        }
        if self.font_weight > MAX_TEXT_INPUT_SPAN_FONT_WEIGHT {
            self.font_weight = MAX_TEXT_INPUT_SPAN_FONT_WEIGHT;
        }
        self.flags = TextInputSpanFlags::from_bits_truncate(self.flags.bits());
        self
    }
}

/// Canonical, sorted, strictly non-overlapping collection of [`TextInputSpan`]s stored as a flat
/// [`FlatResource`] (`"nv.res.text_input_spans"`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextInputSpans {
    spans: Vec<TextInputSpan>,
}

impl TextInputSpans {
    /// Creates an empty [`TextInputSpans`] buffer.
    #[inline]
    pub const fn new() -> Self {
        Self { spans: Vec::new() }
    }

    /// Creates an empty [`TextInputSpans`] buffer with preallocated capacity (capped at
    /// [`MAX_TEXT_INPUT_SPANS`]).
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            spans: Vec::with_capacity(capacity.min(MAX_TEXT_INPUT_SPANS)),
        }
    }

    /// Builds a canonical sorted, non-overlapping [`TextInputSpans`] collection from any iterator.
    ///
    /// Empty spans (`start_byte >= end_byte`) are skipped; overlapping spans are discarded in
    /// sorted order so earlier spans win deterministically; length is capped at
    /// [`MAX_TEXT_INPUT_SPANS`].
    pub fn from_spans(spans: impl IntoIterator<Item = TextInputSpan>) -> Self {
        let mut out = Self::new();
        for span in spans {
            out.push(span);
        }
        out
    }

    /// Appends `span`, maintaining the canonical sorted non-overlapping invariant and
    /// [`MAX_TEXT_INPUT_SPANS`] cap.
    ///
    /// Pushing in ascending non-overlapping order runs in O(1); out-of-order pushes fall back to
    /// deterministic canonical sorting and overlap filtering.
    pub fn push(&mut self, span: TextInputSpan) -> &mut Self {
        if span.start_byte >= span.end_byte {
            return self;
        }
        let span = span.sanitized();
        match self.spans.last() {
            None => {
                self.spans.push(span);
            }
            Some(last) if span.start_byte >= last.end_byte => {
                if self.spans.len() < MAX_TEXT_INPUT_SPANS {
                    self.spans.push(span);
                }
            }
            Some(_) => {
                self.spans.push(span);
                self.canonicalize();
            }
        }
        self
    }

    /// Consuming builder variant of [`Self::push`].
    #[inline]
    pub fn with_span(mut self, span: TextInputSpan) -> Self {
        self.push(span);
        self
    }

    /// Number of canonical spans stored.
    #[inline]
    pub fn len(&self) -> usize {
        self.spans.len()
    }

    /// Returns `true` when zero spans are present.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Borrowed slice of canonical spans.
    #[inline]
    pub fn as_slice(&self) -> &[TextInputSpan] {
        &self.spans
    }

    fn canonicalize(&mut self) {
        self.spans
            .sort_by(|a, b| a.start_byte.cmp(&b.start_byte).then_with(|| a.end_byte.cmp(&b.end_byte)));
        let mut write = 0usize;
        let mut prev_end = 0u32;
        for read in 0..self.spans.len() {
            if write >= MAX_TEXT_INPUT_SPANS {
                break;
            }
            let s = self.spans[read];
            if s.start_byte >= s.end_byte {
                continue;
            }
            if write > 0 && s.start_byte < prev_end {
                continue;
            }
            self.spans[write] = s;
            prev_end = s.end_byte;
            write += 1;
        }
        self.spans.truncate(write);
    }
}

/// Zero-allocation borrowed view over an ingress-validated [`TextInputSpans`] flat word slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextInputSpansView<'a>(&'a [u32]);

impl<'a> TextInputSpansView<'a> {
    /// Validates and wraps a raw `u32` slice as a [`TextInputSpansView`] with zero allocations.
    #[inline]
    pub fn decode(words: &'a [u32]) -> Option<Self> {
        TextInputSpans::validate(words).then_some(Self(words))
    }

    /// Underlying flat `u32` word slice.
    #[inline(always)]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Deterministic 64-bit `xxh64` content hash of the span payload words.
    #[inline(always)]
    pub const fn content_hash(self) -> u64 {
        if self.0.len() < TEXT_INPUT_SPANS_HEADER_WORDS {
            0
        } else {
            (self.0[1] as u64) | ((self.0[2] as u64) << 32)
        }
    }

    /// Number of encoded spans.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.len() < TEXT_INPUT_SPANS_HEADER_WORDS {
            0
        } else {
            let max_fit = (self.0.len() - TEXT_INPUT_SPANS_HEADER_WORDS) / TEXT_INPUT_SPAN_ENTRY_WORDS;
            let count = self.0[0] as usize;
            if count < max_fit { count } else { max_fit }
        }
    }

    /// Returns `true` when zero spans are present.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes span `index` with zero allocations, or returns `None` if out of bounds.
    #[inline]
    pub const fn get(self, index: usize) -> Option<TextInputSpan> {
        if index >= self.len() {
            return None;
        }
        let base = TEXT_INPUT_SPANS_HEADER_WORDS + index * TEXT_INPUT_SPAN_ENTRY_WORDS;
        let style_word = self.0[base + 4];
        Some(TextInputSpan {
            start_byte: self.0[base],
            end_byte: self.0[base + 1],
            color_rgba: self.0[base + 2],
            background_rgba: self.0[base + 3],
            font_weight: (style_word & 0xFFFF) as u16,
            flags: TextInputSpanFlags::from_bits_truncate((style_word >> 16) as u16),
        })
    }

    /// Zero-allocation iterator over every [`TextInputSpan`] in canonical order.
    #[inline]
    pub const fn iter(self) -> TextInputSpansIter<'a> {
        TextInputSpansIter {
            view: self,
            index: 0,
            len: self.len(),
        }
    }
}

impl<'a> IntoIterator for TextInputSpansView<'a> {
    type Item = TextInputSpan;
    type IntoIter = TextInputSpansIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation [`ExactSizeIterator`] yielded by [`TextInputSpansView::iter`].
#[derive(Debug, Clone, Copy)]
pub struct TextInputSpansIter<'a> {
    view: TextInputSpansView<'a>,
    index: usize,
    len: usize,
}

impl Iterator for TextInputSpansIter<'_> {
    type Item = TextInputSpan;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.len {
            return None;
        }
        let item = self.view.get(self.index);
        self.index += 1;
        item
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.len.saturating_sub(self.index);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for TextInputSpansIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.len.saturating_sub(self.index)
    }
}

/// Safely clamps a [`TextInputSpan`]'s UTF-8 byte offsets to valid char boundaries inside `text`.
///
/// Rounds `start` up to the next char boundary and `end` down to the previous char boundary so:
/// - returned offsets are always valid UTF-8 char boundaries (`s < e <= text.len()`),
/// - mid-codepoint or out-of-range offsets never panic, and
/// - clamping strictly preserves non-overlapping monotonic order across adjacent spans.
#[inline]
pub fn clamp_span_to_text(span: TextInputSpan, text: &str) -> Option<(usize, usize)> {
    let len = text.len();
    if len == 0 || span.start_byte >= span.end_byte {
        return None;
    }
    let mut start = (span.start_byte as usize).min(len);
    let mut end = (span.end_byte as usize).min(len);
    if start >= end {
        return None;
    }
    while start < end && !text.is_char_boundary(start) {
        start += 1;
    }
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    (start < end).then_some((start, end))
}

impl FlatResource for TextInputSpans {
    const KIND: Key64 = Key64::of("nv.res.text_input_spans");
    type View<'a> = TextInputSpansView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.spans.len() > MAX_TEXT_INPUT_SPANS {
            return false;
        }
        let mut prev_end = 0u32;
        for (i, span) in self.spans.iter().enumerate() {
            if span.start_byte >= span.end_byte
                || (i > 0 && span.start_byte < prev_end)
                || span.font_weight > MAX_TEXT_INPUT_SPAN_FONT_WEIGHT
                || TextInputSpanFlags::from_bits(span.flags.bits()).is_none()
            {
                return false;
            }
            prev_end = span.end_byte;
        }

        let start = out.len();
        out.reserve(TEXT_INPUT_SPANS_HEADER_WORDS + self.spans.len() * TEXT_INPUT_SPAN_ENTRY_WORDS);
        out.push(self.spans.len() as u32);
        out.push(0); // hash_lo placeholder
        out.push(0); // hash_hi placeholder

        for span in &self.spans {
            out.push(span.start_byte);
            out.push(span.end_byte);
            out.push(span.color_rgba);
            out.push(span.background_rgba);
            let style_word = u32::from(span.font_weight) | (u32::from(span.flags.bits()) << 16);
            out.push(style_word);
        }

        let hash = xxh64_words(&out[start + TEXT_INPUT_SPANS_HEADER_WORDS..], Self::KIND.0);
        out[start + 1] = hash as u32;
        out[start + 2] = (hash >> 32) as u32;
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < TEXT_INPUT_SPANS_HEADER_WORDS {
            return false;
        }
        let count = words[0] as usize;
        if count > MAX_TEXT_INPUT_SPANS {
            return false;
        }
        let Some(expected_len) = count
            .checked_mul(TEXT_INPUT_SPAN_ENTRY_WORDS)
            .and_then(|n| n.checked_add(TEXT_INPUT_SPANS_HEADER_WORDS))
        else {
            return false;
        };
        if words.len() != expected_len {
            return false;
        }

        let mut prev_end = 0u32;
        for i in 0..count {
            let base = TEXT_INPUT_SPANS_HEADER_WORDS + i * TEXT_INPUT_SPAN_ENTRY_WORDS;
            let start_byte = words[base];
            let end_byte = words[base + 1];
            let style_word = words[base + 4];
            let font_weight = (style_word & 0xFFFF) as u16;
            let raw_flags = (style_word >> 16) as u16;
            if start_byte >= end_byte
                || (i > 0 && start_byte < prev_end)
                || font_weight > MAX_TEXT_INPUT_SPAN_FONT_WEIGHT
                || TextInputSpanFlags::from_bits(raw_flags).is_none()
            {
                return false;
            }
            prev_end = end_byte;
        }

        let stored_hash = u64::from(words[1]) | (u64::from(words[2]) << 32);
        stored_hash == xxh64_words(&words[TEXT_INPUT_SPANS_HEADER_WORDS..], Self::KIND.0)
    }

    #[inline(always)]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        TextInputSpansView(words.as_slice())
    }
}

/// The non-empty style spans a renderer paints for `ti`; `None` when the field is secure (masked
/// glyphs never carry styling) or has no spans.
#[inline]
pub fn painted_spans<'a>(
    store: &'a nativeview_store::NodeStore,
    ti: crate::TextInputRef<'a>,
    is_secure: bool,
) -> Option<TextInputSpansView<'a>> {
    let handle = ti.spans();
    if is_secure || handle.is_none() {
        return None;
    }
    store.resource::<TextInputSpans>(handle).filter(|v| !v.is_empty())
}
