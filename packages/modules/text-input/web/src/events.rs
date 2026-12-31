//! Live `wasm32` root DOM listener attachment (`input`, capture `scroll`, `composition*`,
//! `submit`) and single-line `Enter` submit handling for [`crate::TextInputWebSystem`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashSet;
use nativeview_abi::{EventId, NodeId};
use nativeview_store::NvTable;
use nativeview_text_input::{
    utf16_offset_to_utf8_byte, utf8_byte_to_utf16_offset, TextInput, TextInputEvent,
    TextInputEventBufExt, TextSelection,
};
use wasm_bindgen::JsCast;

use crate::rich::dom::RichFields;
use crate::rich::events::{Rich, live_selection, live_value, lock, select};
use crate::sync::{
    read_dom_control_value, web_composition_end, web_composition_start, web_composition_update,
    write_dom_control_value, ImeCompositionGuard, InputSyncTracker,
};

/// Reads the live DOM selection range on an `<input>` or `<textarea>`, converting UTF-16 code-unit
/// indices to canonical directional UTF-8 byte offsets.
pub(crate) fn read_dom_control_selection(el: &web_sys::Element, value: &str) -> Option<TextSelection> {
    let (start_u16, end_u16, backward) = if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        let s = inp.selection_start().ok().flatten()? as usize;
        let e = inp.selection_end().ok().flatten()? as usize;
        let back = inp
            .selection_direction()
            .ok()
            .flatten()
            .is_some_and(|d| d == "backward");
        (s, e, back)
    } else {
        let ta = el.dyn_ref::<web_sys::HtmlTextAreaElement>()?;
        let s = ta.selection_start().ok().flatten()? as usize;
        let e = ta.selection_end().ok().flatten()? as usize;
        let back = ta
            .selection_direction()
            .ok()
            .flatten()
            .is_some_and(|d| d == "backward");
        (s, e, back)
    };
    let s_u8 = utf16_offset_to_utf8_byte(value, start_u16) as u32;
    let e_u8 = utf16_offset_to_utf8_byte(value, end_u16) as u32;
    Some(if backward {
        TextSelection::new(e_u8, s_u8)
    } else {
        TextSelection::new(s_u8, e_u8)
    })
}

/// Applies a canonical UTF-8 [`TextSelection`] onto a live `<input>` or `<textarea>`.
pub(crate) fn write_dom_control_selection(
    el: &web_sys::Element,
    value: &str,
    selection: TextSelection,
) {
    let clamped = selection.clamp(value);
    let (s_u8, e_u8) = clamped.ordered();
    let s_u16 = utf8_byte_to_utf16_offset(value, s_u8 as usize) as u32;
    let e_u16 = utf8_byte_to_utf16_offset(value, e_u8 as usize) as u32;
    let dir = if clamped.anchor > clamped.focus {
        "backward"
    } else {
        "forward"
    };
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        let _ = inp.set_selection_range_with_direction(s_u16, e_u16, dir);
    } else if let Some(ta) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        let _ = ta.set_selection_range_with_direction(s_u16, e_u16, dir);
    }
}

/// Shows a value that waited for the end of a composition.
pub(crate) fn write_value(
    fields: &Mutex<RichFields>,
    node: NodeId,
    el: &web_sys::Element,
    value: &str,
) -> bool {
    match lock(fields).get_mut(node) {
        Some(field) => field.show_late(value),
        None => write_dom_control_value(el, value),
    }
}

