//! Live `wasm32` DOM in-place button patching and lazy root click/keydown listeners for
//! [`crate::StepperWebSystem`].
//!
//! The two `<button>`s are the plugin's own inner HTML (`write_stepper_buttons_html`): child 0
//! decrements, child 1 increments; nothing is read back from them ([INV:web-no-dom-readback]).

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_stepper::{
    Stepper, StepperEvent, StepperEventBufExt, resolve_stepper_nav_key, step_stepper_value,
};
use nativeview_store::{NodeId, NodeStore};
use wasm_bindgen::JsCast;

use crate::{
    CommittedStepperState, CoreStepperAttrs, resolve_stepper_state, should_sync_retagged_stepper,
};

/// Patches the buttons `write_stepper_buttons_html` rendered to `state` (the caller,
/// [`nativeview_backend_web::WebSystemCommitCtx::patch_inner_html`], only runs it while they are
/// mounted unchanged).
pub(crate) fn patch_stepper_in_place(el: &web_sys::Element, state: CommittedStepperState) {
    let children = el.children();
    let (Some(dec_el), Some(inc_el)) = (children.item(0), children.item(1)) else {
        return;
    };
    let sync_btn = |btn_el: &web_sys::Element, is_disabled: bool| {
        if is_disabled {
            let _ = btn_el.set_attribute("disabled", "");
        } else {
            let _ = btn_el.remove_attribute("disabled");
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
    if let Some(active) = nativeview_backend_web::root_active_element(el) {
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
}

/// The standalone stepper an event inside it targets: its ancestor chain (`chain[0]` is the
/// stepper), committed state, and the step of the button containing the target (`-1` for the
/// decrement button, `1` for the increment button, `0` elsewhere).
fn stepper_target(
    committed: &Mutex<HashMap<NodeId, CommittedStepperState>>,
    ev: &web_sys::Event,
    root: &web_sys::Element,
) -> Option<(Vec<(NodeId, web_sys::Element)>, CommittedStepperState, i32)> {
    let el = nativeview_backend_web::target_to_element(ev.target())?;
    let chain = nativeview_backend_web::collect_ancestors(&el, root);
    let (id, group) = chain.first()?;
    let state = committed.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied()?;
    let delta = match nativeview_backend_web::owned_child_index(group, &el) {
        Some(0) => -1,
        Some(1) => 1,
        _ => 0,
    };
    Some((chain, state, delta))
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

    // Pointer / native button click on the decrement or increment button.
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(committed_states);
        ctx.on_root("click", false, move |ev| {
            let Some((chain, state, delta)) = stepper_target(&committed, &ev, &r) else {
                return;
            };
            if delta == 0 || state.disabled {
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
            let Some((chain, state, _)) = stepper_target(&committed, &ev, &r) else {
                return;
            };
            if state.disabled {
                return;
            }
            kev.prevent_default();
            let eff_rtl = chain[0].1.matches(":dir(rtl)").unwrap_or(state.is_rtl);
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

/// A retagged element already holds the replayed buttons (the inner HTML mirror is kept exact by
/// `patch_inner_html`), so only the committed state is refreshed.
pub(crate) fn sync_retagged_element(
    committed_states: &Arc<Mutex<HashMap<NodeId, CommittedStepperState>>>,
    store: &NodeStore,
    node: NodeId,
    tag: &str,
) {
    let mut committed = committed_states.lock().unwrap_or_else(|e| e.into_inner());
    match store.try_row::<Stepper>(node) {
        Some(row) if should_sync_retagged_stepper(store, node, tag) => {
            let core = CoreStepperAttrs::resolve(store, node, row.disabled());
            committed.insert(node, resolve_stepper_state(store, node, &row, &core));
        }
        _ => {
            committed.remove(&node);
        }
    }
}
