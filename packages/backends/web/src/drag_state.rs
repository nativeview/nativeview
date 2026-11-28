//! Cross-platform Web drag-and-drop state, accept-mask matching, bounded LRU dropped-file
//! handle registry (`max 256`), and non-flickering ancestor enter/leave diffing.

use std::collections::VecDeque;

use nve_abi::{DragDropEvent, NodeId, MAX_DRAG_FILES};
use nve_tables::tables::{DragAcceptMask, DragDrop, DropEffect};

use crate::events::WebEventState;

/// Hard cap on live sandboxed browser `File` handles retained in [`DroppedFileLru`].
pub const MAX_DROPPED_FILES: usize = MAX_DRAG_FILES;

/// Internal MIME token stamped onto `DataTransfer` during in-app HTML5 drags.
pub const NVE_INTERNAL_DRAG_MIME: &str = "application/x-nve-drag";

/// Canonical W3C `DataTransfer.dropEffect` keyword.
#[inline]
pub const fn drop_effect_web_str(effect: DropEffect) -> &'static str {
    match effect {
        DropEffect::None => "none",
        DropEffect::Copy => "copy",
        DropEffect::Move => "move",
        DropEffect::Link => "link",
    }
}

/// Canonical W3C `DataTransfer.effectAllowed` keyword.
#[inline]
pub const fn effect_allowed_web_str(effect: DropEffect) -> &'static str {
    if matches!(effect, DropEffect::None) {
        "all"
    } else {
        drop_effect_web_str(effect)
    }
}

/// Compact 1-byte mirrored per-node drag metadata stored in [`WebEventState`]:
/// - bit 0: `draggable`
/// - bits 1..=5: `DragAcceptMask` (5 bits)
/// - bits 6..=7: `DropEffect` (2 bits)
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DragNodeMeta(u8);

impl DragNodeMeta {
    pub const EMPTY: Self = Self(0);

    #[inline(always)]
    pub const fn from_parts(
        draggable: bool,
        accept: DragAcceptMask,
        drop_effect: DropEffect,
    ) -> Self {
        let b0 = if draggable { 1u8 } else { 0u8 };
        let b1_5 = (accept.bits() & 0x1F) << 1;
        let b6_7 = (drop_effect.as_u8() & 0x03) << 6;
        Self(b0 | b1_5 | b6_7)
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn is_draggable(self) -> bool {
        (self.0 & 1) != 0
    }

    #[inline(always)]
    pub const fn accept(self) -> DragAcceptMask {
        DragAcceptMask::from_bits_truncate((self.0 >> 1) & 0x1F)
    }

    #[inline(always)]
    pub const fn drop_effect(self) -> DropEffect {
        match DropEffect::try_from_word(((self.0 >> 6) & 0x03) as u32) {
            Some(v) => v,
            None => DropEffect::None,
        }
    }

    #[inline(always)]
    pub const fn is_drop_target(self) -> bool {
        !self.accept().is_empty()
    }
}

/// Bounded monotonic-ID LRU registry (`max 256`) holding sandboxed dropped file handles.
#[derive(Debug, Clone)]
pub struct DroppedFileLru<T> {
    next_id: u64,
    cap: usize,
    entries: VecDeque<(u64, T)>,
}

impl<T> Default for DroppedFileLru<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> DroppedFileLru<T> {
    pub fn new() -> Self {
        Self::with_capacity(MAX_DROPPED_FILES)
    }

    pub fn with_capacity(cap: usize) -> Self {
        let cap = cap.max(1);
        Self {
            next_id: 1,
            cap,
            entries: VecDeque::new(),
        }
    }

    /// Inserts `item` under a fresh monotonic handle ID, evicting the least-recently-used entry
    /// when at capacity.
    pub fn insert(&mut self, item: T) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        if self.entries.len() >= self.cap {
            self.entries.pop_front();
        }
        self.entries.push_back((id, item));
        id
    }

