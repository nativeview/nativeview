//! External OS file drag-and-drop (`winit 0.30` `HoveredFile`/`HoveredFileCancelled`/
//! `DroppedFile` multi-file coalescing + macOS `[NSEvent mouseLocation]` coordinate lookup).

use std::path::{Path, PathBuf};

use nve_abi::{
    DragDropEvent, DragEventMeta, DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload,
    DragSourceKind, EventFlags, NodeId, TimestampUs, MAX_DRAG_FILES,
};
use nve_store::NodeStore;
use nve_tables::tables::{DragAcceptMask, DragDrop, DropEffect};

use super::{
    drag_flags, drag_node_accepts, find_drag_listener_ancestor, has_drag_listener,
    resolve_drop_target, DragPhase,
};
use nve_engine::focus_query::is_subtree_disabled;
use crate::window::session::{now_us, DesktopSession};
use crate::window::{DesktopApp, DesktopHostError};

/// Infers a standard MIME type from a file extension for OS file drops.
pub(super) fn infer_mime_from_path(path: &Path) -> &'static str {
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

fn find_first_files_drop_zone(store: &NodeStore) -> Option<(NodeId, DropEffect)> {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if !store.is_live(id) || is_subtree_disabled(store, id) {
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

fn build_os_files_payload(paths: &[PathBuf]) -> (DragPayload, Vec<u8>) {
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
        let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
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

/// Queries live macOS cursor coordinates relative to `window`'s content view via
/// `[NSEvent mouseLocation]`, compensating for `winit` omitting `CursorMoved` during OS file drags.
#[cfg(target_os = "macos")]
pub(crate) fn query_macos_cursor_logical(
    window: &winit::window::Window,
    viewport_h: f32,
) -> Option<(f32, f32)> {
    use crate::window::surface::macos_objc::{
        cls, msg_id0, objc_msgSend, sel, with_autorelease_pool, Id, Sel,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NsPoint {
        x: f64,
        y: f64,
    }

    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let ns_view: Id = appkit.ns_view.as_ptr();
    if ns_view.is_null() {
        return None;
    }

    with_autorelease_pool(|| {
        // SAFETY: `ns_view` is a live AppKit `NSView` obtained from `winit` on the main thread;
        // every selector matches its exact Objective-C method signature (`NSPoint` / `BOOL`).
        unsafe {
        let ns_event = cls(b"NSEvent\0");
        if ns_event.is_null() {
            return None;
        }
        let mouse_loc_fn: unsafe extern "C" fn(Id, Sel) -> NsPoint =
            std::mem::transmute(objc_msgSend as *const ());
        let screen_pt = mouse_loc_fn(ns_event, sel(b"mouseLocation\0"));
        let ns_win = msg_id0(ns_view, sel(b"window\0"));
        if ns_win.is_null() {
            return None;
        }
        let conv_screen_fn: unsafe extern "C" fn(Id, Sel, NsPoint) -> NsPoint =
            std::mem::transmute(objc_msgSend as *const ());
        let win_pt = conv_screen_fn(ns_win, sel(b"convertPointFromScreen:\0"), screen_pt);
        let conv_view_fn: unsafe extern "C" fn(Id, Sel, NsPoint, Id) -> NsPoint =
            std::mem::transmute(objc_msgSend as *const ());
        let view_pt = conv_view_fn(
            ns_view,
            sel(b"convertPoint:fromView:\0"),
            win_pt,
            std::ptr::null_mut(),
        );
        let flipped_fn: unsafe extern "C" fn(Id, Sel) -> i8 =
            std::mem::transmute(objc_msgSend as *const ());
        let is_flipped = flipped_fn(ns_view, sel(b"isFlipped\0")) != 0;
        let x = view_pt.x as f32;
        let y = if is_flipped { view_pt.y as f32 } else { viewport_h - view_pt.y as f32 };
        (x.is_finite() && y.is_finite()).then_some((x, y))
        }
    })
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn query_macos_cursor_logical(
    _window: &winit::window::Window,
    _viewport_h: f32,
) -> Option<(f32, f32)> {
    None
}

impl<A: DesktopApp> DesktopSession<A> {
    pub(crate) fn has_pending_os_file_events(&self) -> bool {
        self.drag.has_pending_os_files()
    }

    /// Queues one OS `HoveredFile` path for turn-end multi-file coalescing.
    pub fn queue_hovered_file(&mut self, path: PathBuf) {
        if self.drag.pending_hovered_files.len() < MAX_DRAG_FILES {
            self.drag.pending_hovered_files.push(path);
        }
    }

    /// Queues one OS `DroppedFile` path for turn-end multi-file coalescing.
    pub fn queue_dropped_file(&mut self, path: PathBuf) {
        if self.drag.pending_dropped_files.len() < MAX_DRAG_FILES {
            self.drag.pending_dropped_files.push(path);
        }
    }

    /// Handles `WindowEvent::HoveredFileCancelled`.
    pub fn handle_hovered_file_cancelled(&mut self) -> Result<bool, DesktopHostError> {
        self.cancel_active_drag()
    }

    /// Flushes queued `HoveredFile` and `DroppedFile` paths as coalesced `DragEnter`/`DragOver`
    /// and/or `Drop` events.
    pub fn flush_pending_os_file_events(
        &mut self,
        cursor_override: Option<(f32, f32)>,
    ) -> Result<bool, DesktopHostError> {
        if !self.drag.has_pending_os_files() {
            return Ok(false);
        }
        if let Some(pos) = cursor_override {
            self.cursor_logical = pos;
        }
        let (x, y) = self.cursor_logical;
        let ts = TimestampUs(now_us());
        let mut events = std::mem::take(&mut self.drag.events_scratch);
        events.clear();
        let mut visual_changed = false;

        let hovered_paths = std::mem::take(&mut self.drag.pending_hovered_files);
        if !hovered_paths.is_empty() {
            let (payload, payload_bytes) = build_os_files_payload(&hovered_paths);
            let hit = self.replica.backend().hit_test_drop_zone(self.replica.store(), x, y);
            let (mut target, mut effect) =
                resolve_drop_target(self.replica.store(), hit, DragSourceKind::ExternalOs, &payload);
            if target.is_none()
                && cursor_override.is_none()
                && self.cursor_logical == (0.0, 0.0)
                && let Some((fb_id, fb_eff)) = find_first_files_drop_zone(self.replica.store())
            {
                target = Some(fb_id);
                effect = fb_eff;
            }
            let (session_id, prev_target) = match self.drag.phase {
                DragPhase::ActiveExternal { session_id, active_target, .. } => (session_id, active_target),
                _ => (self.drag.alloc_session_id(), None),
            };
            let item_count = payload.files.len() as u32;
            if prev_target != target {
                let (store, backend) = self.replica.store_and_backend_mut();
                if backend.set_drag_over(store, target) {
                    visual_changed = true;
                }
                if let Some(old_id) = prev_target
                    && has_drag_listener(self.replica.store(), old_id, DragDropEvent::DragLeave)
                {
                    let leave_meta = DragEventMeta {
                        session_id,
                        source_kind: DragSourceKind::ExternalOs,
                        drop_effect: DropEffect::None.as_u8(),
                        allowed_effects: DropEffect::Copy.as_u8(),
                        outcome_flags: DragOutcomeFlags::EMPTY,
                        source_node: NodeId::NULL,
                        item_count,
                    };
                    events.push_drag_leave(self.surface_id, old_id, ts, x, y, leave_meta, drag_flags(self.modifiers, EventFlags::NO_BUBBLE));
                }
                if let Some(new_id) = target
                    && has_drag_listener(self.replica.store(), new_id, DragDropEvent::DragEnter)
                {
                    let enter_meta = DragEventMeta {
                        session_id,
                        source_kind: DragSourceKind::ExternalOs,
                        drop_effect: effect.as_u8(),
                        allowed_effects: DropEffect::Copy.as_u8(),
                        outcome_flags: DragOutcomeFlags::EMPTY,
                        source_node: NodeId::NULL,
                        item_count,
                    };
                    events.push_drag_enter(self.surface_id, new_id, ts, x, y, enter_meta, drag_flags(self.modifiers, EventFlags::NO_BUBBLE), &payload_bytes);
                }
            }
            if let Some(over_id) = target
                && has_drag_listener(self.replica.store(), over_id, DragDropEvent::DragOver)
            {
                let over_meta = DragEventMeta {
                    session_id,
                    source_kind: DragSourceKind::ExternalOs,
                    drop_effect: effect.as_u8(),
                    allowed_effects: DropEffect::Copy.as_u8(),
                    outcome_flags: DragOutcomeFlags::EMPTY,
                    source_node: NodeId::NULL,
                    item_count,
                };
                events.push_drag_over(self.surface_id, over_id, ts, x, y, over_meta, drag_flags(self.modifiers, EventFlags::EMPTY));
            }
            self.drag.phase = DragPhase::ActiveExternal {
                session_id,
                payload,
                active_target: target,
                active_effect: effect,
            };
        }

        let dropped_paths = std::mem::take(&mut self.drag.pending_dropped_files);
        if !dropped_paths.is_empty() {
            let (payload, payload_bytes) = build_os_files_payload(&dropped_paths);
            let prev = std::mem::replace(&mut self.drag.phase, DragPhase::Idle);
            let (session_id, prev_target, prev_effect) = match prev {
                DragPhase::ActiveExternal { session_id, active_target, active_effect, .. } => {
                    (session_id, active_target, active_effect)
                }
                _ => (self.drag.alloc_session_id(), None, DropEffect::Copy),
            };
            let hit = self.replica.backend().hit_test_drop_zone(self.replica.store(), x, y);
            let (mut target, mut effect) =
                resolve_drop_target(self.replica.store(), hit, DragSourceKind::ExternalOs, &payload);
            if target.is_none() && cursor_override.is_none() {
                if let Some(prev_id) = prev_target
                    && let Some(acc_eff) =
                        drag_node_accepts(self.replica.store(), prev_id, DragSourceKind::ExternalOs, &payload)
                {
                    target = Some(prev_id);
                    effect = if prev_effect == DropEffect::None { acc_eff } else { prev_effect };
                } else if self.cursor_logical == (0.0, 0.0)
                    && let Some((fb_id, fb_eff)) = find_first_files_drop_zone(self.replica.store())
                {
                    target = Some(fb_id);
                    effect = fb_eff;
                }
            }
            {
                let (store, backend) = self.replica.store_and_backend_mut();
                if backend.set_drag_over(store, None) {
                    visual_changed = true;
                }
            }
            if let Some(old_id) = prev_target
                && target != Some(old_id)
                && self.replica.store().is_live(old_id)
                && has_drag_listener(self.replica.store(), old_id, DragDropEvent::DragLeave)
            {
                let leave_meta = DragEventMeta {
                    session_id,
                    source_kind: DragSourceKind::ExternalOs,
                    drop_effect: DropEffect::None.as_u8(),
                    allowed_effects: DropEffect::Copy.as_u8(),
                    outcome_flags: DragOutcomeFlags::EMPTY,
                    source_node: NodeId::NULL,
                    item_count: payload.files.len() as u32,
                };
                events.push_drag_leave(
                    self.surface_id,
                    old_id,
                    ts,
                    x,
                    y,
                    leave_meta,
                    drag_flags(self.modifiers, EventFlags::NO_BUBBLE),
                );
            }
            if let Some(target_id) = target
                && let Some(drop_node) = find_drag_listener_ancestor(self.replica.store(), target_id, DragDropEvent::Drop)
            {
                let drop_meta = DragEventMeta {
                    session_id,
                    source_kind: DragSourceKind::ExternalOs,
                    drop_effect: effect.as_u8(),
                    allowed_effects: DropEffect::Copy.as_u8(),
                    outcome_flags: DragOutcomeFlags::DROPPED,
                    source_node: NodeId::NULL,
                    item_count: payload.files.len() as u32,
                };
                events.push_drop(self.surface_id, drop_node, ts, x, y, drop_meta, drag_flags(self.modifiers, EventFlags::EMPTY), &payload_bytes);
            }
        }

        let res = self.finalize_input_turn(&mut events, visual_changed);
        self.drag.events_scratch = events;
        res
    }
}
