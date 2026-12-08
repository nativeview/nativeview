//! Live `wasm32` root DOM listener attachment (`input`, capture `scroll`, `composition*`,
//! `submit`) and single-line `Enter` submit handling for [`crate::TextInputWebSystem`].

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashSet;
use nativeview_abi::NodeId;
use nativeview_store::NvTable;
use nativeview_text_input::{TextInput, TextInputEvent, TextInputEventBufExt};
use wasm_bindgen::JsCast;

use crate::spans::SpanBackdropStore;
use crate::sync::{
    read_dom_control_value, web_composition_end, web_composition_start, web_composition_update,
    ImeCompositionGuard, InputSyncTracker,
};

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

    // 1. `input` listener
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let sync = Arc::clone(sync_tracker);
        let mounted = Arc::clone(mounted_nodes);
        let ime = Arc::clone(ime_guard);
        let backdrops = Arc::clone(backdrop_store);
        ctx.on_root("input", false, move |ev| {
            if ime.should_suppress_input() {
                return;
            }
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
            backdrops.lock().unwrap_or_else(|e| e.into_inner()).sync_scroll(*id, target_el);
            let value = read_dom_control_value(target_el).unwrap_or_default();
            let changed = sync
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .on_input_event(*id, value, false);
            if let Some(changed) = changed {
                sinks.emit(|q, sid, ts| q.push_text_change(sid, *id, ts, &changed));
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
                sinks.emit(|q, sid, ts| {
                    let mut tracker = sync.lock().unwrap_or_else(|e| e.into_inner());
                    web_composition_end(
                        &ime,
                        &mut tracker,
                        sid,
                        *id,
                        ts,
                        &committed,
                        full,
                        q,
                    );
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
