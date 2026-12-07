//! Sparse `DragDrop` table (`nv.drag_drop`), [`DragAcceptMask`], and [`DropEffect`].
//!
//! Attached strictly on draggable sources and drop targets so non-drag nodes incur **0 bytes**
//! of table storage overhead.

use nativeview_store::{word_flags, NvTable, Str, WordEnum};

word_flags! {
    /// Accepted drag payload categories packed into 5 bits.
    pub struct DragAcceptMask(u8) {
        /// Accept in-app drags originating from nodes in the same engine instance.
        const INTERNAL = 1 << 0;
        /// Accept OS file drops.
        const FILES = 1 << 1;
        /// Accept plain text (`text/plain`) payloads.
        const TEXT = 1 << 2;
        /// Accept URI list (`text/uri-list`) payloads.
        const URI_LIST = 1 << 3;
        /// Accept application-defined custom MIME payloads.
        const CUSTOM = 1 << 4;
    }
}

impl DragAcceptMask {
    /// Parses a comma- or whitespace-separated accept specification
    /// (`"internal"`, `"files"`, `"text"`, `"uri-list"` / `"uris"`, `"custom"`, `"all"` / `"*"`, `"none"`).
    pub fn parse(raw: &str) -> Self {
        let mut mask = Self::EMPTY;
        for tok in raw.split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '|') {
            let t = tok.trim();
            if t.is_empty() || t.eq_ignore_ascii_case("none") {
                continue;
            }
            if t == "*" || t.eq_ignore_ascii_case("all") {
                mask |= Self::ALL;
            } else if t.eq_ignore_ascii_case("internal") {
                mask |= Self::INTERNAL;
            } else if t.eq_ignore_ascii_case("files") || t.eq_ignore_ascii_case("file") {
                mask |= Self::FILES;
            } else if t.eq_ignore_ascii_case("text") || t.eq_ignore_ascii_case("text/plain") {
                mask |= Self::TEXT;
            } else if t.eq_ignore_ascii_case("uri-list")
                || t.eq_ignore_ascii_case("uri_list")
                || t.eq_ignore_ascii_case("uris")
                || t.eq_ignore_ascii_case("text/uri-list")
            {
                mask |= Self::URI_LIST;
            } else if t.eq_ignore_ascii_case("custom") {
                mask |= Self::CUSTOM;
            }
        }
        mask
    }
}

/// Visual and semantic drop operation feedback (`#[repr(u8)]`, zero manual converters).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum DropEffect {
    /// Drop is not allowed or has no effect.
    #[default]
    None = 0,
    /// Dropping creates a copy of the dragged item.
    Copy = 1,
    /// Dropping moves the dragged item to the target.
    Move = 2,
    /// Dropping establishes a link/reference to the dragged item.
    Link = 3,
}

impl DropEffect {
    /// Returns the raw `u8` discriminant matching the ABI representation.
    #[inline(always)]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Parses a W3C/HTML `dropEffect` keyword (`"none"`, `"copy"`, `"move"`, `"link"`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else if s.eq_ignore_ascii_case("copy") {
            Some(Self::Copy)
        } else if s.eq_ignore_ascii_case("move") {
            Some(Self::Move)
        } else if s.eq_ignore_ascii_case("link") {
            Some(Self::Link)
        } else {
            None
        }
    }
}

/// Sparse drag-and-drop configuration & listener table (`nv.drag_drop`).
///
/// Packs `draggable` (1 b) + `accept` (5 b) + `drop_effect` (2 b) into one 32-bit word alongside
/// `drag_mime` (`Str`, 2 words), `drag_data` (`Str`, 2 words), and `events_word` (1 word) = 6 words.
#[derive(NvTable)]
#[nv_table(
    name = "nv.drag_drop",
    storage = "sparse",
    flags = "publish",
    events = nativeview_abi::DragDropEvent
)]
pub struct DragDrop {
    /// Whether this node can initiate a drag operation.
    #[effect(events, semantics)]
    pub draggable: bool,
    /// Bitmask of drag payload categories this node accepts as a drop target.
    #[effect(events, semantics)]
    pub accept: DragAcceptMask,
    /// Requested drop effect cursor/feedback when dragging over this target.
    #[effect(events, semantics)]
    pub drop_effect: DropEffect,
    /// MIME type advertised when dragging this node.
    #[effect(events)]
    pub drag_mime: Str,
    /// Inline string payload exported when dragging this node.
    #[effect(events)]
    pub drag_data: Str,
}

const _: () = {
    assert!(DragDrop::DESC.defaults.len() == 6);
};
