//! Live `wasm32` DOM in-place button patching and lazy root click/keydown listeners for
//! [`crate::StepperWebSystem`].

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_stepper::{
    Stepper, StepperEvent, StepperEventBufExt, resolve_stepper_nav_key, step_stepper_value,
};
use nativeview_store::{NodeId, NodeStore};
use wasm_bindgen::JsCast;

use crate::{
    CommittedStepperState, CoreStepperAttrs, resolve_stepper_state, should_sync_retagged_stepper,
    write_stepper_buttons_html,
};

pub(crate) fn patch_stepper_in_place(el: &web_sys::Element, state: CommittedStepperState) -> bool {
    let children = el.children();
    if children.length() != 2 {
        return false;
    }
    let Some(dec_el) = children.item(0) else {
        return false;
    };
    let Some(inc_el) = children.item(1) else {
        return false;
    };
    if dec_el.get_attribute("data-nv-stepper-op").as_deref() != Some("dec")
        || inc_el.get_attribute("data-nv-stepper-op").as_deref() != Some("inc")
    {
        return false;
    }
    let sync_btn = |btn_el: &web_sys::Element, is_disabled: bool| {
        if is_disabled {
            let _ = btn_el.set_attribute("disabled", "");
        } else {
            let _ = btn_el.remove_attribute("disabled");
        }
        if let Some(btn) = btn_el.dyn_ref::<web_sys::HtmlButtonElement>()
            && btn.disabled() != is_disabled
        {
            btn.set_disabled(is_disabled);
        }
        match state.button_tab_index {
            Some(ti) => {
                let _ = btn_el.set_attribute("tabindex", &ti.to_string());
            }
            None => {
                let _ = btn_el.remove_attribute("tabindex");
            }
        }
    };

    // Enable any button transitioning to enabled BEFORE moving focus so direct `min -> max`
    // (`End`) or `max -> min` (`Home`) jumps can focus the opposite button while enabled
    // (calling `.focus()` on a still-disabled `<button>` is a browser no-op).
    if !state.dec_disabled {
        sync_btn(&dec_el, false);
    }
    if !state.inc_disabled {
        sync_btn(&inc_el, false);
    }

    // Preserve keyboard focus when a boundary disables the currently focused button by moving
    // focus to the opposite still-enabled button before disabling it (supports Shadow DOM roots).
    let active_el = el
        .get_root_node()
        .dyn_ref::<web_sys::ShadowRoot>()
        .and_then(|sr| sr.active_element())
        .or_else(|| el.owner_document().and_then(|d| d.active_element()));
    if let Some(active) = active_el.as_ref() {
        let dec_focused = active.is_same_node(Some(dec_el.as_ref()));
        let inc_focused = active.is_same_node(Some(inc_el.as_ref()));
        if dec_focused && state.dec_disabled && !state.inc_disabled {
            if let Some(inc_html) = inc_el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = inc_html.focus();
            }
        } else if inc_focused && state.inc_disabled && !state.dec_disabled
            && let Some(dec_html) = dec_el.dyn_ref::<web_sys::HtmlElement>()
        {
            let _ = dec_html.focus();
        }
    }

    if state.dec_disabled {
        sync_btn(&dec_el, true);
    }
    if state.inc_disabled {
        sync_btn(&inc_el, true);
    }
    true
}

fn emit_stepper_value(
    sinks: &nativeview_backend_web::WebRootEventSinks,
    chain: &[(NodeId, web_sys::Element)],
    next: f32,
) {
    if let Some(&(id, _)) =
        sinks.find(chain, |st, n| st.listens::<Stepper>(n, StepperEvent::Change))
    {
        sinks.emit(|q, sid, ts| q.push_stepper_change(sid, id, ts, next));
    }
    if let Some(&(id, _)) =
        sinks.find(chain, |st, n| st.listens::<Stepper>(n, StepperEvent::Commit))
    {
        sinks.emit(|q, sid, ts| q.push_stepper_commit(sid, id, ts, next));
    }
}

pub(crate) fn sync_root_listeners(
    committed_states: &Arc<Mutex<HashMap<NodeId, CommittedStepperState>>>,
    ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
) {
    let has_active = !committed_states
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty();
    if !has_active {
        ctx.detach();
        return;
    }
    if ctx.is_attached() {
        return;
    }

    // Pointer / native button click on `<button data-nv-stepper-op="dec|inc">`.
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(committed_states);
        ctx.on_root("click", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let Ok(Some(btn)) = el.closest("button[data-nv-stepper-op]") else {
                return;
            };
            let Ok(Some(group)) = btn.closest("[data-nv-stepper]") else {
                return;
            };
            let delta = match btn.get_attribute("data-nv-stepper-op").as_deref() {
                Some("dec") => -1,
                Some("inc") => 1,
                _ => return,
            };
            let chain = nativeview_backend_web::collect_ancestors(&group, &r);
            let Some(&(target_id, _)) = chain.first() else {
                return;
            };
            let Some(state) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
                .copied()
            else {
                return;
            };
            if state.disabled {
                return;
            }
            if let Some(next) = step_stepper_value(
                state.value,
                state.min,
                state.max,
                state.step,
                state.wraps,
                delta,
            ) {
                emit_stepper_value(&sinks, &chain, next);
            }
        });
    }

    // RTL-aware keyboard stepping (ArrowUp/ArrowRight/ArrowDown/ArrowLeft/Home/End).
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(committed_states);
        ctx.on_root("keydown", false, move |ev| {
            let Some(kev) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
                return;
            };
            if kev.is_composing() || kev.meta_key() || kev.ctrl_key() || kev.alt_key() {
                return;
            }
            let key = kev.key();
            if !matches!(
                key.as_str(),
                "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
            ) {
                return;
            }
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let Ok(Some(group)) = el.closest("[data-nv-stepper]") else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&group, &r);
            let Some(&(target_id, _)) = chain.first() else {
                return;
            };
            let Some(state) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
                .copied()
            else {
                return;
            };
            if state.disabled {
                return;
            }
            kev.prevent_default();
            let eff_rtl = group.matches(":dir(rtl)").unwrap_or(state.is_rtl);
            if let Some(next) = resolve_stepper_nav_key(
                &key,
                state.value,
                state.min,
                state.max,
                state.step,
                state.wraps,
                eff_rtl,
            ) {
                emit_stepper_value(&sinks, &chain, next);
            }
        });
    }
}

pub(crate) fn sync_retagged_element(
    committed_states: &Arc<Mutex<HashMap<NodeId, CommittedStepperState>>>,
    store: &NodeStore,
    node: NodeId,
    el: &web_sys::Element,
) {
    if !should_sync_retagged_stepper(store, node, &el.tag_name()) {
        committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
        return;
    }
    if let Some(row) = store.try_row::<Stepper>(node) {
        let core = CoreStepperAttrs::resolve(store, node, row.disabled());
        let st = resolve_stepper_state(store, node, &row, &core);
        committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(node, st);
        if !patch_stepper_in_place(el, st) {
            let mut html = String::new();
            write_stepper_buttons_html(st, &mut html);
            el.set_inner_html(&html);
        }
    }
}
