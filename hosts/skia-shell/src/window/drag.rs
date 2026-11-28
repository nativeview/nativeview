//! Internal drag-and-drop (`DragStart`..=`Drop`, 4px slop, `:active` cancellation, ghost pill
//! overlay, `Escape`/blur abort) and shared [`DragSession`] state for [`DesktopSession`].
//! External OS file drop handling lives in [`super::drag_os`].

use std::path::PathBuf;

use nve_abi::{
    ColorRgba, DragDropEvent, DragEventMeta, DragOutcomeFlags, DragPayload, DragSessionId,
    DragSourceKind, EventBatchBuf, EventFlags, NodeId, TimestampUs,
};
use nve_backend_skia::{CursorKind, InspectorOverlayList, InspectorRect};
use nve_engine::LayoutRect;
use nve_store::NodeStore;
use nve_tables::tables::{DragAcceptMask, DragDrop, DropEffect, TextContent};
use winit::keyboard::ModifiersState;

use super::pointer_helpers::is_subtree_disabled;
use super::session::{now_us, DesktopSession};
use super::{DesktopApp, DesktopHostError};

/// Squared logical-pixel drag activation slop threshold (`4.0 px` Euclidean distance).
const DRAG_SLOP_SQ: f32 = 16.0;

#[derive(Debug, Clone)]
pub(super) enum DragPhase {
    Idle,
    Pending {
        source: NodeId,
        start_xy: (f32, f32),
    },
    ActiveInternal {
        session_id: DragSessionId,
        source: NodeId,
        payload: DragPayload,
        payload_bytes: Vec<u8>,
        allowed_effects: u8,
        active_target: Option<NodeId>,
        active_effect: DropEffect,
        ghost_label: String,
    },
    ActiveExternal {
        session_id: DragSessionId,
        payload: DragPayload,
        active_target: Option<NodeId>,
        active_effect: DropEffect,
    },
}

/// Per-session drag-and-drop state machine owned by [`DesktopSession`].
pub(super) struct DragSession {
    pub(super) phase: DragPhase,
    next_session_id: u32,
    pub(super) pending_hovered_files: Vec<PathBuf>,
    pub(super) pending_dropped_files: Vec<PathBuf>,
    ghost_overlay: InspectorOverlayList,
}

impl Default for DragSession {
    fn default() -> Self {
        Self {
            phase: DragPhase::Idle,
            next_session_id: 0,
            pending_hovered_files: Vec::new(),
            pending_dropped_files: Vec::new(),
            ghost_overlay: InspectorOverlayList::default(),
        }
    }
}

impl DragSession {
    pub(super) fn alloc_session_id(&mut self) -> DragSessionId {
        self.next_session_id = self.next_session_id.wrapping_add(1).max(1);
        DragSessionId(self.next_session_id)
    }

    pub(super) fn is_active(&self) -> bool {
        matches!(
            self.phase,
            DragPhase::ActiveInternal { .. } | DragPhase::ActiveExternal { .. }
        )
    }

    pub(super) fn has_pending_os_files(&self) -> bool {
        !self.pending_hovered_files.is_empty() || !self.pending_dropped_files.is_empty()
    }

    pub(super) fn active_cursor(&self) -> Option<CursorKind> {
        let (target, effect) = match &self.phase {
            DragPhase::ActiveInternal { active_target, active_effect, .. }
            | DragPhase::ActiveExternal { active_target, active_effect, .. } => {
                (*active_target, *active_effect)
            }
            DragPhase::Idle | DragPhase::Pending { .. } => return None,
        };
        if target.is_none() {
            return Some(CursorKind::NotAllowed);
        }
        Some(match effect {
            DropEffect::Copy => CursorKind::Copy,
            DropEffect::Move => CursorKind::Move,
            DropEffect::Link => CursorKind::Alias,
            DropEffect::None => CursorKind::NotAllowed,
        })
    }

