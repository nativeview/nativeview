//! `wasm32` root-delegated HTML5 drag-source listeners (`dragstart`, `drag`, `dragend`),
//! shared [`DragDomState`], and target-chain helpers (drop target listeners live in
//! `drag_dom_targets.rs`).

pub(crate) mod targets;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    DragDropEvent, DragEventInput, DragEventMeta, DragOutcomeFlags, DragPayload, DragSessionId,
    DragSourceKind, EventFlags, NodeId,
};
use nativeview_tables::tables::{DragDrop, DropEffect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use nativeview_engine::drag::{
    data_transfer_matches_accept, drag_enter_leave_metas, effect_allowed_web_str,
    plan_drag_hover_transition, DroppedFileLru, NV_INTERNAL_DRAG_MIME,
};
use crate::events::{
    collect_ancestors, owned_target, target_to_element, DomListenerGuard, WebEventState,
};
use crate::events_dom::EventSinks;

pub(crate) use crate::drag_dom_targets::attach_drop_targets;

pub(crate) const DRAG_OVER_ATTR: &str = "data-nv-drag-over";

#[derive(Debug, Clone)]
pub(crate) struct ActiveWebDrag {
    pub(crate) session_id: DragSessionId,
    pub(crate) source_node: NodeId,
    pub(crate) payload: DragPayload,
    pub(crate) drop_effect: DropEffect,
    pub(crate) dropped_inside: bool,
}

#[derive(Clone)]
pub(crate) struct DragDomState {
    pub(crate) session_seq: Rc<Cell<u32>>,
    pub(crate) external_session: Rc<Cell<u32>>,
    pub(crate) active: Rc<RefCell<Option<ActiveWebDrag>>>,
    pub(crate) entered: Rc<RefCell<Vec<(NodeId, web_sys::Element)>>>,
    pub(crate) files: Rc<RefCell<DroppedFileLru<web_sys::File>>>,
}

impl DragDomState {
    pub(crate) fn new(files: Rc<RefCell<DroppedFileLru<web_sys::File>>>) -> Self {
        Self {
            session_seq: Rc::new(Cell::new(0)),
            external_session: Rc::new(Cell::new(0)),
            active: Rc::new(RefCell::new(None)),
            entered: Rc::new(RefCell::new(Vec::new())),
            files,
        }
    }

    pub(crate) fn next_session_id(&self) -> DragSessionId {
        let next = self.session_seq.get().wrapping_add(1).max(1);
        self.session_seq.set(next);
        DragSessionId(next)
    }

    pub(crate) fn active_or_new_external_session(&self) -> DragSessionId {
        let cur = self.external_session.get();
        if cur != 0 {
            DragSessionId(cur)
        } else {
            let sid = self.next_session_id();
            self.external_session.set(sid.raw());
            sid
        }
    }

    pub(crate) fn take_or_new_external_session(&self) -> DragSessionId {
        let cur = self.external_session.replace(0);
        if cur != 0 {
            DragSessionId(cur)
        } else {
            self.next_session_id()
        }
    }

    pub(crate) fn clear_external_session(&self) {
        self.external_session.set(0);
    }

    pub(crate) fn clear_entered_attrs(&self) {
        let mut entered = self.entered.borrow_mut();
        for (_, el) in entered.drain(..) {
            let _ = el.remove_attribute(DRAG_OVER_ATTR);
        }
    }

    pub(crate) fn clear_all(&self) {
        self.clear_entered_attrs();
        self.external_session.set(0);
        *self.active.borrow_mut() = None;
    }

    pub(crate) fn prune_removed(&self, store: &nativeview_store::NodeStore) {
        let mut entered = self.entered.borrow_mut();
        entered.retain(|(id, el)| {
            if store.is_connected(*id) {
                true
            } else {
                let _ = el.remove_attribute(DRAG_OVER_ATTR);
                false
            }
        });
        let mut active = self.active.borrow_mut();
        if let Some(ref cur) = *active
            && !store.is_connected(cur.source_node)
        {
            *active = None;
        }
    }
}

pub(crate) fn on_root(
    root: &web_sys::Element,
    name: &'static str,
    cb: impl Fn(web_sys::Event) + 'static,
) -> DomListenerGuard {
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(cb);
    DomListenerGuard::attach(root.clone().into(), name, false, cb)
}

#[inline]
pub(crate) fn drag_flags(de: &web_sys::DragEvent, extra: EventFlags) -> EventFlags {
    EventFlags::from_modifiers(
        de.meta_key(),
        de.ctrl_key(),
        de.shift_key(),
        de.alt_key(),
        false,
    ) | extra
}

pub(crate) fn extract_dt_types(dt: &web_sys::DataTransfer) -> (Vec<String>, bool, u32) {
    let types_arr = dt.types();
    let mut types = Vec::with_capacity(types_arr.length() as usize);
    for i in 0..types_arr.length() {
        if let Some(s) = types_arr.get(i).as_string() {
            types.push(s);
        }
    }
    let files_len = dt.files().map_or(0, |f| f.length());
    let items_len = dt.items().length();
    let has_files = files_len > 0 || types.iter().any(|t| t.eq_ignore_ascii_case("Files"));
    let count = files_len.max(items_len).max(u32::from(!types.is_empty()));
    (types, has_files, count)
}

pub(crate) fn collect_matching_drop_targets(
    st: &WebEventState,
    chain: &[(NodeId, web_sys::Element)],
    is_internal: bool,
    has_files: bool,
    dt_types: &[&str],
) -> Vec<(NodeId, web_sys::Element, DropEffect)> {
    let mut matched = Vec::new();
    for (idx, (id, el)) in chain.iter().enumerate() {
        // Reject any drop zone that is itself disabled or sits inside a disabled ancestor.
        if chain[idx..].iter().any(|(aid, _)| st.is_disabled(*aid)) {
            continue;
        }
        let meta = st.drag_meta(*id);
        let accept = meta.accept();
        if data_transfer_matches_accept(accept, is_internal, has_files, dt_types) {
            let eff = match meta.drop_effect() {
                DropEffect::None => DropEffect::Copy,
                other => other,
            };
            matched.push((*id, el.clone(), eff));
        }
    }
    matched
}

pub(crate) struct DragReconcileParams<'a> {
    pub(crate) de: &'a web_sys::DragEvent,
    pub(crate) matched: &'a [(NodeId, web_sys::Element, DropEffect)],
    pub(crate) effect_allowed: Option<&'a str>,
    pub(crate) is_trusted: bool,
    pub(crate) source_kind: DragSourceKind,
    pub(crate) source_node: NodeId,
    pub(crate) session_id: DragSessionId,
    pub(crate) item_count: u32,
    pub(crate) enter_payload_bytes: &'a [u8],
}

