//! Flat resource wire codec (`TextHighlights`) and canonical light/dark highlight & touch
//! handle color policy for selection and find-in-page spans (`Visual::text_highlights`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::{ColorRgba, Key64};
use nativeview_store::{FlatResource, ValidatedWords};

nativeview_abi::nv_policy! {
    /// Canonical cross-host text selection & find-in-page highlight palette, flags, and touch
    /// handle geometry policy shared by Rust (`nativeview-tables`), C++ (`host-cxx`), and Dart
    /// (`host-dart`).
    pub policy TEXT_HIGHLIGHT_POLICY = "text-highlight" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/core/host-cxx/include/nv/host/text_selection.hpp" },
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/core/host-dart/lib/src/scene/text_highlights.dart" },
    ];
    /// Packed RGBA8888 light-mode selection fill (`rgba(10, 132, 255, 66)`).
    pub const POLICY_SELECTION_FILL_LIGHT: u32 = ColorRgba::rgba(10, 132, 255, 66).to_u32();
    /// Packed RGBA8888 dark-mode selection fill (`rgba(64, 156, 255, 96)`).
    pub const POLICY_SELECTION_FILL_DARK: u32 = ColorRgba::rgba(64, 156, 255, 96).to_u32();
    /// Packed RGBA8888 light-mode touch drag handle accent (`rgba(0, 122, 255, 255)`).
    pub const POLICY_SELECTION_HANDLE_LIGHT: u32 = ColorRgba::rgba(0, 122, 255, 255).to_u32();
    /// Packed RGBA8888 dark-mode touch drag handle accent (`rgba(10, 132, 255, 255)`).
    pub const POLICY_SELECTION_HANDLE_DARK: u32 = ColorRgba::rgba(10, 132, 255, 255).to_u32();
    /// Packed RGBA8888 light-mode passive find match tint (`rgba(255, 214, 10, 115)`).
    pub const POLICY_FIND_PASSIVE_FILL_LIGHT: u32 = ColorRgba::rgba(255, 214, 10, 115).to_u32();
    /// Packed RGBA8888 dark-mode passive find match tint (`rgba(255, 214, 10, 92)`).
    pub const POLICY_FIND_PASSIVE_FILL_DARK: u32 = ColorRgba::rgba(255, 214, 10, 92).to_u32();
    /// Packed RGBA8888 light-mode active find match tint (`rgba(255, 149, 0, 178)`).
    pub const POLICY_FIND_ACTIVE_FILL_LIGHT: u32 = ColorRgba::rgba(255, 149, 0, 178).to_u32();
    /// Packed RGBA8888 dark-mode active find match tint (`rgba(255, 159, 10, 168)`).
    pub const POLICY_FIND_ACTIVE_FILL_DARK: u32 = ColorRgba::rgba(255, 159, 10, 168).to_u32();
}

/// Highlight kind carried on [`TextHighlightSpan::kind`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum TextHighlightKind {
    /// Active user text selection (supports start/end touch drag handles).
    #[default]
    Selection = 0,
    /// Non-active find-in-page match highlight.
    FindPassive = 1,
    /// Currently focused find-in-page match highlight.
    FindActive = 2,
}

/// Bitflag on [`TextHighlightSpan::flags`]: paint the start (leading) touch drag handle.
pub const TEXT_HIGHLIGHT_FLAG_START_HANDLE: u8 = 1 << 0;
/// Bitflag on [`TextHighlightSpan::flags`]: paint the end (trailing) touch drag handle.
pub const TEXT_HIGHLIGHT_FLAG_END_HANDLE: u8 = 1 << 1;
/// Bitflag on [`TextHighlightSpan::flags`]: resolve default highlight/handle tints for dark mode.
pub const TEXT_HIGHLIGHT_FLAG_DARK_SCHEME: u8 = 1 << 2;