pub(crate) fn attach_root_listeners(
    ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
    sync_tracker: &Arc<Mutex<InputSyncTracker>>,
    mounted_nodes: &Arc<Mutex<HashSet<NodeId>>>,
    ime_guard: &Arc<ImeCompositionGuard>,
    rich_fields: &Arc<Mutex<RichFields>>,
) {
    let rich = Rich {
        fields: Arc::clone(rich_fields),
        tracker: Arc::clone(sync_tracker),
        ime: Arc::clone(ime_guard),
        sinks: ctx.sinks.clone(),
        stepped_at: Rc::new(Cell::new(f64::NEG_INFINITY)),
    };
    crate::rich::events::attach(ctx, &rich);
    let slot = TextInput::slot();
    let change_ev = TextInputEvent::Change.event_id();
    let submit_ev = TextInputEvent::Submit.event_id();
    let comp_start_ev = TextInputEvent::CompositionStart.event_id();
    let comp_update_ev = TextInputEvent::CompositionUpdate.event_id();
    let comp_end_ev = TextInputEvent::CompositionEnd.event_id();
    let sel_ev = TextInputEvent::SelectionChange.event_id();
    let rect_ev = TextInputEvent::SelectionRect.event_id();

    // The field an event is in: in a region, the one the user composes in.
    let field_of = {
        let (r, sinks) = (ctx.root.clone(), ctx.sinks.clone());
        let (mounted, rich) = (Arc::clone(mounted_nodes), rich.clone());
        move |ev: &web_sys::Event, event: EventId| {
            if rich.region_at(ev).is_some() {
                return rich.composes_in(ev, event == comp_start_ev);
            }
            let el = nativeview_backend_web::target_to_element(ev.target())?;
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let found = sinks.find(&chain, |st, id| {
                mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                    || st.listens_slot(slot, id, event)
            });
            found.cloned()
        }
    };

    // 1. `input` listener
    {
        let sinks = ctx.sinks.clone();
        let sync = Arc::clone(sync_tracker);
        let ime = Arc::clone(ime_guard);
        let field_of = field_of.clone();
        ctx.on_root("input", false, move |ev| {
            rich.browser_edited();
            if let Some(region) = rich.region_at(&ev) {
                return rich.settle_region(region);
            }
            let Some((id, target_el)) = field_of(&ev, change_ev) else {
                return;
            };
            if ime.is_composing_node(id) {
                return;
            }
            if lock(&rich.fields).get(id).is_some() {
                // The browser wrote it, because the event could not be canceled.
                rich.settle(id);
                return;
            }
            let value = read_dom_control_value(&target_el).unwrap_or_default();
            let live_sel = read_dom_control_selection(&target_el, &value);
            let mut tracker = sync.lock().unwrap_or_else(|e| e.into_inner());
            let changed = tracker.on_input_event(id, value, false);
            // Only a `Change` carries the selection; an unchanged value must leave the baseline
            // alone so the following `selectionchange`/`keyup` still reports the caret move.
            if changed.is_some()
                && let Some(sel) = live_sel
            {
                tracker.record_selection(id, sel);
            }
            drop(tracker);
            if let Some(changed) = changed {
                if let Some(sel) = live_sel {
                    sinks.emit(|q, sid, ts| {
                        q.push_text_change_with_selection(sid, id, ts, &changed, sel);
                    });
                } else {
                    sinks.emit(|q, sid, ts| q.push_text_change(sid, id, ts, &changed));
                }
            }
        });
    }

    // 2-4. `compositionstart` / `compositionupdate` / `compositionend`
    {
        let (sinks, ime, field_of) = (ctx.sinks.clone(), Arc::clone(ime_guard), field_of.clone());
        ctx.on_root("compositionstart", false, move |ev| {
            if let Some((id, _)) = field_of(&ev, comp_start_ev) {
                sinks.emit(|q, sid, ts| web_composition_start(&ime, sid, id, ts, q));
            }
        });
    }
    {
        let (sinks, ime, field_of) = (ctx.sinks.clone(), Arc::clone(ime_guard), field_of.clone());
        ctx.on_root("compositionupdate", false, move |ev| {
            if let Some((id, _)) = field_of(&ev, comp_update_ev) {
                let data = ev.dyn_ref::<web_sys::CompositionEvent>().and_then(web_sys::CompositionEvent::data).unwrap_or_default();
                sinks.emit(|q, sid, ts| web_composition_update(&ime, sid, id, ts, &data, q));
            }
        });
    }
    {
        let (sinks, sync, ime, fields, field_of) = (ctx.sinks.clone(), Arc::clone(sync_tracker), Arc::clone(ime_guard), Arc::clone(rich_fields), field_of.clone());
        ctx.on_root("compositionend", false, move |ev| {
            if let Some((id, target_el)) = field_of(&ev, comp_end_ev) {
                let committed = ev.dyn_ref::<web_sys::CompositionEvent>().and_then(web_sys::CompositionEvent::data).unwrap_or_default();
                let full = live_value(&fields, id, &target_el);
                let live_sel = live_selection(&fields, id, &target_el, &full);
                if let Some(field) = lock(&fields).get_mut(id) { field.adopt(&full); }
                sinks.emit(|q, sid, ts| {
                    let mut tracker = sync.lock().unwrap_or_else(|e| e.into_inner());
                    let replay = web_composition_end(&ime, &mut tracker, sid, id, ts, &committed, &full, live_sel, q);
                    let value = replay.value.as_deref();
                    let effective = value.unwrap_or(&full);
                    let written = value.is_some_and(|v| write_value(&fields, id, &target_el, v));
                    if let Some(sel) = replay.selection {
                        select(&fields, id, &target_el, effective, sel);
                    } else if written && let Some(actual) = live_selection(&fields, id, &target_el, effective) {
                        tracker.record_selection(id, actual);
                    }
                });
            }
        });
    }

    // 5. `submit`
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        ctx.on_root("submit", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let Some(&(id, _)) =
                sinks.find(&chain, |st, id| st.listens_slot(slot, id, submit_ev))
            else {
                return;
            };
            ev.prevent_default();
            let val = el
                .query_selector("input,textarea,select")
                .ok()
                .flatten()
                .and_then(|ctrl| read_dom_control_value(&ctrl))
                .or_else(|| read_dom_control_value(&el))
                .unwrap_or_default();
            sinks.emit(|q, sid, ts| q.push_submit(sid, id, ts, &val));
        });
    }

    // 6. Selection & geometry listeners (`select`, `keyup`, `mouseup`, `focusin` on the root;
    // capturing `scroll` on both root and document so descendant textareas and ancestor scroll
    // containers trigger rect updates; `resize` on window; `selectionchange` on the document).
    for (ev_name, target_kind, capture) in [
        ("select", 0u8, false),
        ("keyup", 0u8, false),
        ("mouseup", 0u8, false),
        ("focusin", 0u8, false),
        ("scroll", 0u8, true),
        ("scroll", 1u8, true),
        ("selectionchange", 1u8, false),
        ("resize", 2u8, false),
    ] {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let sync = Arc::clone(sync_tracker);
        let ime = Arc::clone(ime_guard);
        let fields = Arc::clone(rich_fields);
        let handler = move |ev: web_sys::Event| {
            let el = if target_kind != 0 || ev_name == "scroll" {
                nativeview_backend_web::root_active_element(&r)
            } else {
                nativeview_backend_web::target_to_element(ev.target())
            };
            let Some(el) = el else {
                return;
            };
            let target_hit = ANCESTOR_SCRATCH.with(|cell| {
                let mut chain = cell.borrow_mut();
                nativeview_backend_web::events::collect_ancestors_into(&el, &r, &mut chain);
                let hit = sinks
                    .find(&chain, |st, id| {
                        st.listens_slot(slot, id, sel_ev) || st.listens_slot(slot, id, rect_ev)
                    })
                    .map(|(id, target_el)| {
                        let wants_sel = sinks
                            .find(&chain, |st, nid| nid == *id && st.listens_slot(slot, nid, sel_ev))
                            .is_some();
                        let wants_rect = sinks
                            .find(&chain, |st, nid| nid == *id && st.listens_slot(slot, nid, rect_ev))
                            .is_some();
                        (*id, target_el.clone(), wants_sel, wants_rect)
                    });
                chain.clear();
                hit
            });
            let Some((id, target_el, wants_sel, wants_rect)) = target_hit else {
                return;
            };
            let composing = ime.is_composing_node(id);
            let val = live_value(&fields, id, &target_el);
            let Some(sel) = live_selection(&fields, id, &target_el, &val) else {
                return;
            };
            let emit_sel = if !composing && wants_sel && ev_name != "scroll" && ev_name != "resize" {
                sync.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .on_selection_event(id, sel, false)
            } else {
                None
            };
            let emit_rect = if wants_rect {
                let (lo, hi) = sel.ordered();
                let measured = sync
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .with_field_metrics(id, |metrics| {
                        crate::rect::measure_live_selection_rect(
                            &fields,
                            &r,
                            id,
                            &target_el,
                            &val,
                            (lo, hi),
                            metrics,
                            composing,
                            0,
                        )
                    });
                measured.filter(|rect| {
                    sync.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .should_emit_selection_rect(id, *rect)
                })
            } else {
                None
            };
            if emit_sel.is_some() || emit_rect.is_some() {
                sync.lock().unwrap_or_else(|e| e.into_inner()).bump_content_rev();
                sinks.emit(|q, sid, ts| {
                    if let Some(sel) = emit_sel {
                        q.push_selection_change(sid, id, ts, sel);
                    }
                    if let Some(rect) = emit_rect {
                        q.push_selection_rect(sid, id, ts, rect);
                    }
                });
            }
        };
        match target_kind {
            0 => ctx.on_root(ev_name, capture, handler),
            1 => ctx.on_document(ev_name, capture, handler),
            _ => {
                if let Some(win) = web_sys::window() {
                    ctx.on_target(win.into(), ev_name, capture, handler);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FocusedCommitSnapshot {
    node: NodeId,
    field_box: [u32; 4],
    surface_box: [u32; 4],
    scroll_x: i32,
    scroll_y: i32,
    client_w: i32,
    content_rev: u64,
    spans_raw: u32,
    composing: bool,
    plain_sel: Option<(u32, u32)>,
}

struct CachedFocusedTarget {
    root: web_sys::Element,
    active: web_sys::Element,
    node: NodeId,
    target_el: web_sys::Element,
}

#[inline]
fn dom_rect_bits(r: &web_sys::DomRect) -> [u32; 4] {
    [(r.left() as f32).to_bits(), (r.top() as f32).to_bits(), (r.width() as f32).to_bits(), (r.height() as f32).to_bits()]
}

#[inline]
fn read_plain_selection_u16(el: &web_sys::Element) -> Option<(u32, u32)> {
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        Some((inp.selection_start().ok().flatten()?, inp.selection_end().ok().flatten()?))
    } else if let Some(ta) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        Some((ta.selection_start().ok().flatten()?, ta.selection_end().ok().flatten()?))
    } else {
        None
    }
}

thread_local! {
    static ANCESTOR_SCRATCH: std::cell::RefCell<Vec<(NodeId, web_sys::Element)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static CACHED_FOCUSED_TARGET: std::cell::RefCell<Option<CachedFocusedTarget>> =
        const { std::cell::RefCell::new(None) };
    static FOCUSED_COMMIT_SNAPSHOT: std::cell::RefCell<Option<FocusedCommitSnapshot>> =
        const { std::cell::RefCell::new(None) };
    static RECT_QUERY_SCRATCH: std::cell::RefCell<
        Vec<(nativeview_abi::NodeId, nativeview_text_input::TextRectQuery, u32)>,
    > = const { std::cell::RefCell::new(Vec::new()) };
    static RECT_RESULT_SCRATCH: std::cell::RefCell<
        Vec<(nativeview_abi::NodeId, nativeview_text_input::TextSelectionRect)>,
    > = const { std::cell::RefCell::new(Vec::new()) };
}

/// Clears focused-element rect caches for `root` (or all surfaces when `root` is `None`) so
/// unmounted / detached DOM elements are never retained across surface teardown.
pub(crate) fn clear_focused_rect_caches(root: Option<&web_sys::Element>) {
    let cleared = CACHED_FOCUSED_TARGET.with(|cell| {
        let mut guard = cell.borrow_mut();
        let drop_it = match (root, guard.as_ref()) {
            (None, Some(_)) => true,
            (Some(r), Some(c)) => c.root == *r,
            _ => false,
        };
        if drop_it {
            *guard = None;
        }
        drop_it || root.is_none()
    });
    if cleared {
        FOCUSED_COMMIT_SNAPSHOT.with(|c| *c.borrow_mut() = None);
    }
}

/// Clears cached focused-element state if it currently references `node`.
pub(crate) fn clear_focused_rect_cache_for(node: NodeId) {
    CACHED_FOCUSED_TARGET.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.as_ref().is_some_and(|c| c.node == node) {
            *guard = None;
        }
    });
    FOCUSED_COMMIT_SNAPSHOT.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.as_ref().is_some_and(|s| s.node == node) {
            *guard = None;
        }
    });
}