pub(crate) fn reconcile_drag_entered(
    sinks: &EventSinks,
    drag: &DragDomState,
    params: &DragReconcileParams<'_>,
) {
    let matched_ids: Vec<NodeId> = params.matched.iter().map(|(id, _, _)| *id).collect();
    let first_req = params.matched.first().map(|&(_, _, eff)| eff);
    let plan = {
        let mut prev_entries = drag.entered.borrow_mut();
        let prev_ids: Vec<NodeId> = prev_entries.iter().map(|(id, _)| *id).collect();
        let plan = plan_drag_hover_transition(
            &prev_ids,
            &matched_ids,
            first_req,
            params.effect_allowed,
            params.is_trusted,
            params.source_kind,
        );
        let effective_matched: &[(NodeId, web_sys::Element, DropEffect)] =
            if plan.resolved_effect == DropEffect::None { &[] } else { params.matched };
        if !plan.exited.is_empty() || !plan.entered.is_empty() {
            for (id, el) in prev_entries.iter() {
                if plan.exited.contains(id) {
                    let _ = el.remove_attribute(DRAG_OVER_ATTR);
                }
            }
            for (id, el, _) in effective_matched {
                if plan.entered.contains(id) {
                    let _ = el.set_attribute(DRAG_OVER_ATTR, "");
                }
            }
            prev_entries.clear();
            for (id, el, _) in effective_matched {
                prev_entries.push((*id, el.clone()));
            }
        }
        plan
    };

    if plan.clear_external_session {
        drag.clear_external_session();
    }

    if plan.exited.is_empty() && plan.entered.is_empty() {
        return;
    }

    let (emit_leave, emit_enter): (Vec<NodeId>, Vec<NodeId>) = {
        let st = sinks.state.borrow();
        (
            plan.exited
                .into_iter()
                .filter(|&id| st.listens::<DragDrop>(id, DragDropEvent::DragLeave))
                .collect(),
            plan.entered
                .into_iter()
                .filter(|&id| st.listens::<DragDrop>(id, DragDropEvent::DragEnter))
                .collect(),
        )
    };
    if emit_leave.is_empty() && emit_enter.is_empty() {
        return;
    }

    let (x, y) = (params.de.client_x() as f32, params.de.client_y() as f32);
    let flags = drag_flags(params.de, EventFlags::NO_BUBBLE);
    let (leave_meta, enter_meta) = drag_enter_leave_metas(
        params.session_id,
        params.source_kind,
        params.source_node,
        params.item_count,
        plan.resolved_effect,
    );
    sinks.emit(|q, sid, ts| {
        for id in emit_leave {
            q.push_drag_leave(DragEventInput {
                surface: sid, node: id, timestamp: ts, x, y, meta: leave_meta, flags,
            });
        }
        for id in emit_enter {
            q.push_drag_enter(DragEventInput {
                surface: sid, node: id, timestamp: ts, x, y, meta: enter_meta, flags,
            }, params.enter_payload_bytes);
        }
    });
}

