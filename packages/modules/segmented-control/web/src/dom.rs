//! Live `wasm32` DOM in-place segment patching, focus management, and lazy root listeners for
//! [`crate::SegmentedControlWebSystem`].
//!
//! The segment `<button>`s are the plugin's own inner HTML (`write_segments_html`): child `i` is
//! segment `i`, and everything else about a segment comes from the committed Rust state, never
//! from attributes read back from the buttons ([INV:web-no-dom-readback]).

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_segmented_control::{
    SegmentedControl, SegmentedControlEvent, SegmentedControlEventBufExt, resolve_segment_nav_key,
};
use nativeview_store::{NodeId, NodeStore};
use wasm_bindgen::JsCast;

use crate::{
    CommittedSegmentedState, CoreSegmentedAttrs, resolve_clicked_segment_index,
    resolve_segmented_state, should_sync_retagged_segmented_control,
};

pub(crate) fn element_contains_active_focus(el: &web_sys::Element) -> bool {
    el.owner_document()
        .and_then(|d| d.active_element())
        .is_some_and(|active| el.contains(Some(active.as_ref())))
}

pub(crate) fn focus_segment_button(el: &web_sys::Element, idx: Option<usize>) {
    let Some(target) = idx.and_then(|i| el.children().item(i as u32)) else {
        return;
    };
    let already = el
        .owner_document()
        .and_then(|d| d.active_element())
        .is_some_and(|a| a.is_same_node(Some(target.as_ref())));
    if !already
        && let Some(html_el) = target.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html_el.focus();
    }
}

/// Patches the segment buttons `write_segments_html` rendered for the same segments to `state`
/// (the caller, [`nativeview_backend_web::WebSystemCommitCtx::patch_inner_html`], only runs it
/// while they are mounted unchanged).
pub(crate) fn patch_segments_in_place(el: &web_sys::Element, state: CommittedSegmentedState) {
    let children = el.children();
    for i in 0..state.segment_count {
        let Some(child) = children.item(i as u32) else {
            return;
        };
        let is_selected = state.selected_index == Some(i);
        let is_disabled = state.disabled || (state.disabled_mask & (1u32 << i)) != 0;
        let tab_idx = if state.tab_stop == Some(i) {
            state.active_tab_index.unwrap_or(-1)
        } else {
            -1
        };
        let _ = child.set_attribute("aria-checked", if is_selected { "true" } else { "false" });
        let _ = child.set_attribute("tabindex", &tab_idx.to_string());
        if is_selected {
            let _ = child.set_attribute("data-nv-seg-selected", "true");
        } else {
            let _ = child.remove_attribute("data-nv-seg-selected");
        }
        if is_disabled {
            let _ = child.set_attribute("disabled", "");
        } else {
            let _ = child.remove_attribute("disabled");
        }
    }
}

/// The standalone segmented control an event inside it targets: its ancestor chain (`chain[0]` is
/// the control), committed state, and the index of the segment button containing the target.
fn segment_target(
    committed: &Mutex<HashMap<NodeId, CommittedSegmentedState>>,
    ev: &web_sys::Event,
    root: &web_sys::Element,
) -> Option<(Vec<(NodeId, web_sys::Element)>, CommittedSegmentedState, Option<usize>)> {
    let el = nativeview_backend_web::target_to_element(ev.target())?;
    let chain = nativeview_backend_web::collect_ancestors(&el, root);
    let (id, group) = chain.first()?;
    let state = committed.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied()?;
    let segment = nativeview_backend_web::owned_child_index(group, &el).filter(|&i| i < state.segment_count);
    Some((chain, state, segment))
}

fn emit_change(sinks: &nativeview_backend_web::WebRootEventSinks, chain: &[(NodeId, web_sys::Element)], idx: usize) -> bool {
    let Some(&(listener_id, _)) =
        sinks.find(chain, |st, n| st.listens::<SegmentedControl>(n, SegmentedControlEvent::Change))
    else {
        return false;
    };
    sinks.emit(|q, sid, ts| q.push_segmented_control_change(sid, listener_id, ts, Some(idx)));
    true
}

pub(crate) fn sync_root_listeners(
    committed_states: &Arc<Mutex<HashMap<NodeId, CommittedSegmentedState>>>,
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

    // Pointer click on a segment button.
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(committed_states);
        ctx.on_root("click", false, move |ev| {
            let Some((chain, state, Some(segment))) = segment_target(&committed, &ev, &r) else {
                return;
            };
            if let Some(idx) = resolve_clicked_segment_index(
                segment,
                state.segment_count,
                state.disabled_mask,
                state.disabled,
                state.selected_index,
            ) {
                emit_change(&sinks, &chain, idx);
            }
        });
    }

    // Keyboard navigation (RTL-aware ArrowLeft/ArrowRight/Home/End + Space/Enter).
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
            let Some((chain, state, focused_idx)) = segment_target(&committed, &ev, &r) else {
                return;
            };
            if state.disabled {
                return;
            }
            let key = kev.key();
            let next_idx = match key.as_str() {
                " " | "Enter" => focused_idx.filter(|&i| {
                    (state.disabled_mask & (1u32 << i)) == 0 && state.selected_index != Some(i)
                }),
                "ArrowLeft" | "ArrowRight" | "Home" | "End" => resolve_segment_nav_key(
                    &key,
                    focused_idx.or(state.selected_index),
                    state.disabled_mask,
                    state.segment_count,
                    state.is_rtl,
                )
                .filter(|&i| state.selected_index != Some(i)),
                _ => return,
            };
            kev.prevent_default();
            let Some(idx) = next_idx else {
                return;
            };
            if emit_change(&sinks, &chain, idx)
                && let Some(updated) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&chain[0].0)
                    .copied()
            {
                focus_segment_button(&chain[0].1, updated.tab_stop);
            }
        });
    }
}

/// A retagged element already holds the replayed segment buttons (the inner HTML mirror is kept
/// exact by `patch_inner_html`), so only the committed state is refreshed.
pub(crate) fn sync_retagged_element(
    committed_states: &Arc<Mutex<HashMap<NodeId, CommittedSegmentedState>>>,
    store: &NodeStore,
    node: NodeId,
    tag: &str,
) {
    let mut committed = committed_states.lock().unwrap_or_else(|e| e.into_inner());
    match store.try_row::<SegmentedControl>(node) {
        Some(row) if should_sync_retagged_segmented_control(store, node, tag) => {
            let core = CoreSegmentedAttrs::resolve(store, node, row.disabled());
            committed.insert(node, resolve_segmented_state(store, node, &row, &core));
        }
        _ => {
            committed.remove(&node);
        }
    }
}
