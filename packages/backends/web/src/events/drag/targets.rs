//! `wasm32` root-delegated drop-target listeners (`dragenter`, `dragover`, `dragleave`, `drop`)
//! with synchronous `preventDefault()` + `dropEffect`, zero-recomposition `[data-nv-drag-over]`,
//! non-flickering child-hover diffing, and sandboxed `web_sys::File` handle registration.

use nativeview_abi::{
    DragDropEvent, DragEventInput, DragEventMeta, DragFileEntry, DragFileHandle, DragOutcomeFlags,
    DragPayload, DragSourceKind, EventFlags, NodeId, MAX_DRAG_FILES,
};
use nativeview_tables::tables::{DragDrop, DropEffect};
use wasm_bindgen::JsCast;

use crate::drag_dom::{
    collect_matching_drop_targets, drag_flags, extract_dt_types, on_root, reconcile_drag_entered,
    DragDomState, DragReconcileParams, DRAG_OVER_ATTR,
};
use nativeview_engine::drag::{
    drop_effect_web_str, parse_uri_list, resolve_matched_drop_effect, NV_INTERNAL_DRAG_MIME,
};
use crate::events::{collect_ancestors, owned_target, target_to_element, DomListenerGuard};
use crate::events_dom::EventSinks;

/// Attaches `dragenter`, `dragover`, `dragleave`, and `drop` on `root` lazily.
pub(crate) fn attach_drop_targets(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> [DomListenerGuard; 4] {
    [
        attach_dragenter(root, sinks, drag),
        attach_dragover(root, sinks, drag),
        attach_dragleave(root, sinks, drag),
        attach_drop(root, sinks, drag),
    ]
}

fn attach_dragenter(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "dragenter", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let chain = collect_ancestors(&el, &r);
        let (types_owned, has_files, dt_count) = de
            .data_transfer()
            .map_or_else(|| (Vec::new(), false, 0), |dt| extract_dt_types(&dt));
        let type_refs: Vec<&str> = types_owned.iter().map(String::as_str).collect();
        let active_snap = drag.active.borrow().clone();
        let is_internal = active_snap.is_some()
            || type_refs
                .iter()
                .any(|t| t.eq_ignore_ascii_case(NV_INTERNAL_DRAG_MIME));

        let matched = {
            let st = sinks.state.borrow();
            collect_matching_drop_targets(&st, &chain, is_internal, has_files, &type_refs)
        };
        let effect_allowed = de.data_transfer().map(|dt| dt.effect_allowed());
        let is_trusted = ev.is_trusted();
        let resolved_eff = resolve_matched_drop_effect(
            matched.first().map(|&(_, _, eff)| eff),
            effect_allowed.as_deref(),
            is_trusted,
        );
        if resolved_eff != DropEffect::None {
            ev.prevent_default();
            if let Some(dt) = de.data_transfer() {
                dt.set_drop_effect(drop_effect_web_str(resolved_eff));
            }
        }
        let accepted = resolved_eff != DropEffect::None;
        if !accepted && drag.entered.borrow().is_empty() {
            if active_snap.is_none() {
                drag.clear_external_session();
            }
            return;
        }

        let (session_id, source_kind, source_node, encoded) = match active_snap {
            Some(ref a) => {
                let bytes = if accepted {
                    a.payload.encode_to_vec_bounded().unwrap_or_default()
                } else {
                    Vec::new()
                };
                (a.session_id, DragSourceKind::Internal, a.source_node, bytes)
            }
            None => {
                let sid = drag.active_or_new_external_session();
                let bytes = if accepted {
                    let mime = types_owned.first().cloned().unwrap_or_default();
                    DragPayload {
                        mime,
                        text: None,
                        uris: Vec::new(),
                        custom: Vec::new(),
                        files: Vec::new(),
                    }
                    .encode_to_vec_bounded()
                    .unwrap_or_default()
                } else {
                    Vec::new()
                };
                (sid, DragSourceKind::ExternalOs, NodeId::NULL, bytes)
            }
        };
        let item_count = if source_kind == DragSourceKind::Internal {
            dt_count.max(1)
        } else {
            dt_count
        };
        reconcile_drag_entered(
            &sinks,
            &drag,
            &DragReconcileParams {
                de,
                matched: &matched,
                effect_allowed: effect_allowed.as_deref(),
                is_trusted,
                source_kind,
                source_node,
                session_id,
                item_count,
                enter_payload_bytes: &encoded,
            },
        );
    })
}

