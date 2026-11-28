//! Cross-platform Web drag-and-drop state, accept-mask matching, bounded LRU dropped-file
//! handle registry (`max 256`), and non-flickering ancestor enter/leave diffing.

use std::collections::VecDeque;

use nve_abi::{DragDropEvent, DragPayload, NodeId, MAX_DRAG_FILES};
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

/// Canonical W3C `DataTransfer.effectAllowed` keyword for internal drags.
///
/// Emits `"all"` (matching `allowed_effects: 0x07` in `DragEventMeta`) so internal `<Draggable>`
/// sources (default `Move`) can drop cleanly onto `<DropZone>` targets (default `Copy`) without
/// browsers rejecting the gesture on `effectAllowed`/`dropEffect` mismatch.
#[inline]
pub const fn effect_allowed_web_str(_effect: DropEffect) -> &'static str {
    "all"
}

/// Aligns a drop zone's preferred `requested` [`DropEffect`] against the browser's active
/// `DataTransfer.effectAllowed` keyword so `dt.dropEffect` is always permitted by the source.
///
/// On synthetic (untrusted) `new DataTransfer()` events, Chromium/WebKit lock `effectAllowed` to
/// `"none"` and ignore writes to it; when `is_trusted == false` and `effect_allowed == "none"`,
/// fall back to `requested` while still honoring `"none"` on real trusted browser drags and
/// constraining any explicit `"copy"`/`"move"`/`"link"` combinations in both modes.
pub fn resolve_allowed_drop_effect(
    requested: DropEffect,
    effect_allowed: &str,
    is_trusted: bool,
) -> DropEffect {
    let want = match requested {
        DropEffect::None => DropEffect::Copy,
        other => other,
    };
    let s = effect_allowed.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("all") || s.eq_ignore_ascii_case("uninitialized") {
        return want;
    }
    if s.eq_ignore_ascii_case("none") {
        return if is_trusted { DropEffect::None } else { want };
    }
    let allow_copy = s.eq_ignore_ascii_case("copy")
        || s.eq_ignore_ascii_case("copyMove")
        || s.eq_ignore_ascii_case("copyLink");
    let allow_move = s.eq_ignore_ascii_case("move")
        || s.eq_ignore_ascii_case("copyMove")
        || s.eq_ignore_ascii_case("linkMove");
    let allow_link = s.eq_ignore_ascii_case("link")
        || s.eq_ignore_ascii_case("copyLink")
        || s.eq_ignore_ascii_case("linkMove");
    match want {
        DropEffect::Copy if allow_copy => DropEffect::Copy,
        DropEffect::Move if allow_move => DropEffect::Move,
        DropEffect::Link if allow_link => DropEffect::Link,
        _ if allow_copy => DropEffect::Copy,
        _ if allow_move => DropEffect::Move,
        _ if allow_link => DropEffect::Link,
        _ => DropEffect::None,
    }
}

/// Builds a canonical [`DragPayload`] from an internal draggable node's `(mime, data)` pair,
/// matching `skia-shell` (`text/uri-list` -> `uris` + `text`, `text/*` -> `text`, custom MIME ->
/// `custom` bytes) uniformly across `DragStart`, `DragEnter`, and `Drop`.
pub fn build_internal_drag_payload(mime: &str, data: &str) -> DragPayload {
    let effective_mime = if mime.is_empty() { "text/plain" } else { mime };
    let is_uri_list = effective_mime.eq_ignore_ascii_case("text/uri-list");
    let is_text =
        effective_mime.len() >= 5 && effective_mime.as_bytes()[..5].eq_ignore_ascii_case(b"text/");
    let uris = if is_uri_list && !data.is_empty() {
        parse_uri_list(data, MAX_DRAG_FILES)
    } else {
        Vec::new()
    };
    let text = if is_text && !data.is_empty() {
        Some(data.to_owned())
    } else {
        None
    };
    let custom = if !is_text && !data.is_empty() {
        data.as_bytes().to_vec()
    } else {
        Vec::new()
    };
    DragPayload {
        mime: effective_mime.to_owned(),
        text,
        uris,
        custom,
        files: Vec::new(),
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

/// Returns `true` iff any drop zone (`accept != EMPTY`) exists on the surface.
/// Enforces `[INV:drag-drop-zero-idle-listeners]`.
#[inline]
pub fn want_drop_target_listeners(st: &WebEventState) -> bool {
    st.drop_target_count > 0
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

    #[test]
    fn effect_allowed_internal_payload_and_lazy_listener_gates() {
        assert_eq!(effect_allowed_web_str(DropEffect::Move), "all");
        assert_eq!(effect_allowed_web_str(DropEffect::Copy), "all");
        assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "all", true), DropEffect::Copy);
        assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "move", true), DropEffect::Move);
        assert_eq!(resolve_allowed_drop_effect(DropEffect::Move, "copyLink", true), DropEffect::Copy);
        assert_eq!(resolve_allowed_drop_effect(DropEffect::Link, "copyLink", true), DropEffect::Link);
        assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "none", true), DropEffect::None);
        assert_eq!(resolve_allowed_drop_effect(DropEffect::Copy, "none", false), DropEffect::Copy);

        let custom = build_internal_drag_payload("application/x-nve-ks-item", "Alpha");
        assert_eq!(custom.mime, "application/x-nve-ks-item");
        assert_eq!(custom.text, None);
        assert_eq!(custom.custom, b"Alpha");

        let plain = build_internal_drag_payload("", "hello");
        assert_eq!(plain.mime, "text/plain");
        assert_eq!(plain.text.as_deref(), Some("hello"));
        assert!(plain.custom.is_empty());

        let uris = build_internal_drag_payload("text/uri-list", "# c\nhttps://a.test\n");
        assert_eq!(uris.uris, vec!["https://a.test"]);
        assert_eq!(uris.text.as_deref(), Some("# c\nhttps://a.test\n"));

        // `draggable=false` leaves `want_drag_source_listeners == false`, and `accept=EMPTY`
        // (even with a Drop listener) leaves `want_drop_target_listeners == false`.
        let mut store = nve_store::NodeStore::new();
        let mut cs = nve_store::ChangeSet::default();
        let mut st = WebEventState::new();
        let (n_off, n_empty, n_disabled) = {
            let mut tx = store.tx();
            let a = tx.create();
            tx.edit::<DragDrop>(a).draggable(false);
            let b = tx.create();
            tx.edit::<DragDrop>(b)
                .accept(DragAcceptMask::EMPTY)
                .listen(DragDropEvent::Drop);
            let c = tx.create();
            tx.edit::<DragDrop>(c).draggable(true);
            tx.edit::<nve_tables::tables::Interaction>(c).disabled(true);
            tx.set_children(NodeId::ROOT, &[a, b, c]);
            tx.commit_into(&mut cs);
            (a, b, c)
        };
        st.sync(&store, &cs, |_, _, _| {});
        assert!(!want_drop_target_listeners(&st));
        assert!(!st.drag_meta(n_off).is_draggable());
        assert!(!st.drag_meta(n_empty).is_drop_target());
        assert!(st.is_disabled(n_disabled));

        // SSR omits `draggable="true"` when `Interaction::disabled == true`.
        let html = crate::table_system::WebStoreRenderer::new().render_ssr(&store, NodeId::ROOT);
        assert!(
            !html.contains("draggable=\"true\""),
            "disabled draggable must not emit draggable=\"true\" in SSR: {html}"
        );
    }
}
