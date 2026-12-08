//! Live `wasm32` DOM in-place segment patching, focus management, and lazy root listeners for
//! [`crate::SegmentedControlWebSystem`].

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_segmented_control::{
    SegmentedControl, SegmentedControlEvent, SegmentedControlEventBufExt, resolve_segment_nav_key,
};
use nativeview_store::{NodeId, NodeStore};
use wasm_bindgen::JsCast;

use crate::{
    CommittedSegmentedState, CoreSegmentedAttrs, resolve_clicked_segment_index,
    resolve_segmented_state, should_sync_retagged_segmented_control, write_segments_html,
};

pub(crate) fn element_contains_active_focus(el: &web_sys::Element) -> bool {
    el.owner_document()
        .and_then(|d| d.active_element())
        .is_some_and(|active| el.contains(Some(active.as_ref())))
}

pub(crate) fn focus_segment_button(el: &web_sys::Element, idx: Option<usize>) {
    let Some(i) = idx else {
        return;
    };
    let selector = format!("button[data-nv-seg-idx=\"{i}\"]:not(:disabled)");
    if let Ok(Some(target)) = el.query_selector(&selector) {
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
}

pub(crate) fn patch_segments_in_place(el: &web_sys::Element, state: CommittedSegmentedState) -> bool {
    let children = el.children();
    if children.length() as usize != state.segment_count {
        return false;
    }
    for i in 0..state.segment_count {
        let Some(child) = children.item(i as u32) else {
            return false;
        };
        if !child.has_attribute("data-nv-seg-idx") {
            return false;
        }
    }
    for i in 0..state.segment_count {
        let Some(child) = children.item(i as u32) else {
            return false;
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
        if let Some(btn) = child.dyn_ref::<web_sys::HtmlButtonElement>()
            && btn.disabled() != is_disabled
        {
            btn.set_disabled(is_disabled);
        }
    }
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

    // Pointer click on any `<button data-nv-seg-idx>` child.
    {
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(committed_states);
        ctx.on_root("click", false, move |ev| {
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let Ok(Some(btn)) = el.closest("button[data-nv-seg-idx]") else {
                return;
            };
            let Ok(Some(group)) = btn.closest("[data-nv-segmented-control]") else {
                return;
            };
            let Some(raw_idx) = btn.get_attribute("data-nv-seg-idx") else {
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
            let Some(idx) = resolve_clicked_segment_index(
                &raw_idx,
                state.segment_count,
                state.disabled_mask,
                state.disabled,
                state.selected_index,
            ) else {
                return;
            };
            if let Some(&(listener_id, _)) = sinks.find(&chain, |st, n| {
                st.listens::<SegmentedControl>(n, SegmentedControlEvent::Change)
            }) {
                sinks.emit(|q, sid, ts| {
                    q.push_segmented_control_change(sid, listener_id, ts, Some(idx));
                });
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
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            let Ok(Some(group)) = el.closest("[data-nv-segmented-control]") else {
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
            let key = kev.key();
            let focused_idx = el
                .closest("button[data-nv-seg-idx]")
                .ok()
                .flatten()
                .and_then(|b| b.get_attribute("data-nv-seg-idx"))
                .and_then(|s| s.parse::<usize>().ok());

            let next_idx = match key.as_str() {
                " " | "Enter" => focused_idx.filter(|&i| {
                    i < state.segment_count
                        && (state.disabled_mask & (1u32 << i)) == 0
                        && state.selected_index != Some(i)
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
            if let Some(&(listener_id, _)) = sinks.find(&chain, |st, n| {
                st.listens::<SegmentedControl>(n, SegmentedControlEvent::Change)
            }) {
                sinks.emit(|q, sid, ts| {
                    q.push_segmented_control_change(sid, listener_id, ts, Some(idx));
                });
                if let Some(updated) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&target_id)
                    .copied()
                {
                    focus_segment_button(&group, updated.tab_stop);
                }
            }
        });
    }
}

pub(crate) fn sync_retagged_element(
    committed_states: &Arc<Mutex<HashMap<NodeId, CommittedSegmentedState>>>,
    store: &NodeStore,
    node: NodeId,
    el: &web_sys::Element,
) {
    if !should_sync_retagged_segmented_control(store, node, &el.tag_name()) {
        committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
        return;
    }
    if let Some(row) = store.try_row::<SegmentedControl>(node) {
        let core = CoreSegmentedAttrs::resolve(store, node, row.disabled());
        let st = resolve_segmented_state(store, node, &row, &core);
        committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(node, st);
        let mut html = String::new();
        write_segments_html(store, &row, st, &mut html);
        el.set_inner_html(&html);
    }
}