fn attach_dragover(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "dragover", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        let chain = collect_ancestors(&el, &r);
        let (types_owned, has_files, dt_count) = de
            .data_transfer()
            .map_or_else(|| (Vec::new(), false, 0), |dt| extract_dt_types(&dt));
        let type_refs: Vec<&str> = types_owned.iter().map(String::as_str).collect();
        let active_snap = drag.active.borrow().clone();
        let is_internal = active_snap.is_some()
            || type_refs
                .iter()
                .any(|t| t.eq_ignore_ascii_case(NV_INTERNAL_DRAG_MIME));

        let matched = {
            let st = sinks.state.borrow();
            collect_matching_drop_targets(&st, &chain, is_internal, has_files, &type_refs)
        };
        let effect_allowed = de.data_transfer().map(|dt| dt.effect_allowed());
        let is_trusted = ev.is_trusted();
        let resolved_eff = resolve_matched_drop_effect(
            matched.first().map(|&(_, _, eff)| eff),
            effect_allowed.as_deref(),
            is_trusted,
        );
        if resolved_eff == DropEffect::None && drag.entered.borrow().is_empty() {
            if active_snap.is_none() {
                drag.clear_external_session();
            }
            return;
        }
        let (session_id, source_kind, source_node) = match active_snap {
            Some(ref a) => (a.session_id, DragSourceKind::Internal, a.source_node),
            None => (
                drag.active_or_new_external_session(),
                DragSourceKind::ExternalOs,
                NodeId::NULL,
            ),
        };
        let item_count = if source_kind == DragSourceKind::Internal {
            dt_count.max(1)
        } else {
            dt_count
        };
        if resolved_eff != DropEffect::None {
            ev.prevent_default();
            if let Some(dt) = de.data_transfer() {
                dt.set_drop_effect(drop_effect_web_str(resolved_eff));
            }
        }
        reconcile_drag_entered(
            &sinks,
            &drag,
            &DragReconcileParams {
                de,
                matched: &matched,
                effect_allowed: effect_allowed.as_deref(),
                is_trusted,
                source_kind,
                source_node,
                session_id,
                item_count,
                enter_payload_bytes: &[],
            },
        );
        if resolved_eff == DropEffect::None {
            return;
        }
        let target_id = matched[0].0;

        let listens = {
            let st = sinks.state.borrow();
            matched
                .iter()
                .any(|(id, _, _)| st.listens::<DragDrop>(*id, DragDropEvent::DragOver))
        };
        if !listens {
            return;
        }
        let (x, y) = (de.client_x() as f32, de.client_y() as f32);
        let meta = DragEventMeta {
            session_id,
            source_kind,
            drop_effect: resolved_eff.as_u8(),
            allowed_effects: 0x07,
            outcome_flags: DragOutcomeFlags::EMPTY,
            source_node,
            item_count,
        };
        let flags = drag_flags(de, EventFlags::EMPTY);
        sinks.emit(|q, sid, ts| {
            q.push_drag_over(DragEventInput {
                surface: sid, node: target_id, timestamp: ts, x, y, meta, flags,
            });
        });
    })
}

fn attach_dragleave(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "dragleave", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        if !target_to_element(ev.target()).is_some_and(|el| owned_target(&el, &r)) {
            return;
        }
        let keep_ids: Vec<NodeId> = if let Some(rel_el) = target_to_element(de.related_target())
            && owned_target(&rel_el, &r)
        {
            collect_ancestors(&rel_el, &r)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        } else {
            Vec::new()
        };

        let (left_ids, now_empty) = {
            let mut entered = drag.entered.borrow_mut();
            let mut exited = Vec::new();
            entered.retain(|(id, el)| {
                if keep_ids.contains(id) {
                    true
                } else {
                    let _ = el.remove_attribute(DRAG_OVER_ATTR);
                    exited.push(*id);
                    false
                }
            });
            (exited, entered.is_empty())
        };
        let (session_id, source_kind, source_node) = match drag.active.borrow().as_ref() {
            Some(a) => (a.session_id, DragSourceKind::Internal, a.source_node),
            None => (
                if now_empty {
                    drag.take_or_new_external_session()
                } else {
                    drag.active_or_new_external_session()
                },
                DragSourceKind::ExternalOs,
                NodeId::NULL,
            ),
        };
        if left_ids.is_empty() {
            return;
        }
        let emit_ids: Vec<NodeId> = {
            let st = sinks.state.borrow();
            left_ids
                .into_iter()
                .filter(|&id| st.listens::<DragDrop>(id, DragDropEvent::DragLeave))
                .collect()
        };
        if emit_ids.is_empty() {
            return;
        }
        let (x, y) = (de.client_x() as f32, de.client_y() as f32);
        let meta = DragEventMeta {
            session_id,
            source_kind,
            drop_effect: DropEffect::None.as_u8(),
            allowed_effects: 0x07,
            outcome_flags: DragOutcomeFlags::EMPTY,
            source_node,
            item_count: 0,
        };
        let flags = drag_flags(de, EventFlags::NO_BUBBLE);
        sinks.emit(|q, sid, ts| {
            for id in emit_ids {
                q.push_drag_leave(DragEventInput {
                    surface: sid, node: id, timestamp: ts, x, y, meta, flags,
                });
            }
        });
    })
}