/// Canonical light-mode user selection fill tint (`rgba(10, 132, 255, 66)`).
pub const SELECTION_FILL_LIGHT: ColorRgba = ColorRgba::from_u32(POLICY_SELECTION_FILL_LIGHT);
/// Canonical dark-mode user selection fill tint (`rgba(64, 156, 255, 96)`).
pub const SELECTION_FILL_DARK: ColorRgba = ColorRgba::from_u32(POLICY_SELECTION_FILL_DARK);
/// Canonical light-mode touch drag handle accent (`rgba(0, 122, 255, 255)`).
pub const SELECTION_HANDLE_LIGHT: ColorRgba = ColorRgba::from_u32(POLICY_SELECTION_HANDLE_LIGHT);
/// Canonical dark-mode touch drag handle accent (`rgba(10, 132, 255, 255)`).
pub const SELECTION_HANDLE_DARK: ColorRgba = ColorRgba::from_u32(POLICY_SELECTION_HANDLE_DARK);
/// Canonical light-mode passive find-in-page match tint (`rgba(255, 214, 10, 115)`).
pub const FIND_PASSIVE_FILL_LIGHT: ColorRgba = ColorRgba::from_u32(POLICY_FIND_PASSIVE_FILL_LIGHT);
/// Canonical dark-mode passive find-in-page match tint (`rgba(255, 214, 10, 92)`).
pub const FIND_PASSIVE_FILL_DARK: ColorRgba = ColorRgba::from_u32(POLICY_FIND_PASSIVE_FILL_DARK);
/// Canonical light-mode active find-in-page match tint (`rgba(255, 149, 0, 178)`).
pub const FIND_ACTIVE_FILL_LIGHT: ColorRgba = ColorRgba::from_u32(POLICY_FIND_ACTIVE_FILL_LIGHT);
/// Canonical dark-mode active find-in-page match tint (`rgba(255, 159, 10, 168)`).
pub const FIND_ACTIVE_FILL_DARK: ColorRgba = ColorRgba::from_u32(POLICY_FIND_ACTIVE_FILL_DARK);

/// Resolves the canonical fill color for `kind` under `dark` mode, honoring a non-zero
/// `explicit_rgba` override when provided.
#[inline]
pub const fn resolve_highlight_color(
    kind: TextHighlightKind,
    explicit_rgba: u32,
    dark: bool,
) -> ColorRgba {
    if explicit_rgba != 0 {
        return ColorRgba::from_u32(explicit_rgba);
    }
    match (kind, dark) {
        (TextHighlightKind::Selection, false) => SELECTION_FILL_LIGHT,
        (TextHighlightKind::Selection, true) => SELECTION_FILL_DARK,
        (TextHighlightKind::FindPassive, false) => FIND_PASSIVE_FILL_LIGHT,
        (TextHighlightKind::FindPassive, true) => FIND_PASSIVE_FILL_DARK,
        (TextHighlightKind::FindActive, false) => FIND_ACTIVE_FILL_LIGHT,
        (TextHighlightKind::FindActive, true) => FIND_ACTIVE_FILL_DARK,
    }
}

/// Returns the canonical touch drag handle accent color for `dark` mode.
#[inline]
pub const fn selection_handle_color(dark: bool) -> ColorRgba {
    if dark {
        SELECTION_HANDLE_DARK
    } else {
        SELECTION_HANDLE_LIGHT
    }
}

/// One UTF-8 byte highlight span (`start_byte..end_byte`) on a text leaf or paragraph root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextHighlightSpan {
    /// Inclusive UTF-8 start byte offset within the node's text.
    pub start_byte: u32,
    /// Exclusive UTF-8 end byte offset within the node's text.
    pub end_byte: u32,
    /// Visual highlight role (`Selection`, `FindPassive`, `FindActive`).
    pub kind: TextHighlightKind,
    /// Bitmask of `TEXT_HIGHLIGHT_FLAG_*`.
    pub flags: u8,
    /// Optional explicit packed RGBA8888 fill override (`0` = canonical theme-aware default).
    pub color: u32,
}

impl TextHighlightSpan {
    /// Creates a selection highlight span with optional start/end touch handles.
    #[inline]
    pub const fn selection(
        start_byte: u32,
        end_byte: u32,
        show_start_handle: bool,
        show_end_handle: bool,
        dark_scheme: bool,
    ) -> Self {
        let mut flags = 0u8;
        if show_start_handle {
            flags |= TEXT_HIGHLIGHT_FLAG_START_HANDLE;
        }
        if show_end_handle {
            flags |= TEXT_HIGHLIGHT_FLAG_END_HANDLE;
        }
        if dark_scheme {
            flags |= TEXT_HIGHLIGHT_FLAG_DARK_SCHEME;
        }
        Self {
            start_byte,
            end_byte,
            kind: TextHighlightKind::Selection,
            flags,
            color: 0,
        }
    }

