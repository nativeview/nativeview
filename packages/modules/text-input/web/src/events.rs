//! Live `wasm32` root DOM listener attachment (`input`, capture `scroll`, `composition*`,
//! `submit`) and single-line `Enter` submit handling for [`crate::TextInputWebSystem`].

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashSet;
use nativeview_abi::NodeId;
use nativeview_store::NvTable;
use nativeview_text_input::{
    utf16_offset_to_utf8_byte, utf8_byte_to_utf16_offset, TextInput, TextInputEvent,
    TextInputEventBufExt, TextSelection,
};
use wasm_bindgen::JsCast;

use crate::spans::SpanBackdropStore;
use crate::sync::{
    read_dom_control_value, web_composition_end, web_composition_start, web_composition_update,
    write_dom_control_value, CompositionEndReplay, ImeCompositionGuard, InputSyncTracker,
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

pub(crate) fn attach_root_listeners(
    ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
    sync_tracker: &Arc<Mutex<InputSyncTracker>>,
    mounted_nodes: &Arc<Mutex<HashSet<NodeId>>>,
    ime_guard: &Arc<ImeCompositionGuard>,
    backdrop_store: &Arc<Mutex<SpanBackdropStore>>,
) {
    let slot = TextInput::slot();
    let change_ev = TextInputEvent::Change.event_id();
    let submit_ev = TextInputEvent::Submit.event_id();
    let comp_start_ev = TextInputEvent::CompositionStart.event_id();
    let comp_update_ev = TextInputEvent::CompositionUpdate.event_id();
    let comp_end_ev = TextInputEvent::CompositionEnd.event_id();
    let sel_ev = TextInputEvent::SelectionChange.event_id();

    // 1. `input` listener
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let sync = Arc::clone(sync_tracker);
        let mounted = Arc::clone(mounted_nodes);
        let ime = Arc::clone(ime_guard);
        let backdrops = Arc::clone(backdrop_store);
        ctx.on_root("input", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                    || st.listens_slot(slot, id, change_ev)
            }) else {
                return;
            };
            if ime.is_composing_node(*id) {
                return;
            }
            backdrops.lock().unwrap_or_else(|e| e.into_inner()).sync_scroll(*id, target_el);
            let value = read_dom_control_value(target_el).unwrap_or_default();
            let live_sel = read_dom_control_selection(target_el, &value);
            let mut tracker = sync.lock().unwrap_or_else(|e| e.into_inner());
            let changed = tracker.on_input_event(*id, value, false);
            // Only a `Change` carries the selection; an unchanged value must leave the baseline
            // alone so the following `selectionchange`/`keyup` still reports the caret move.
            if changed.is_some()
                && let Some(sel) = live_sel
            {
                tracker.record_selection(*id, sel);
            }
            drop(tracker);
            if let Some(changed) = changed {
                if let Some(sel) = live_sel {
                    sinks.emit(|q, sid, ts| {
                        q.push_text_change_with_selection(sid, *id, ts, &changed, sel);
                    });
                } else {
                    sinks.emit(|q, sid, ts| q.push_text_change(sid, *id, ts, &changed));
                }
            }
        });
    }

    // 1b. capture `scroll` listener to keep span backdrops scroll-aligned with `<input>`/`<textarea>`
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let mounted = Arc::clone(mounted_nodes);
        let backdrops = Arc::clone(backdrop_store);
        ctx.on_root("scroll", true, move |ev| {
            let guard = backdrops.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return;
            }
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            if let Some((id, target_el)) = sinks.find(&chain, |_st, id| {
                mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
            }) {
                guard.sync_scroll(*id, target_el);
            }
        });
    }

    // 2. `compositionstart`
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let mounted = Arc::clone(mounted_nodes);
        let ime = Arc::clone(ime_guard);
        let backdrops = Arc::clone(backdrop_store);
        ctx.on_root("compositionstart", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            if let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                    || st.listens_slot(slot, id, comp_start_ev)
            }) {
                backdrops
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .set_composing(*id, Some(target_el), true);
                sinks.emit(|q, sid, ts| web_composition_start(&ime, sid, *id, ts, q));
            }
        });
    }

    // 3. `compositionupdate`
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let mounted = Arc::clone(mounted_nodes);
        let ime = Arc::clone(ime_guard);
        let backdrops = Arc::clone(backdrop_store);
        ctx.on_root("compositionupdate", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            if let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                    || st.listens_slot(slot, id, comp_update_ev)
            }) {
                backdrops
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .set_composing(*id, Some(target_el), true);
                let data = ev
                    .dyn_ref::<web_sys::CompositionEvent>()
                    .and_then(web_sys::CompositionEvent::data)
                    .unwrap_or_default();
                sinks.emit(|q, sid, ts| web_composition_update(&ime, sid, *id, ts, &data, q));
            }
        });
    }

    // 4. `compositionend`
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let sync = Arc::clone(sync_tracker);
        let mounted = Arc::clone(mounted_nodes);
        let ime = Arc::clone(ime_guard);
        let backdrops = Arc::clone(backdrop_store);
        ctx.on_root("compositionend", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            if let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                    || st.listens_slot(slot, id, comp_end_ev)
            }) {
                backdrops
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .set_composing(*id, Some(target_el), false);
                let committed = ev
                    .dyn_ref::<web_sys::CompositionEvent>()
                    .and_then(web_sys::CompositionEvent::data)
                    .unwrap_or_default();
                let full = read_dom_control_value(target_el).unwrap_or_default();
                let live_sel = read_dom_control_selection(target_el, &full);
                let mut replay = CompositionEndReplay::default();
                sinks.emit(|q, sid, ts| {
                    let mut tracker = sync.lock().unwrap_or_else(|e| e.into_inner());
                    replay = web_composition_end(
                        &ime,
                        &mut tracker,
                        sid,
                        *id,
                        ts,
                        &committed,
                        &full,
                        live_sel,
                        q,
                    );
                });
                let effective = replay.value.as_deref().unwrap_or(&full);
                let value_written = replay
                    .value
                    .as_deref()
                    .is_some_and(|v| write_dom_control_value(target_el, v));
                if let Some(sel) = replay.selection {
                    write_dom_control_selection(target_el, effective, sel);
                } else if value_written
                    && let Some(actual) = read_dom_control_selection(target_el, effective)
                {
                    sync.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record_selection(*id, actual);
                }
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

    // 6. Selection listeners (`select`, `keyup`, `mouseup` on the root; `selectionchange` on the
    // document). WebKit fires text-control `selectionchange` only at the document
    // (`target === document`) and a document listener sees Shadow DOM targets retargeted to the
    // host, so it resolves the focused control of the root's tree instead: user-driven selection
    // changes only happen on the focused control.
    for (ev_name, on_document) in [
        ("select", false),
        ("keyup", false),
        ("mouseup", false),
        ("selectionchange", true),
    ] {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let sync = Arc::clone(sync_tracker);
        let ime = Arc::clone(ime_guard);
        let handler = move |ev: web_sys::Event| {
            let el = if on_document {
                nativeview_backend_web::root_active_element(&r)
            } else {
                nativeview_backend_web::target_to_element(ev.target())
            };
            let Some(el) = el else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let Some((id, target_el)) =
                sinks.find(&chain, |st, id| st.listens_slot(slot, id, sel_ev))
            else {
                return;
            };
            if ime.is_composing_node(*id) {
                return;
            }
            let val = read_dom_control_value(target_el).unwrap_or_default();
            let Some(sel) = read_dom_control_selection(target_el, &val) else {
                return;
            };
            let emit_sel = sync
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .on_selection_event(*id, sel, false);
            if let Some(sel) = emit_sel {
                sinks.emit(|q, sid, ts| q.push_selection_change(sid, *id, ts, sel));
            }
        };
        if on_document {
            ctx.on_document(ev_name, false, handler);
        } else {
            ctx.on_root(ev_name, false, handler);
        }
    }
}

pub(crate) fn handle_key_before_app(ctx: &mut nativeview_backend_web::WebKeyBeforeAppCtx<'_>) -> bool {
    let flags = ctx.down.flags();
    let command = flags.meta() || flags.ctrl() || flags.alt();
    let slot = TextInput::slot();
    let submit_ev = TextInputEvent::Submit.event_id();
    if ctx.down.key == "Enter"
        && !command
        && !ctx.down.is_composing
        && let Some(target_el) = ctx.target
        && target_el.dyn_ref::<web_sys::HtmlInputElement>().is_some()
        && let Some(&(submit_id, _)) = ctx
            .sinks
            .find(ctx.chain, |st, id| st.listens_slot(slot, id, submit_ev))
    {
        ctx.ev.prevent_default();
        let value = read_dom_control_value(target_el).unwrap_or_default();
        ctx.sinks
            .emit(|q, sid, ts| q.push_submit(sid, submit_id, ts, &value));
        return true;
    }
    false
}