    pub(super) fn ghost_overlay(&self) -> Option<&InspectorOverlayList> {
        (!self.ghost_overlay.is_empty()).then_some(&self.ghost_overlay)
    }

    fn update_ghost(&mut self, x: f32, y: f32, label: &str, accepted: bool) {
        self.ghost_overlay.clear();
        let bg = if accepted {
            ColorRgba::rgba(15, 23, 42, 224)
        } else {
            ColorRgba::rgba(30, 41, 59, 212)
        };
        let border = if accepted {
            ColorRgba::rgba(56, 189, 248, 240)
        } else {
            ColorRgba::rgba(148, 163, 184, 210)
        };
        let gx = x + 14.0;
        let gy = y + 14.0;
        self.ghost_overlay.push_rect(InspectorRect {
            rect: LayoutRect {
                x: gx - 2.0,
                y: gy - 2.0,
                width: 14.0,
                height: 14.0,
            },
            fill: ColorRgba::rgba(56, 189, 248, if accepted { 190 } else { 90 }),
            stroke: border,
            stroke_width: 1.5,
            radius: 4.0,
        });
        let shown = if label.is_empty() { "Dragging" } else { label };
        self.ghost_overlay.push_label_fmt(
            gx + 14.0,
            gy - 4.0,
            bg,
            border,
            ColorRgba::rgba(248, 250, 252, 255),
            12.0,
            false,
            format_args!("{shown}"),
        );
    }

    pub(super) fn clear_ghost(&mut self) {
        self.ghost_overlay.clear();
    }
}

#[inline]
pub(super) fn drag_flags(mods: ModifiersState, extra: EventFlags) -> EventFlags {
    EventFlags::from_modifiers(
        mods.super_key(),
        mods.control_key(),
        mods.shift_key(),
        mods.alt_key(),
        false,
    ) | extra
}

#[inline]
pub(super) fn has_drag_listener(store: &NodeStore, id: NodeId, ev: DragDropEvent) -> bool {
    store
        .try_row::<DragDrop>(id)
        .is_some_and(|d| d.listeners().contains(ev))
}