    /// Creates a find-in-page match highlight span (`active = true` for the current match).
    #[inline]
    pub const fn find_match(
        start_byte: u32,
        end_byte: u32,
        active: bool,
        dark_scheme: bool,
    ) -> Self {
        Self {
            start_byte,
            end_byte,
            kind: if active {
                TextHighlightKind::FindActive
            } else {
                TextHighlightKind::FindPassive
            },
            flags: if dark_scheme {
                TEXT_HIGHLIGHT_FLAG_DARK_SCHEME
            } else {
                0
            },
            color: 0,
        }
    }

    /// Returns `true` when this span requests the leading touch drag handle.
    #[inline]
    pub const fn show_start_handle(self) -> bool {
        (self.flags & TEXT_HIGHLIGHT_FLAG_START_HANDLE) != 0
    }

    /// Returns `true` when this span requests the trailing touch drag handle.
    #[inline]
    pub const fn show_end_handle(self) -> bool {
        (self.flags & TEXT_HIGHLIGHT_FLAG_END_HANDLE) != 0
    }

    /// Returns `true` when this span explicitly requests dark-mode palette resolution.
    #[inline]
    pub const fn is_dark(self) -> bool {
        (self.flags & TEXT_HIGHLIGHT_FLAG_DARK_SCHEME) != 0
    }
}

/// Maximum highlight spans encoded in a single [`TextHighlights`] resource.
pub const MAX_TEXT_HIGHLIGHT_SPANS: usize = 4096;

/// Flat `ResourceStore` payload carrying all active highlight spans on one text node
/// (`nv.res.text_highlights`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextHighlights {
    /// Ordered highlight spans for this node.
    pub spans: Vec<TextHighlightSpan>,
}

impl TextHighlights {
    /// Creates a [`TextHighlights`] payload from `spans`.
    #[inline]
    pub fn new(spans: Vec<TextHighlightSpan>) -> Self {
        Self { spans }
    }
}

/// Zero-copy borrowed view over validated [`TextHighlights`] words in `ResourceStore`.
#[derive(Debug, Clone, Copy)]
pub struct TextHighlightsView<'a>(&'a [u32]);

impl<'a> TextHighlightsView<'a> {
    /// Returns the number of encoded highlight spans.
    #[inline]
    pub fn len(self) -> usize {
        self.0.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` when zero spans are encoded.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns the `index`-th [`TextHighlightSpan`], or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<TextHighlightSpan> {
        if index >= self.len() {
            return None;
        }
        let base = 1 + index * 4;
        let meta = self.0[base + 2];
        Some(TextHighlightSpan {
            start_byte: self.0[base],
            end_byte: self.0[base + 1],
            kind: TextHighlightKind::try_from_u8((meta & 0xFF) as u8)?,
            flags: ((meta >> 8) & 0xFF) as u8,
            color: self.0[base + 3],
        })
    }

    /// Iterates over all encoded [`TextHighlightSpan`]s with zero heap allocations.
    #[inline]
    pub fn iter(self) -> impl Iterator<Item = TextHighlightSpan> + 'a {
        (0..self.len()).filter_map(move |i| self.get(i))
    }
}

impl FlatResource for TextHighlights {
    const KIND: Key64 = Key64::of("nv.res.text_highlights");
    type View<'a> = TextHighlightsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.spans.len() > MAX_TEXT_HIGHLIGHT_SPANS {
            return false;
        }
        out.reserve(1 + self.spans.len() * 4);
        out.push(self.spans.len() as u32);
        for span in &self.spans {
            out.push(span.start_byte);
            out.push(span.end_byte);
            out.push(u32::from(span.kind as u8) | (u32::from(span.flags) << 8));
            out.push(span.color);
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > MAX_TEXT_HIGHLIGHT_SPANS || words.len() != 1 + count * 4 {
            return false;
        }
        for i in 0..count {
            let meta = words[1 + i * 4 + 2];
            if TextHighlightKind::try_from_u8((meta & 0xFF) as u8).is_none() || (meta >> 16) != 0 {
                return false;
            }
        }
        true
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> TextHighlightsView<'_> {
        TextHighlightsView(words.as_slice())
    }
}