fn attach_drop(
    root: &web_sys::Element,
    sinks: &EventSinks,
    drag: &DragDomState,
) -> DomListenerGuard {
    let r = root.clone();
    let sinks = sinks.clone();
    let drag = drag.clone();
    on_root(root, "drop", move |ev| {
        let Some(de) = ev.dyn_ref::<web_sys::DragEvent>() else { return };
        let Some(el) = target_to_element(ev.target()).filter(|el| owned_target(el, &r)) else {
            return;
        };
        drag.clear_entered_attrs();
        let chain = collect_ancestors(&el, &r);
        let (types_owned, has_files, _) = de
            .data_transfer()
            .map_or_else(|| (Vec::new(), false, 0), |dt| extract_dt_types(&dt));
        let type_refs: Vec<&str> = types_owned.iter().map(String::as_str).collect();
        let active_snap = drag.active.borrow().clone();
        let is_internal = active_snap.is_some()
            || type_refs
                .iter()
                .any(|t| t.eq_ignore_ascii_case(NV_INTERNAL_DRAG_MIME));

        let matched = {
            let st = sinks.state.borrow();
            collect_matching_drop_targets(&st, &chain, is_internal, has_files, &type_refs)
        };
        let Some(&(target_id, _, eff)) = matched.first() else {
            drag.clear_external_session();
            return;
        };
        let effect_allowed = de.data_transfer().map(|dt| dt.effect_allowed());
        let resolved_eff =
            resolve_matched_drop_effect(Some(eff), effect_allowed.as_deref(), ev.is_trusted());
        if resolved_eff == DropEffect::None {
            drag.clear_external_session();
            return;
        }
        ev.prevent_default();
        if let Some(ref mut a) = *drag.active.borrow_mut() {
            a.dropped_inside = true;
        }

        let (session_id, source_kind, source_node) = match active_snap {
            Some(ref a) => (a.session_id, DragSourceKind::Internal, a.source_node),
            None => (
                drag.take_or_new_external_session(),
                DragSourceKind::ExternalOs,
                NodeId::NULL,
            ),
        };

        let listens = {
            let st = sinks.state.borrow();
            matched
                .iter()
                .any(|(id, _, _)| st.listens::<DragDrop>(*id, DragDropEvent::Drop))
        };
        if !listens {
            return;
        }

        let mut payload = match active_snap {
            Some(ref a) => a.payload.clone(),
            None => DragPayload::default(),
        };
        if let Some(dt) = de.data_transfer() {
            if let Some(flist) = dt.files() {
                let count = (flist.length() as usize).min(MAX_DRAG_FILES);
                let mut reg = drag.files.borrow_mut();
                for i in 0..count {
                    if let Some(file) = flist.get(i as u32) {
                        let handle_id = DragFileHandle(reg.insert(file.clone()));
                        let mime = file.type_();
                        payload.files.push(DragFileEntry {
                            handle_id,
                            name: file.name(),
                            path: None,
                            mime: if mime.is_empty() {
                                "application/octet-stream".to_owned()
                            } else {
                                mime
                            },
                            size_bytes: file.size().max(0.0) as u64,
                        });
                    }
                }
            }
            if payload.uris.is_empty()
                && let Ok(uri_raw) = dt.get_data("text/uri-list")
                && !uri_raw.is_empty()
            {
                payload.uris = parse_uri_list(&uri_raw, MAX_DRAG_FILES);
            }
            if active_snap.is_none()
                && payload.text.is_none()
                && let Ok(txt) = dt.get_data("text/plain")
                && !txt.is_empty()
            {
                payload.text = Some(txt);
            }
            if payload.mime.is_empty() {
                if !payload.files.is_empty() {
                    payload.mime = "Files".to_owned();
                } else if !payload.uris.is_empty() {
                    payload.mime = "text/uri-list".to_owned();
                } else if payload.text.is_some() {
                    payload.mime = "text/plain".to_owned();
                } else if let Some(first) = types_owned.first() {
                    payload.mime = first.clone();
                }
            }
            if payload.custom.is_empty()
                && !payload.mime.is_empty()
                && !payload.mime.eq_ignore_ascii_case("Files")
                && !payload.mime.eq_ignore_ascii_case("text/plain")
                && !payload.mime.eq_ignore_ascii_case("text/uri-list")
                && let Ok(custom_str) = dt.get_data(&payload.mime)
                && !custom_str.is_empty()
            {
                payload.custom = custom_str.into_bytes();
            }
        }

        let item_count = if !payload.files.is_empty() {
            payload.files.len() as u32
        } else if !payload.uris.is_empty() {
            payload.uris.len() as u32
        } else {
            1
        };
        let encoded = payload.encode_to_vec_bounded().unwrap_or_default();
        let (x, y) = (de.client_x() as f32, de.client_y() as f32);
        let meta = DragEventMeta {
            session_id,
            source_kind,
            drop_effect: resolved_eff.as_u8(),
            allowed_effects: 0x07,
            outcome_flags: DragOutcomeFlags::DROPPED,
            source_node,
            item_count,
        };
        let flags = drag_flags(de, EventFlags::EMPTY);
        sinks.emit(|q, sid, ts| {
            q.push_drop(
                DragEventInput {
                    surface: sid, node: target_id, timestamp: ts, x, y, meta, flags,
                },
                &encoded,
            );
        });
    })
}