/// Attaches `dragstart` and `dragend` on `root` lazily.
pub(crate) fn attach_drag_source(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> [DomListenerGuard; 2] {
    [
        attach_dragstart(root, sinks, drag),
        attach_dragend(root, sinks, drag),
    ]
}

/// Attaches `drag` (`DragMove`) on `root` lazily only when a `DragMove` listener exists.
pub(crate) fn attach_drag_move(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "drag", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        if !target_to_element(ev.target()).is_some_and(|el| owned_target(&el, &r)) {
            return;
        }
        let Some((session_id, source_node, drop_effect)) = drag
            .active
            .borrow()
            .as_ref()
            .map(|a| (a.session_id, a.source_node, a.drop_effect))
        else {
            return;
        };
        if !sinks
            .state
            .borrow()
            .tracker
            .has_active_of::<DragDrop>(DragDropEvent::DragMove)
        {
            return;
        }
        let (x, y) = (de.client_x() as f32, de.client_y() as f32);
        let meta = DragEventMeta {
            session_id,
            source_kind: DragSourceKind::Internal,
            drop_effect: drop_effect.as_u8(),
            allowed_effects: 0x07,
            outcome_flags: DragOutcomeFlags::EMPTY,
            source_node,
            item_count: 1,
        };
        let flags = drag_flags(de, EventFlags::EMPTY);
        sinks.emit(|q, sid, ts| {
            q.push_drag_move(DragEventInput {
                surface: sid, node: source_node, timestamp: ts, x, y, meta, flags,
            });
        });
    })
}