pub(super) fn find_drag_listener_ancestor(
    store: &NodeStore,
    start: NodeId,
    ev: DragDropEvent,
) -> Option<NodeId> {
    let mut cur = start;
    for _ in 0..256 {
        if store.is_live(cur) && has_drag_listener(store, cur, ev) {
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

fn drag_node_accepts(
    store: &NodeStore,
    target: NodeId,
    source_kind: DragSourceKind,
    payload: &DragPayload,
) -> Option<DropEffect> {
    if !store.is_live(target) || is_subtree_disabled(store, target) {
        return None;
    }
    let row = store.try_row::<DragDrop>(target)?;
    let accept = row.accept();
    let evs = row.listeners();
    let has_listener = evs.contains(DragDropEvent::DragEnter)
        || evs.contains(DragDropEvent::DragOver)
        || evs.contains(DragDropEvent::DragLeave)
        || evs.contains(DragDropEvent::Drop);
    let ok = if !accept.is_empty() {
        match source_kind {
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
        }
    } else {
        has_listener
    };
    if !ok {
        return None;
    }
    Some(match row.drop_effect() {
        DropEffect::None => DropEffect::Copy,
        other => other,
    })
}

pub(super) fn resolve_drop_target(
    store: &NodeStore,
    hit: Option<NodeId>,
    source_kind: DragSourceKind,
    payload: &DragPayload,
) -> (Option<NodeId>, DropEffect) {
    let Some(mut cur) = hit else {
        return (None, DropEffect::None);
    };
    for _ in 0..256 {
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

fn infer_ghost_label(store: &NodeStore, source: NodeId, drag_data: &str) -> String {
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

fn build_internal_payload(store: &NodeStore, source: NodeId) -> (DragPayload, Vec<u8>, u8, String) {
    let (raw_mime, raw_data, raw_effect) = store
        .try_row::<DragDrop>(source)
        .map(|d| (d.drag_mime().to_owned(), d.drag_data().to_owned(), d.drop_effect()))
        .unwrap_or_else(|| (String::new(), String::new(), DropEffect::Copy));
    let mime = if raw_mime.is_empty() { "text/plain".to_owned() } else { raw_mime };
    let is_uri_list = mime.eq_ignore_ascii_case("text/uri-list");
    let is_text = mime.starts_with("text/");
    let uris = if is_uri_list {
        raw_data
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    let text = if is_text && !raw_data.is_empty() { Some(raw_data.clone()) } else { None };
    let custom = if !is_text && !raw_data.is_empty() { raw_data.as_bytes().to_vec() } else { Vec::new() };
    let payload = DragPayload { mime, text, uris, custom, files: Vec::new() };
    let bytes = payload.encode_to_vec_bounded().unwrap_or_default();
    let allowed = match raw_effect {
        DropEffect::None => DropEffect::Copy.as_u8(),
        other => other.as_u8(),
    };
    let label = infer_ghost_label(store, source, &raw_data);
    (payload, bytes, allowed, label)
}

impl<A: DesktopApp> DesktopSession<A> {
    pub(super) fn maybe_begin_pending_drag(&mut self, x: f32, y: f32) {
        if self.drag.is_active() {
            return;
        }
        if let Some(source) = self.replica.backend().hit_test_draggable(self.replica.store(), x, y) {
            self.drag.phase = DragPhase::Pending { source, start_xy: (x, y) };
        }
    }

    /// Handles pointer motion for pending or active internal drags.
    pub(super) fn handle_drag_pointer_move(
        &mut self,
        x: f32,
        y: f32,
        modifiers: ModifiersState,
    ) -> Result<Option<bool>, DesktopHostError> {
        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(6, 0);

        if let DragPhase::Pending { source, start_xy } = self.drag.phase {
            let dx = x - start_xy.0;
            let dy = y - start_xy.1;
            if dx * dx + dy * dy < DRAG_SLOP_SQ {
                return Ok(None);
            }
            if !self.replica.store().is_live(source) || is_subtree_disabled(self.replica.store(), source) {
                self.drag.phase = DragPhase::Idle;
                return Ok(None);
            }
            // Cancel `:active` press so `PointerUp` NEVER synthesizes a stray `Press`.
            {
                let (store, backend) = self.replica.store_and_backend_mut();
                let _ = backend.clear_active_press(store);
            }
            let session_id = self.drag.alloc_session_id();
            let (payload, payload_bytes, allowed_effects, ghost_label) =
                build_internal_payload(self.replica.store(), source);
            let meta = DragEventMeta {
                session_id,
                source_kind: DragSourceKind::Internal,
                drop_effect: DropEffect::None.as_u8(),
                allowed_effects,
                outcome_flags: DragOutcomeFlags::EMPTY,
                source_node: source,
                item_count: 1,
            };
            if let Some(target) = find_drag_listener_ancestor(self.replica.store(), source, DragDropEvent::DragStart) {
                events.push_drag_start(
                    self.surface_id,
                    target,
                    ts,
                    start_xy.0,
                    start_xy.1,
                    meta,
                    drag_flags(modifiers, EventFlags::EMPTY),
                    &payload_bytes,
                );
            }
            self.drag.phase = DragPhase::ActiveInternal {
                session_id,
                source,
                payload,
                payload_bytes,
                allowed_effects,
                active_target: None,
                active_effect: DropEffect::None,
                ghost_label,
            };
        }

        let DragPhase::ActiveInternal {
            session_id,
            source,
            ref payload,
            ref payload_bytes,
            allowed_effects,
            ref mut active_target,
            ref mut active_effect,
            ref ghost_label,
        } = self.drag.phase
        else {
            return Ok(None);
        };

        let hit = self.replica.backend().hit_test_drop_zone(self.replica.store(), x, y);
        let (next_target, next_effect) =
            resolve_drop_target(self.replica.store(), hit, DragSourceKind::Internal, payload);
        let prev_target = *active_target;
        *active_target = next_target;
        *active_effect = next_effect;

        if prev_target != next_target {
            let (store, backend) = self.replica.store_and_backend_mut();
            let _ = backend.set_drag_over(store, next_target);
            if let Some(old_id) = prev_target
                && has_drag_listener(self.replica.store(), old_id, DragDropEvent::DragLeave)
            {
                let leave_meta = DragEventMeta {
                    session_id,
                    source_kind: DragSourceKind::Internal,
                    drop_effect: DropEffect::None.as_u8(),
                    allowed_effects,
                    outcome_flags: DragOutcomeFlags::EMPTY,
                    source_node: source,
                    item_count: 1,
                };
                events.push_drag_leave(
                    self.surface_id,
                    old_id,
                    ts,
                    x,
                    y,
                    leave_meta,
                    drag_flags(modifiers, EventFlags::NO_BUBBLE),
                );
            }
            if let Some(new_id) = next_target
                && has_drag_listener(self.replica.store(), new_id, DragDropEvent::DragEnter)
            {
                let enter_meta = DragEventMeta {
                    session_id,
                    source_kind: DragSourceKind::Internal,
                    drop_effect: next_effect.as_u8(),
                    allowed_effects,
                    outcome_flags: DragOutcomeFlags::EMPTY,
                    source_node: source,
                    item_count: 1,
                };
                events.push_drag_enter(
                    self.surface_id,
                    new_id,
                    ts,
                    x,
                    y,
                    enter_meta,
                    drag_flags(modifiers, EventFlags::NO_BUBBLE),
                    payload_bytes,
                );
            }
        }

        let move_meta = DragEventMeta {
            session_id,
            source_kind: DragSourceKind::Internal,
            drop_effect: next_effect.as_u8(),
            allowed_effects,
            outcome_flags: DragOutcomeFlags::EMPTY,
            source_node: source,
            item_count: 1,
        };
        if let Some(src_target) = find_drag_listener_ancestor(self.replica.store(), source, DragDropEvent::DragMove) {
            events.push_drag_move(self.surface_id, src_target, ts, x, y, move_meta, drag_flags(modifiers, EventFlags::EMPTY));
        }
        if let Some(drop_id) = next_target
            && has_drag_listener(self.replica.store(), drop_id, DragDropEvent::DragOver)
        {
            events.push_drag_over(self.surface_id, drop_id, ts, x, y, move_meta, drag_flags(modifiers, EventFlags::EMPTY));
        }

        let label_copy = ghost_label.clone();
        self.drag.update_ghost(x, y, &label_copy, next_target.is_some());
        Ok(Some(self.finalize_input_turn(&events, true)?))
    }

    /// Handles primary pointer release for pending or active internal drags.
    pub(super) fn handle_drag_pointer_up(
        &mut self,
        x: f32,
        y: f32,
        modifiers: ModifiersState,
    ) -> Result<Option<bool>, DesktopHostError> {
        match self.drag.phase {
            DragPhase::Idle | DragPhase::ActiveExternal { .. } => return Ok(None),
            DragPhase::Pending { .. } => {
                self.drag.phase = DragPhase::Idle;
                return Ok(None);
            }
            DragPhase::ActiveInternal { .. } => {}
        }

        let DragPhase::ActiveInternal {
            session_id,
            source,
            payload_bytes,
            allowed_effects,
            active_target,
            active_effect,
            ..
        } = std::mem::replace(&mut self.drag.phase, DragPhase::Idle)
        else {
            unreachable!();
        };

        self.drag.clear_ghost();
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            let _ = backend.set_drag_over(store, None);
        }

        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(4, payload_bytes.len());
        let dropped = active_target.is_some_and(|id| self.replica.store().is_live(id));
        if let Some(target_id) = active_target
            && dropped
            && let Some(drop_node) = find_drag_listener_ancestor(self.replica.store(), target_id, DragDropEvent::Drop)
        {
            let drop_meta = DragEventMeta {
                session_id,
                source_kind: DragSourceKind::Internal,
                drop_effect: active_effect.as_u8(),
                allowed_effects,
                outcome_flags: DragOutcomeFlags::DROPPED,
                source_node: source,
                item_count: 1,
            };
            events.push_drop(
                self.surface_id,
                drop_node,
                ts,
                x,
                y,
                drop_meta,
                drag_flags(modifiers, EventFlags::EMPTY),
                &payload_bytes,
            );
        }

        if let Some(end_node) = find_drag_listener_ancestor(self.replica.store(), source, DragDropEvent::DragEnd) {
            let end_meta = DragEventMeta {
                session_id,
                source_kind: DragSourceKind::Internal,
                drop_effect: if dropped { active_effect.as_u8() } else { DropEffect::None.as_u8() },
                allowed_effects,
                outcome_flags: if dropped { DragOutcomeFlags::DROPPED } else { DragOutcomeFlags::EMPTY },
                source_node: source,
                item_count: 1,
            };
            events.push_drag_end(self.surface_id, end_node, ts, x, y, end_meta, drag_flags(modifiers, EventFlags::EMPTY));
        }
        Ok(Some(self.finalize_input_turn(&events, true)?))
    }

    /// Cancels any active or pending drag (`Escape`, blur, picker mode, or OS cancel).
    pub fn cancel_active_drag(&mut self) -> Result<bool, DesktopHostError> {
        self.drag.pending_hovered_files.clear();
        self.drag.pending_dropped_files.clear();
        match self.drag.phase {
            DragPhase::Idle => return Ok(false),
            DragPhase::Pending { .. } => {
                self.drag.phase = DragPhase::Idle;
                return Ok(false);
            }
            DragPhase::ActiveInternal { .. } | DragPhase::ActiveExternal { .. } => {}
        }

        let prev = std::mem::replace(&mut self.drag.phase, DragPhase::Idle);
        self.drag.clear_ghost();
        let (x, y) = self.cursor_logical;
        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(2, 0);
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            let _ = backend.set_drag_over(store, None);
        }

        match prev {
            DragPhase::ActiveInternal { session_id, source, allowed_effects, active_target, .. } => {
                let meta = DragEventMeta {
                    session_id,
                    source_kind: DragSourceKind::Internal,
                    drop_effect: DropEffect::None.as_u8(),
                    allowed_effects,
                    outcome_flags: DragOutcomeFlags::CANCELLED,
                    source_node: source,
                    item_count: 1,
                };
                if let Some(target_id) = active_target
                    && has_drag_listener(self.replica.store(), target_id, DragDropEvent::DragLeave)
                {
                    events.push_drag_leave(self.surface_id, target_id, ts, x, y, meta, drag_flags(self.modifiers, EventFlags::NO_BUBBLE));
                }
                if let Some(end_node) = find_drag_listener_ancestor(self.replica.store(), source, DragDropEvent::DragEnd) {
                    events.push_drag_end(self.surface_id, end_node, ts, x, y, meta, drag_flags(self.modifiers, EventFlags::EMPTY));
                }
            }
            DragPhase::ActiveExternal { session_id, payload, active_target, .. } => {
                if let Some(target_id) = active_target
                    && has_drag_listener(self.replica.store(), target_id, DragDropEvent::DragLeave)
                {
                    let meta = DragEventMeta {
                        session_id,
                        source_kind: DragSourceKind::ExternalOs,
                        drop_effect: DropEffect::None.as_u8(),
                        allowed_effects: DropEffect::Copy.as_u8(),
                        outcome_flags: DragOutcomeFlags::CANCELLED,
                        source_node: NodeId::NULL,
                        item_count: payload.files.len() as u32,
                    };
                    events.push_drag_leave(self.surface_id, target_id, ts, x, y, meta, drag_flags(self.modifiers, EventFlags::NO_BUBBLE));
                }
            }
            DragPhase::Idle | DragPhase::Pending { .. } => {}
        }

        self.finalize_input_turn(&events, true)
    }
}