    /// Looks up `id` without modifying LRU order.
    #[inline]
    pub fn peek(&self, id: u64) -> Option<&T> {
        self.entries.iter().find_map(|(k, v)| (*k == id).then_some(v))
    }

    /// Looks up `id` and promotes it to most-recently-used.
    pub fn get(&mut self, id: u64) -> Option<&T> {
        let pos = self.entries.iter().position(|(k, _)| *k == id)?;
        if pos + 1 < self.entries.len()
            && let Some(entry) = self.entries.remove(pos)
        {
            self.entries.push_back(entry);
        }
        self.entries.back().map(|(_, v)| v)
    }

    pub fn remove(&mut self, id: u64) -> Option<T> {
        let pos = self.entries.iter().position(|(k, _)| *k == id)?;
        self.entries.remove(pos).map(|(_, v)| v)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Returns `true` iff any draggable source or `DragStart`/`DragEnd` listener exists on the surface.
/// Enforces `[INV:drag-drop-zero-idle-listeners]`.
#[inline]
pub fn want_drag_source_listeners(st: &WebEventState) -> bool {
    st.draggable_count > 0
        || st.tracker.has_active_of::<DragDrop>(DragDropEvent::DragStart)
        || st.tracker.has_active_of::<DragDrop>(DragDropEvent::DragEnd)
}

/// Returns `true` iff any active `DragMove` listener exists on the surface.
#[inline]
pub fn want_drag_move_listener(st: &WebEventState) -> bool {
    st.tracker.has_active_of::<DragDrop>(DragDropEvent::DragMove)
}

/// Returns `true` iff any drop zone (`accept != EMPTY`) or drop-target listener exists on the surface.
/// Enforces `[INV:drag-drop-zero-idle-listeners]`.
#[inline]
pub fn want_drop_target_listeners(st: &WebEventState) -> bool {
    st.drop_target_count > 0
        || st.tracker.has_active_of::<DragDrop>(DragDropEvent::DragEnter)
        || st.tracker.has_active_of::<DragDrop>(DragDropEvent::DragOver)
        || st.tracker.has_active_of::<DragDrop>(DragDropEvent::DragLeave)
        || st.tracker.has_active_of::<DragDrop>(DragDropEvent::Drop)
}

/// Synchronous `dragover`/`dragenter`/`drop` accept check against mirrored [`DragAcceptMask`].
pub fn data_transfer_matches_accept(
    accept: DragAcceptMask,
    is_internal: bool,
    has_files: bool,
    dt_types: &[&str],
) -> bool {
    if accept.is_empty() {
        return false;
    }
    if is_internal && accept.contains(DragAcceptMask::INTERNAL) {
        return true;
    }
    if has_files && accept.contains(DragAcceptMask::FILES) {
        return true;
    }
    for &ty in dt_types {
        if ty.eq_ignore_ascii_case("Files") {
            if accept.contains(DragAcceptMask::FILES) {
                return true;
            }
        } else if ty.eq_ignore_ascii_case("text/plain") {
            if accept.contains(DragAcceptMask::TEXT) {
                return true;
            }
        } else if ty.eq_ignore_ascii_case("text/uri-list") {
            if accept.contains(DragAcceptMask::URI_LIST) {
                return true;
            }
        } else if ty.eq_ignore_ascii_case(NVE_INTERNAL_DRAG_MIME) {
            if accept.contains(DragAcceptMask::INTERNAL) {
                return true;
            }
        } else if !ty.is_empty() && accept.contains(DragAcceptMask::CUSTOM) {
            return true;
        }
    }
    false
}

/// Computes `(exited_bottom_up, entered_top_down)` between previous and next drop-zone chains.
/// Crossing into a child element inside the same drop zone leaves both slices empty (0 flicker).
pub fn diff_drag_enter_leave(prev: &[NodeId], next: &[NodeId]) -> (Vec<NodeId>, Vec<NodeId>) {
    let mut exited = Vec::new();
    for &id in prev {
        if !next.contains(&id) {
            exited.push(id);
        }
    }
    let mut entered = Vec::new();
    for &id in next.iter().rev() {
        if !prev.contains(&id) {
            entered.push(id);
        }
    }
    (exited, entered)
}

/// Parses an RFC 2483 `text/uri-list` payload, skipping `#` comments and blank lines, capped at `max`.
pub fn parse_uri_list(raw: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if out.len() >= max {
            break;
        }
        out.push(trimmed.to_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_node_meta_bit_packing_roundtrips_all_combinations() {
        for draggable in [false, true] {
            for accept in [
                DragAcceptMask::EMPTY,
                DragAcceptMask::INTERNAL,
                DragAcceptMask::FILES,
                DragAcceptMask::FILES | DragAcceptMask::TEXT | DragAcceptMask::URI_LIST,
                DragAcceptMask::ALL,
            ] {
                for effect in [
                    DropEffect::None,
                    DropEffect::Copy,
                    DropEffect::Move,
                    DropEffect::Link,
                ] {
                    let meta = DragNodeMeta::from_parts(draggable, accept, effect);
                    assert_eq!(meta.is_draggable(), draggable);
                    assert_eq!(meta.accept(), accept);
                    assert_eq!(meta.drop_effect(), effect);
                    assert_eq!(meta.is_drop_target(), !accept.is_empty());
                }
            }
        }
    }

    #[test]
    fn dropped_file_lru_enforces_256_cap_and_promotes_recently_read_handles() {
        let mut lru = DroppedFileLru::new();
        let mut first = 0;
        for i in 0..MAX_DROPPED_FILES {
            let id = lru.insert(i);
            if i == 0 {
                first = id;
            }
        }
        assert_eq!(lru.len(), MAX_DROPPED_FILES);
        // Touch `first` so entry #2 (index 1) becomes LRU.
        assert_eq!(lru.get(first), Some(&0));
        let newest = lru.insert(999);
        assert_eq!(lru.len(), MAX_DROPPED_FILES);
        assert_eq!(lru.peek(first), Some(&0));
        assert_eq!(lru.peek(first + 1), None);
        assert_eq!(lru.peek(newest), Some(&999));
    }

    #[test]
    fn accept_matching_and_non_flickering_diff_work_across_nested_children() {
        assert!(data_transfer_matches_accept(
            DragAcceptMask::FILES,
            false,
            false,
            &["Files"]
        ));
        assert!(data_transfer_matches_accept(
            DragAcceptMask::FILES,
            false,
            true,
            &[]
        ));
        assert!(!data_transfer_matches_accept(
            DragAcceptMask::INTERNAL,
            false,
            true,
            &["Files"]
        ));
        assert!(data_transfer_matches_accept(
            DragAcceptMask::INTERNAL,
            true,
            false,
            &[]
        ));
        assert!(data_transfer_matches_accept(
            DragAcceptMask::CUSTOM,
            false,
            false,
            &["application/x-custom"]
        ));
        assert!(data_transfer_matches_accept(
            DragAcceptMask::URI_LIST,
            false,
            false,
            &["text/uri-list"]
        ));

        let zone = NodeId::from_raw_or_null(10);
        let outer = NodeId::from_raw_or_null(5);
        // Hovering into a child text inside the same drop zone produces identical zone chain.
        let (exited, entered) = diff_drag_enter_leave(&[zone, outer], &[zone, outer]);
        assert!(exited.is_empty() && entered.is_empty());

        // Moving out of inner zone to outer zone only exits `zone`.
        let (exited, entered) = diff_drag_enter_leave(&[zone, outer], &[outer]);
        assert_eq!(exited, vec![zone]);
        assert!(entered.is_empty());

        // URI list parser skips comments and blanks.
        let uris = parse_uri_list("# comment\r\nhttps://example.com/a\n\nfile:///tmp/b\n", 8);
        assert_eq!(uris, vec!["https://example.com/a", "file:///tmp/b"]);
    }
}