/// Flushes queued explicit `rect_query_gen` requests AND refreshes the currently focused field's
/// live `SelectionRect` after DOM reconciliation (so reflow, ancestor movement, and programmatic
/// typography/padding commits update anchored popovers cleanly). Reuses thread-local scratch
/// buffers and skips `live_value` reads on unchanged focused commits for zero steady-state allocs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flush_after_live_commit(
    sync_tracker: &Mutex<InputSyncTracker>,
    ime_guard: &ImeCompositionGuard,
    rich_fields: &Mutex<RichFields>,
    root: &web_sys::Element,
    sinks: &nativeview_backend_web::WebRootEventSinks,
    store: &nativeview_store::NodeStore,
    live: &nativeview_abi::hash::HashMap<nativeview_abi::NodeId, web_sys::Element>,
) {
    let has_queries = sync_tracker
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .has_pending_rect_queries();
    let slot = TextInput::slot();
    let rect_ev = TextInputEvent::SelectionRect.event_id();
    let has_rect_subscribers = sinks.state().borrow().has_active_slot_event(slot, rect_ev);
    if !has_queries && !has_rect_subscribers {
        return;
    }
    RECT_QUERY_SCRATCH.with(|q_cell| {
        RECT_RESULT_SCRATCH.with(|r_cell| {
            let mut queries = q_cell.borrow_mut();
            let mut results = r_cell.borrow_mut();
            queries.clear();
            results.clear();
            if has_queries {
                sync_tracker
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take_pending_rect_queries(&mut queries);
            }

            for &(node, query, query_gen) in queries.iter() {
                let Some(el) = live.get(&node) else {
                    continue;
                };
                let val = live_value(rich_fields, node, el);
                let range = match query {
                    nativeview_text_input::TextRectQuery::LiveSelection => {
                        if let Some(sel) = live_selection(rich_fields, node, el, &val) {
                            sel.ordered()
                        } else if let Some(ti) = store.try_row::<TextInput>(node) {
                            if ti.selection_gen() != 0 {
                                nativeview_text_input::TextSelection::new(
                                    ti.selection_start(),
                                    ti.selection_end(),
                                )
                                .clamp(&val)
                                .ordered()
                            } else {
                                let end = val.len() as u32;
                                (end, end)
                            }
                        } else {
                            let end = val.len() as u32;
                            (end, end)
                        }
                    }
                    nativeview_text_input::TextRectQuery::Caret(off) => (off, off),
                    nativeview_text_input::TextRectQuery::Range { start, end } => (start, end),
                };
                let composing = ime_guard.is_composing_node(node);
                let measured = sync_tracker.lock().unwrap_or_else(|e| e.into_inner()).with_field_metrics(node, |metrics| {
                    crate::rect::measure_live_selection_rect(rich_fields, root, node, el, &val, range, metrics, composing, query_gen)
                });
                if let Some(rect) = measured {
                    results.push((node, rect));
                }
            }

            // Refresh live rect of the currently focused input on layout/style/ancestor reflows.
            if has_rect_subscribers {
                if let Some(active) = nativeview_backend_web::root_active_element(root) {
                    let cached = CACHED_FOCUSED_TARGET.with(|cell| {
                        let c = cell.borrow();
                        let hit = c.as_ref().filter(|e| {
                            e.root == *root
                                && e.active == active
                                && live.get(&e.node).is_some_and(|el| *el == e.target_el)
                                && sinks.state().borrow().listens_slot(slot, e.node, rect_ev)
                        })?;
                        Some((hit.node, hit.target_el.clone()))
                    });
                    let focused = cached.or_else(|| {
                        let resolved = ANCESTOR_SCRATCH.with(|cell| {
                            let mut chain = cell.borrow_mut();
                            nativeview_backend_web::events::collect_ancestors_into(&active, root, &mut chain);
                            let hit = sinks
                                .find(&chain, |st, id| st.listens_slot(slot, id, rect_ev))
                                .map(|&(fid, ref el)| (fid, el.clone()));
                            chain.clear();
                            hit
                        });
                        CACHED_FOCUSED_TARGET.with(|cell| {
                            *cell.borrow_mut() = resolved.as_ref().map(|(node, target_el)| CachedFocusedTarget {
                                root: root.clone(), active: active.clone(), node: *node, target_el: target_el.clone(),
                            });
                        });
                        resolved
                    });
                    if let Some((fid, target_el)) = focused {
                        let composing = ime_guard.is_composing_node(fid);
                        let (content_rev, has_prev) = {
                            let t = sync_tracker.lock().unwrap_or_else(|e| e.into_inner());
                            (t.content_rev(), t.has_last_emitted_rect(fid))
                        };
                        let spans_raw = store.try_row::<TextInput>(fid).map_or(0, |ti| ti.spans().raw());
                        let plain_sel = read_plain_selection_u16(&target_el);
                        let snap = FocusedCommitSnapshot {
                            node: fid,
                            field_box: dom_rect_bits(&target_el.get_bounding_client_rect()),
                            surface_box: dom_rect_bits(&root.get_bounding_client_rect()),
                            scroll_x: target_el.scroll_left(),
                            scroll_y: target_el.scroll_top(),
                            client_w: target_el.client_width(),
                            content_rev,
                            spans_raw,
                            composing,
                            plain_sel,
                        };
                        let skip_measure = has_prev
                            && (plain_sel.is_some() || !composing)
                            && FOCUSED_COMMIT_SNAPSHOT.with(|c| *c.borrow() == Some(snap));
                        if !skip_measure {
                            let val = live_value(rich_fields, fid, &target_el);
                            if let Some(sel) = live_selection(rich_fields, fid, &target_el, &val) {
                                let measured = sync_tracker.lock().unwrap_or_else(|e| e.into_inner()).with_field_metrics(fid, |metrics| {
                                    crate::rect::measure_live_selection_rect(rich_fields, root, fid, &target_el, &val, sel.ordered(), metrics, composing, 0)
                                });
                                if let Some(rect) = measured && sync_tracker.lock().unwrap_or_else(|e| e.into_inner()).should_emit_selection_rect(fid, rect) {
                                    results.push((fid, rect));
                                }
                                FOCUSED_COMMIT_SNAPSHOT.with(|c| *c.borrow_mut() = Some(snap));
                            }
                        }
                    }
                } else {
                    CACHED_FOCUSED_TARGET.with(|c| *c.borrow_mut() = None);
                }
            }

            if !results.is_empty() {
                sinks.emit(|q, sid, ts| {
                    for &(node, rect) in results.iter() {
                        q.push_selection_rect(sid, node, ts, rect);
                    }
                });
            }
            queries.clear();
            results.clear();
        });
    });
}

