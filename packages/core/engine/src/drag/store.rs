//! Platform-agnostic `NodeStore`-backed drag-and-drop targeting, listener lookup, ghost label
//! inference, and OS file drop payload construction shared across desktop/native hosts.

use std::path::{Path, PathBuf};

use nativeview_abi::{
    DragDropEvent, DragFileEntry, DragFileHandle, DragPayload, DragSourceKind, NodeId,
    MAX_DRAG_FILES,
};
use nativeview_store::{NodeStore, MAX_TREE_DEPTH};
use nativeview_tables::tables::{DragAcceptMask, DragDrop, DropEffect, TextContent};

use crate::focus_query::is_subtree_disabled;

/// Returns `true` when `id` registers a `DragDrop` listener for `ev`.
#[inline]
pub fn has_drag_listener(store: &NodeStore, id: NodeId, ev: DragDropEvent) -> bool {
    store
        .try_row::<DragDrop>(id)
        .is_some_and(|d| d.listeners().contains(ev))
}

/// Walks up from `start` (bounded by [`MAX_TREE_DEPTH`]) and returns the first connected ancestor
/// (including `start`) listening for `ev`.
pub fn find_drag_listener_ancestor(
    store: &NodeStore,
    start: NodeId,
    ev: DragDropEvent,
) -> Option<NodeId> {
    let mut cur = start;
    for _ in 0..MAX_TREE_DEPTH {
        if store.is_connected(cur) && has_drag_listener(store, cur, ev) {
            return Some(cur);
        }
        let parent = store.parent(cur)?;
        if parent == cur {
            break;
        }
        cur = parent;
    }
    None
}

/// Returns the resolved [`DropEffect`] if `target` is connected, enabled, and accepts `payload`
/// from `source_kind` according to its `DragDrop::accept` mask.
pub fn drag_node_accepts(
    store: &NodeStore,
    target: NodeId,
    source_kind: DragSourceKind,
    payload: &DragPayload,
) -> Option<DropEffect> {
    if !store.is_connected(target) || is_subtree_disabled(store, target) {
        return None;
    }
    let row = store.try_row::<DragDrop>(target)?;
    let accept = row.accept();
    if accept.is_empty() {
        return None;
    }
    let ok = match source_kind {
        DragSourceKind::Internal => {
            accept.contains(DragAcceptMask::INTERNAL)
                || (accept.contains(DragAcceptMask::TEXT) && payload.text.is_some())
                || (accept.contains(DragAcceptMask::URI_LIST) && !payload.uris.is_empty())
                || (accept.contains(DragAcceptMask::CUSTOM) && !payload.custom.is_empty())
        }
        DragSourceKind::ExternalOs => {
            (accept.contains(DragAcceptMask::FILES) && !payload.files.is_empty())
                || (accept.contains(DragAcceptMask::URI_LIST) && !payload.uris.is_empty())
                || (accept.contains(DragAcceptMask::TEXT) && payload.text.is_some())
        }
    };
    if !ok {
        return None;
    }
    Some(match row.drop_effect() {
        DropEffect::None => DropEffect::Copy,
        other => other,
    })
}

/// Walks up from `hit` (bounded by [`MAX_TREE_DEPTH`]) to find the nearest drop target accepting
/// `payload` from `source_kind`.
pub fn resolve_drop_target(
    store: &NodeStore,
    hit: Option<NodeId>,
    source_kind: DragSourceKind,
    payload: &DragPayload,
) -> (Option<NodeId>, DropEffect) {
    let Some(mut cur) = hit else {
        return (None, DropEffect::None);
    };
    for _ in 0..MAX_TREE_DEPTH {
        if let Some(effect) = drag_node_accepts(store, cur, source_kind, payload) {
            return (Some(cur), effect);
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    (None, DropEffect::None)
}

/// Infers a short (`<= 28` char) drag ghost pill label from `source`'s subtree text content or
/// `drag_data`, falling back to `"Dragging"`.
pub fn infer_ghost_label(store: &NodeStore, source: NodeId, drag_data: &str) -> String {
    let mut stack = vec![source];
    while let Some(id) = stack.pop() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            let s = t.text().trim();
            if !s.is_empty() {
                return s.chars().take(28).collect();
            }
        }
        for &cid in store.children(id).iter().rev() {
            stack.push(cid);
        }
    }
    let trimmed = drag_data.trim();
    if !trimmed.is_empty() {
        trimmed.chars().take(28).collect()
    } else {
        "Dragging".to_owned()
    }
}

