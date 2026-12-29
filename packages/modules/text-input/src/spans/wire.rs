//! Wire encoding, ingress validation, zero-allocation view, and paint helpers for
//! [`TextInputSpans`].

use nativeview_abi::Key64;
use nativeview_hash::xxh64_words;
use nativeview_store::{FlatResource, ValidatedWords};

use super::{
    MAX_TEXT_INPUT_SPANS, MAX_TEXT_INPUT_SPAN_FONT_WEIGHT, TEXT_INPUT_SPANS_HEADER_WORDS,
    TEXT_INPUT_SPAN_ENTRY_WORDS, TextInputSpan, TextInputSpanFlags, TextInputSpans,
};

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
        let spans = self.as_slice();
        if spans.len() > MAX_TEXT_INPUT_SPANS {
            return false;
        }
        let mut prev_end = 0u32;
        for (i, span) in spans.iter().enumerate() {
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
        out.reserve(TEXT_INPUT_SPANS_HEADER_WORDS + spans.len() * TEXT_INPUT_SPAN_ENTRY_WORDS);
        out.push(spans.len() as u32);
        out.push(0); // hash_lo placeholder
        out.push(0); // hash_hi placeholder

        for span in spans {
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