/// Runs single-line `Enter` submit AFTER the app's `KeyDown` ran without calling
/// `EventCx::prevent_default()`, leaving `Shift+Enter` and IME composition untouched.
pub(crate) fn handle_key_after_app(
    ctx: &mut nativeview_backend_web::WebKeyBeforeAppCtx<'_>,
    fields: &Mutex<RichFields>,
    sync_tracker: &Mutex<InputSyncTracker>,
) -> bool {
    let flags = ctx.down.flags();
    if ctx.down.key != "Enter" || ctx.down.is_composing || flags.meta() || flags.ctrl() || flags.alt() || flags.shift() {
        return false;
    }
    let Some(target_el) = ctx.target else { return false; };
    // The app answers inside `emit` and writes the field, so nothing may be locked by then.
    let rich_line = lock(fields).line_of(target_el);
    if rich_line.is_none() && target_el.dyn_ref::<web_sys::HtmlInputElement>().is_none() {
        return false;
    }
    let (slot, submit_ev) = (TextInput::slot(), TextInputEvent::Submit.event_id());
    let blur_id = {
        let tracker = sync_tracker.lock().unwrap_or_else(|e| e.into_inner());
        ctx.chain.iter().find_map(|&(id, _)| tracker.blur_on_submit(id).then_some(id))
    };
    let listens = ctx.sinks.find(ctx.chain, |st, id| st.listens_slot(slot, id, submit_ev));
    if listens.is_none() && blur_id.is_none() {
        return false;
    }
    ctx.ev.prevent_default();
    if let Some(&(submit_id, _)) = listens {
        let value = rich_line.or_else(|| read_dom_control_value(target_el)).unwrap_or_default();
        ctx.sinks.emit(|q, sid, ts| q.push_submit(sid, submit_id, ts, &value));
    }
    // Blur after submit only if the field still wants blur_on_submit and still holds DOM focus.
    if let Some(bid) = blur_id
        && sync_tracker.lock().unwrap_or_else(|e| e.into_inner()).blur_on_submit(bid)
        && target_el.is_connected()
        && target_el.owner_document().and_then(|d| d.active_element()).is_some_and(|a| a.is_same_node(Some(target_el)))
        && let Some(html) = target_el.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html.blur();
    }
    true
}