/// Infers a standard MIME type from a file extension for OS file drops.
pub fn infer_mime_from_path(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return "application/octet-stream";
    };
    let bytes = ext.as_bytes();
    if bytes.is_empty() || bytes.len() > 16 {
        return "application/octet-stream";
    }
    let mut lower = [0u8; 16];
    for (dst, &src) in lower.iter_mut().zip(bytes) {
        *dst = src.to_ascii_lowercase();
    }
    match &lower[..bytes.len()] {
        b"txt" | b"log" => "text/plain",
        b"md" | b"markdown" => "text/markdown",
        b"csv" => "text/csv",
        b"html" | b"htm" => "text/html",
        b"css" => "text/css",
        b"js" | b"mjs" => "text/javascript",
        b"ts" | b"tsx" => "text/typescript",
        b"json" => "application/json",
        b"xml" => "application/xml",
        b"rs" => "text/x-rust",
        b"png" => "image/png",
        b"jpg" | b"jpeg" => "image/jpeg",
        b"gif" => "image/gif",
        b"webp" => "image/webp",
        b"svg" => "image/svg+xml",
        b"pdf" => "application/pdf",
        b"zip" => "application/zip",
        b"mp3" => "audio/mpeg",
        b"wav" => "audio/wav",
        b"mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// Finds the first connected, enabled node in document order that accepts OS file drops
/// (`DragAcceptMask::FILES`).
pub fn find_first_files_drop_zone(store: &NodeStore) -> Option<(NodeId, DropEffect)> {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if !store.is_connected(id) || is_subtree_disabled(store, id) {
            continue;
        }
        if let Some(row) = store.try_row::<DragDrop>(id)
            && row.accept().contains(DragAcceptMask::FILES)
        {
            let eff = match row.drop_effect() {
                DropEffect::None => DropEffect::Copy,
                other => other,
            };
            return Some((id, eff));
        }
        for &cid in store.children(id).iter().rev() {
            stack.push(cid);
        }
    }
    None
}

/// Builds a bounded `DragPayload` + wire bytes for a batch of OS file paths (`<= MAX_DRAG_FILES`).
pub fn build_os_files_payload(paths: &[PathBuf]) -> (DragPayload, Vec<u8>) {
    let cap = paths.len().min(MAX_DRAG_FILES);
    let mut files = Vec::with_capacity(cap);
    let mut uris = Vec::with_capacity(cap);
    for path in paths.iter().take(cap) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        let path_str = path.to_string_lossy().into_owned();
        #[cfg(not(target_arch = "wasm32"))]
        let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        #[cfg(target_arch = "wasm32")]
        let size_bytes = 0u64;
        let mime = infer_mime_from_path(path).to_owned();
        uris.push(format!("file://{path_str}"));
        files.push(DragFileEntry {
            handle_id: DragFileHandle::NONE,
            name,
            path: Some(path_str),
            mime,
            size_bytes,
        });
    }
    let payload = DragPayload {
        mime: "text/uri-list".to_owned(),
        text: None,
        uris,
        custom: Vec::new(),
        files,
    };
    let bytes = payload.encode_to_vec_bounded().unwrap_or_default();
    (payload, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::EventSet;
    use nativeview_tables::tables::Interaction;

    #[test]
    fn infer_mime_handles_case_unknown_and_long_extensions() {
        assert_eq!(infer_mime_from_path(Path::new("photo.PNG")), "image/png");
        assert_eq!(infer_mime_from_path(Path::new("notes.md")), "text/markdown");
        assert_eq!(infer_mime_from_path(Path::new("archive.zip")), "application/zip");
        assert_eq!(infer_mime_from_path(Path::new("no_extension")), "application/octet-stream");
        assert_eq!(
            infer_mime_from_path(Path::new("file.very_long_unknown_ext")),
            "application/octet-stream"
        );
    }

    #[test]
    fn resolve_drop_target_respects_accept_mask_disabled_and_ancestors() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let zone = tx.create();
        let child = tx.create();
        let disabled_zone = tx.create();
        tx.append_child(NodeId::ROOT, zone);
        tx.append_child(zone, child);
        tx.append_child(NodeId::ROOT, disabled_zone);
        tx.set(zone, DragDrop::ACCEPT, DragAcceptMask::INTERNAL | DragAcceptMask::FILES);
        tx.set(zone, DragDrop::DROP_EFFECT, DropEffect::Move);
        tx.set(
            zone,
            DragDrop::LISTENERS,
            EventSet::from_raw(1u32 << (DragDropEvent::Drop as u32)),
        );
        tx.set(disabled_zone, DragDrop::ACCEPT, DragAcceptMask::FILES);
        tx.set(disabled_zone, Interaction::DISABLED, true);
        tx.set_str(child, TextContent::TEXT, "  Drag Me  ");
        tx.commit_into(&mut nativeview_store::ChangeSet::default());

        let internal = DragPayload {
            mime: "text/plain".into(),
            text: Some("hi".into()),
            ..Default::default()
        };
        assert_eq!(
            resolve_drop_target(&store, Some(child), DragSourceKind::Internal, &internal),
            (Some(zone), DropEffect::Move)
        );
        assert_eq!(
            find_drag_listener_ancestor(&store, child, DragDropEvent::Drop),
            Some(zone)
        );
        assert_eq!(infer_ghost_label(&store, zone, "fallback"), "Drag Me");
        assert_eq!(find_first_files_drop_zone(&store), Some((zone, DropEffect::Move)));

        let (os_payload, bytes) = build_os_files_payload(&[PathBuf::from("/tmp/example.json")]);
        assert!(!bytes.is_empty());
        assert_eq!(os_payload.files.len(), 1);
        assert_eq!(os_payload.files[0].mime, "application/json");
        assert_eq!(
            drag_node_accepts(&store, disabled_zone, DragSourceKind::ExternalOs, &os_payload),
            None
        );
    }
}
