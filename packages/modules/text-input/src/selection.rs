//! Canonical UTF-8 selection coordinates ([`TextSelection`]), zero-allocation UTF-8 ↔ UTF-16
//! offset conversions, and inline event payload codecs for `nv.text_input`.

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Inline event payload layout for `nv.text_input` selection reports.
    pub policy TEXT_INPUT_SELECTION_POLICY = "text-input-selection" in PolicyHome::Module("text-input"), consumers [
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
    /// Sentinel written into `TableEventInput::payload[2]` when `payload[0..2]` carry an explicit
    /// [`TextSelection`] (`[anchor_utf8, focus_utf8, 1, 0, 0, 0]`).
    ///
    /// Distinguishes an explicit `(0, 0)` caret report from a zero-filled `[0; 6]` payload
    /// (no selection reported).
    pub const TEXT_INPUT_EVENT_SELECTION_PRESENT: u32 = 1;
    /// Bit 0 of `TextInputEvent::SelectionRect` `payload[4]` flags: rect payload is populated.
    pub const TEXT_INPUT_RECT_FLAG_PRESENT: u32 = 1;
    /// Bit 1 of `TextInputEvent::SelectionRect` `payload[4]` flags: rect encloses a non-collapsed range.
    pub const TEXT_INPUT_RECT_FLAG_RANGE: u32 = 2;
    /// Bit 2 of `TextInputEvent::SelectionRect` `payload[4]` flags: rect is clipped by the field viewport.
    pub const TEXT_INPUT_RECT_FLAG_CLIPPED: u32 = 4;
    /// Bit 3 of `TextInputEvent::SelectionRect` `payload[4]` flags: caret/selection line reads right-to-left.
    pub const TEXT_INPUT_RECT_FLAG_RTL: u32 = 8;
    /// Bit 4 of `TextInputEvent::SelectionRect` `payload[4]` flags: active IME composition preedit.
    pub const TEXT_INPUT_RECT_FLAG_COMPOSING: u32 = 16;
    /// Sentinel value for `TextInput::rect_query_start` meaning "query the live active caret/selection".
    pub const TEXT_INPUT_RECT_QUERY_LIVE: u64 = 0xFFFF_FFFF;
}

/// Directional UTF-8 byte selection range inside a `TextInput` buffer.
///
/// `anchor` is the fixed end where the selection started and `focus` is the active caret end.
/// Hosts whose native text widgets do not track selection direction (such as Apple `NSRange`)
/// report ordered `(location, location + length)` where `anchor <= focus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextSelection {
    /// Selection anchor (UTF-8 byte offset).
    pub anchor: u32,
    /// Active caret / focus end (UTF-8 byte offset).
    pub focus: u32,
}

impl TextSelection {
    /// Creates a directional selection from `anchor` to `focus` (UTF-8 byte offsets).
    #[must_use]
    #[inline]
    pub const fn new(anchor: u32, focus: u32) -> Self {
        Self { anchor, focus }
    }

    /// Creates a collapsed caret selection at UTF-8 byte offset `offset`.
    #[must_use]
    #[inline]
    pub const fn collapsed(offset: u32) -> Self {
        Self {
            anchor: offset,
            focus: offset,
        }
    }

    /// Returns `true` when `anchor == focus` (collapsed caret with no highlighted range).
    #[must_use]
    #[inline]
    pub const fn is_collapsed(self) -> bool {
        self.anchor == self.focus
    }

    /// Returns the active caret byte offset (`focus`).
    #[must_use]
    #[inline]
    pub const fn caret(self) -> u32 {
        self.focus
    }

    /// Returns ordered `(start, end)` UTF-8 byte offsets with `start <= end`.
    #[must_use]
    #[inline]
    pub const fn ordered(self) -> (u32, u32) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    /// Clamps both `anchor` and `focus` to valid UTF-8 character boundaries within `text`.
    #[must_use]
    #[inline]
    pub fn clamp(self, text: &str) -> Self {
        let len = text.len();
        let a = text.floor_char_boundary((self.anchor as usize).min(len));
        let f = text.floor_char_boundary((self.focus as usize).min(len));
        Self {
            anchor: a as u32,
            focus: f as u32,
        }
    }
}

/// Encodes a [`TextSelection`] into the 6-word inline event payload (`[anchor, focus, 1, 0, 0, 0]`).
#[must_use]
#[inline]
pub const fn encode_selection_payload(selection: TextSelection) -> [u32; 6] {
    [
        selection.anchor,
        selection.focus,
        TEXT_INPUT_EVENT_SELECTION_PRESENT,
        0,
        0,
        0,
    ]
}

/// Decodes an explicit [`TextSelection`] from a 6-word inline event payload, returning `None`
/// when `payload[2] != TEXT_INPUT_EVENT_SELECTION_PRESENT`.
#[must_use]
#[inline]
pub const fn decode_selection_payload(payload: &[u32; 6]) -> Option<TextSelection> {
    if payload[2] == TEXT_INPUT_EVENT_SELECTION_PRESENT {
        Some(TextSelection {
            anchor: payload[0],
            focus: payload[1],
        })
    } else {
        None
    }
}

/// Converts a UTF-8 byte offset in `text` to a UTF-16 code-unit offset with zero allocations.
///
/// Out-of-bounds or mid-codepoint offsets are clamped down via `floor_char_boundary`.
#[must_use]
#[inline]
pub fn utf8_byte_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    let clamped = text.floor_char_boundary(byte_offset.min(text.len()));
    let mut u16_off = 0usize;
    for ch in text[..clamped].chars() {
        u16_off += ch.len_utf16();
    }
    u16_off
}

/// Converts a UTF-16 code-unit offset in `text` to a UTF-8 byte offset with zero allocations.
///
/// If `utf16_offset` lands on the trailing surrogate of a 2-unit UTF-16 pair (e.g. an emoji),
/// clamps down to the start byte of that Unicode scalar value so the result is always a valid
/// UTF-8 character boundary. Out-of-bounds offsets clamp to `text.len()`.
#[must_use]
#[inline]
pub fn utf16_offset_to_utf8_byte(text: &str, utf16_offset: usize) -> usize {
    let mut u16_cur = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if u16_cur >= utf16_offset {
            return byte_idx;
        }
        let next_u16 = u16_cur + ch.len_utf16();
        if next_u16 > utf16_offset {
            // Mid-surrogate pair -> clamp to the scalar boundary.
            return byte_idx;
        }
        u16_cur = next_u16;
    }
    text.len()
}
