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

mod wire;

use core::ops::{BitAnd, BitOr, BitOrAssign};

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::ColorRgba;

pub use wire::{TextInputSpansIter, TextInputSpansView, clamp_span_to_text, painted_spans};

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
