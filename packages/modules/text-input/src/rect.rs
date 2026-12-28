//! Caret and selection bounding-rect query & reporting types ([`TextSelectionRect`],
//! [`TextRectQuery`]) and zero-allocation 6-word inline event payload codecs for `nv.text_input`.

use crate::selection::{
    TEXT_INPUT_RECT_FLAG_CLIPPED, TEXT_INPUT_RECT_FLAG_COMPOSING, TEXT_INPUT_RECT_FLAG_PRESENT,
    TEXT_INPUT_RECT_FLAG_RANGE, TEXT_INPUT_RECT_FLAG_RTL, TEXT_INPUT_RECT_QUERY_LIVE,
};

/// Query target for a host caret or selection bounding rectangle on an `nv.text_input` node.
///
/// Coordinates are UTF-8 byte offsets within the field's current text value (clamped by each host
/// to valid UTF-8 scalar boundaries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextRectQuery {
    /// Query the field's live active caret or selection range.
    #[default]
    LiveSelection,
    /// Query a collapsed caret bounding rect at UTF-8 byte `offset`.
    Caret(u32),
    /// Query the bounding rect enclosing UTF-8 byte range `[start, end)`.
    Range {
        /// Range start (UTF-8 byte offset).
        start: u32,
        /// Range end (UTF-8 byte offset).
        end: u32,
    },
}

const LIVE_QUERY_U32: u32 = TEXT_INPUT_RECT_QUERY_LIVE as u32;

impl TextRectQuery {
    /// Encodes this query into `(rect_query_start, rect_query_end)` table columns.
    #[must_use]
    #[inline]
    pub const fn to_table_bounds(self) -> (u32, u32) {
        match self {
            Self::LiveSelection => (LIVE_QUERY_U32, LIVE_QUERY_U32),
            Self::Caret(off) => {
                let safe = if off == LIVE_QUERY_U32 {
                    LIVE_QUERY_U32 - 1
                } else {
                    off
                };
                (safe, safe)
            }
            Self::Range { start, end } => {
                let s = if start == LIVE_QUERY_U32 {
                    LIVE_QUERY_U32 - 1
                } else {
                    start
                };
                let e = if end == LIVE_QUERY_U32 {
                    LIVE_QUERY_U32 - 1
                } else {
                    end
                };
                (s, e)
            }
        }
    }

    /// Decodes `(rect_query_start, rect_query_end)` table columns into a [`TextRectQuery`].
    #[must_use]
    #[inline]
    pub const fn from_table_bounds(start: u32, end: u32) -> Self {
        if start == LIVE_QUERY_U32 {
            Self::LiveSelection
        } else if start == end {
            Self::Caret(start)
        } else if start < end {
            Self::Range { start, end }
        } else {
            Self::Range {
                start: end,
                end: start,
            }
        }
    }
}

/// Surface-space logical bounding rectangle of a caret or text selection range reported by a host.
///
/// Coordinates `(x, y, width, height)` are in surface logical pixels (the exact same coordinate
/// space as `LayoutRect` / `use_node_rect`), ready to anchor `/` slash menus, `@` mention popovers,
/// and floating selection toolbars without host-specific coordinate conversion.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextSelectionRect {
    /// Left edge in surface logical pixels.
    pub x: f32,
    /// Top edge in surface logical pixels.
    pub y: f32,
    /// Width in surface logical pixels (caret width for collapsed carets, union width for ranges).
    pub width: f32,
    /// Height in surface logical pixels (line height for collapsed carets, union height for ranges).
    pub height: f32,
    /// `true` when this rect covers a non-collapsed selection range; `false` for a collapsed caret.
    pub is_range: bool,
    /// `true` when the target caret or selection lies partially or wholly outside the field's
    /// visible scroll viewport.
    pub clipped: bool,
    /// `true` when the text line at the caret/selection reads right-to-left.
    pub rtl: bool,
    /// `true` when an IME composition preedit is active on the field.
    pub composing: bool,
    /// Echoed `TextInput::rect_query_gen` when answering an explicit query, or `0` for live
    /// caret/selection updates.
    pub query_gen: u32,
}

impl TextSelectionRect {
    /// Creates a [`TextSelectionRect`] from surface-space logical geometry `(x, y, width, height)`.
    #[must_use]
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            is_range: false,
            clipped: false,
            rtl: false,
            composing: false,
            query_gen: 0,
        }
    }

    /// Packs the boolean metadata flags into the ABI `TEXT_INPUT_RECT_FLAG_*` bitmask.
    #[must_use]
    #[inline]
    pub const fn flags_bits(self) -> u32 {
        TEXT_INPUT_RECT_FLAG_PRESENT
            | if self.is_range { TEXT_INPUT_RECT_FLAG_RANGE } else { 0 }
            | if self.clipped { TEXT_INPUT_RECT_FLAG_CLIPPED } else { 0 }
            | if self.rtl { TEXT_INPUT_RECT_FLAG_RTL } else { 0 }
            | if self.composing { TEXT_INPUT_RECT_FLAG_COMPOSING } else { 0 }
    }

    /// Converts the geometry `(x, y, width, height)` to a [`nativeview_engine::LayoutRect`].
    #[cfg(feature = "editing")]
    #[must_use]
    #[inline]
    pub const fn layout_rect(self) -> nativeview_engine::LayoutRect {
        nativeview_engine::LayoutRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

#[inline]
fn sanitize_coord(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sanitize_extent(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Encodes a [`TextSelectionRect`] into the zero-allocation 6-word inline `NvEvent` payload
/// (`[x_bits, y_bits, width_bits, height_bits, flags, query_gen]`).
#[must_use]
#[inline]
pub fn encode_selection_rect_payload(rect: TextSelectionRect) -> [u32; 6] {
    [
        sanitize_coord(rect.x).to_bits(),
        sanitize_coord(rect.y).to_bits(),
        sanitize_extent(rect.width).to_bits(),
        sanitize_extent(rect.height).to_bits(),
        rect.flags_bits(),
        rect.query_gen,
    ]
}

/// Decodes a [`TextSelectionRect`] from a 6-word inline `NvEvent` payload, returning `None`
/// when `TEXT_INPUT_RECT_FLAG_PRESENT` is unset or any float lane is non-finite.
#[must_use]
#[inline]
pub fn decode_selection_rect_payload(payload: &[u32; 6]) -> Option<TextSelectionRect> {
    let flags = payload[4];
    if (flags & TEXT_INPUT_RECT_FLAG_PRESENT) == 0 {
        return None;
    }
    let x = f32::from_bits(payload[0]);
    let y = f32::from_bits(payload[1]);
    let width = f32::from_bits(payload[2]);
    let height = f32::from_bits(payload[3]);
    if !(x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite()) {
        return None;
    }
    Some(TextSelectionRect {
        x,
        y,
        width: width.max(0.0),
        height: height.max(0.0),
        is_range: (flags & TEXT_INPUT_RECT_FLAG_RANGE) != 0,
        clipped: (flags & TEXT_INPUT_RECT_FLAG_CLIPPED) != 0,
        rtl: (flags & TEXT_INPUT_RECT_FLAG_RTL) != 0,
        composing: (flags & TEXT_INPUT_RECT_FLAG_COMPOSING) != 0,
        query_gen: payload[5],
    })
}