fn attach_dragstart(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "dragstart", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let chain = collect_ancestors(&el, &r);
        let (picked, blocked_disabled) = {
            let st = sinks.state.borrow();
            let any_disabled = chain.iter().any(|(id, _)| st.is_disabled(*id));
            let found = chain.iter().find_map(|(id, _)| {
                let meta = st.drag_meta(*id);
                if meta.is_draggable() || st.listens::<DragDrop>(*id, DragDropEvent::DragStart) {
                    let payload = st.resolve_drag_payload(*id);
                    let effect = match meta.drop_effect() {
                        DropEffect::None => DropEffect::Move,
                        other => other,
                    };
                    Some((*id, payload, effect))
                } else {
                    None
                }
            });
            if any_disabled {
                (None, found.is_some())
            } else {
                (found, false)
            }
        };
        if blocked_disabled {
            ev.prevent_default();
            return;
        }
        let Some((source_node, payload, drop_effect)) = picked else {
            return;
        };

        let session_id = drag.next_session_id();
        if let Some(dt) = de.data_transfer() {
            dt.set_effect_allowed(effect_allowed_web_str(drop_effect));
            let _ = dt.set_data(
                NV_INTERNAL_DRAG_MIME,
                &format!("{}:{}", source_node.raw(), payload.mime),
            );
            if !payload.uris.is_empty() {
                let _ = dt.set_data("text/uri-list", &payload.uris.join("\r\n"));
            }
            if !payload.custom.is_empty()
                && !payload.mime.is_empty()
                && !payload.mime.eq_ignore_ascii_case("text/plain")
                && !payload.mime.eq_ignore_ascii_case("text/uri-list")
            {
                let _ = dt.set_data(&payload.mime, &String::from_utf8_lossy(&payload.custom));
            }
            let _ = dt.set_data("text/plain", payload.text.as_deref().unwrap_or(""));
        }

        let listens = sinks
            .find(&chain, |st, id| {
                st.listens::<DragDrop>(id, DragDropEvent::DragStart)
            })
            .is_some();
        let encoded = if listens {
            payload.encode_to_vec_bounded().unwrap_or_default()
        } else {
            Vec::new()
        };
        *drag.active.borrow_mut() = Some(ActiveWebDrag {
            session_id,
            source_node,
            payload,
            drop_effect,
            dropped_inside: false,
        });
        if !listens {
            return;
        }
        let (x, y) = (de.client_x() as f32, de.client_y() as f32);
        let meta = DragEventMeta {
            session_id,
            source_kind: DragSourceKind::Internal,
            drop_effect: drop_effect.as_u8(),
            allowed_effects: 0x07,
            outcome_flags: DragOutcomeFlags::EMPTY,
            source_node,
            item_count: 1,
        };
        let flags = drag_flags(de, EventFlags::EMPTY);
        sinks.emit(|q, sid, ts| {
            q.push_drag_start(
                DragEventInput {
                    surface: sid, node: source_node, timestamp: ts, x, y, meta, flags,
                },
                &encoded,
            );
        });
    })
}

fn attach_dragend(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "dragend", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        drag.clear_entered_attrs();
        let active = drag.active.borrow_mut().take();
        let (session_id, source_node, dropped_inside) = match active {
            Some(a) => (a.session_id, a.source_node, a.dropped_inside),
            None => {
                let chain = collect_ancestors(&el, &r);
                let Some(&(id, _)) = chain.first() else { return };
                (DragSessionId(drag.session_seq.get()), id, false)
            }
        };
        let dt_effect = de
            .data_transfer()
            .and_then(|dt| DropEffect::parse(&dt.drop_effect()))
            .unwrap_or(DropEffect::None);
        let dropped = dropped_inside || dt_effect != DropEffect::None;
        let outcome = if dropped {
            DragOutcomeFlags::DROPPED
        } else {
            DragOutcomeFlags::CANCELLED
        };
        let listens = sinks
            .state
            .borrow()
            .tracker
            .has_active_of::<DragDrop>(DragDropEvent::DragEnd);
        if !listens {
            return;
        }
        let (x, y) = (de.client_x() as f32, de.client_y() as f32);
        let meta = DragEventMeta {
            session_id,
            source_kind: DragSourceKind::Internal,
            drop_effect: dt_effect.as_u8(),
            allowed_effects: 0x07,
            outcome_flags: outcome,
            source_node,
            item_count: 1,
        };
        let flags = drag_flags(de, EventFlags::EMPTY);
        sinks.emit(|q, sid, ts| {
            q.push_drag_end(DragEventInput {
                surface: sid, node: source_node, timestamp: ts, x, y, meta, flags,
            });
        });
    })
}
