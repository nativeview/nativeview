//! `wasm32` menu triggers and live DOM element hoisting / restoration for
//! `nativeview-context-menu-web`.
//!
//! Performs zero DOM attribute/style read-backs and writes zero core-owned attributes or inline
//! styles (`[INV:web-no-dom-readback]`, `[INV:web-plugin-dom-ownership]`).

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::WebRootEventsCtx;
use nativeview_backend_web::menu_request::{attach_menu_requests, find_trigger};
use nativeview_store::NodeId;
use wasm_bindgen::{JsCast, JsValue};

use crate::menu::CachedMenuSpec;
use crate::wasm::open_popover_for_node;

pub(crate) fn show_top_layer(el: &web_sys::HtmlElement) {
    call_if_present(el, "showPopover");
}

pub(crate) fn hide_top_layer(el: &web_sys::HtmlElement) {
    call_if_present(el, "hidePopover");
}

/// Calls the popover `method` of `el`, where the browser has it.
fn call_if_present(el: &web_sys::HtmlElement, method: &str) {
    if let Ok(val) = js_sys::Reflect::get(el.as_ref(), &JsValue::from_str(method))
        && let Some(func) = val.dyn_ref::<js_sys::Function>()
    {
        let _ = func.call0(el.as_ref());
    }
}

/// Focuses `el` without scrolling the page to it.
pub(crate) fn focus_in_place(el: &web_sys::HtmlElement) {
    let opts = web_sys::FocusOptions::new();
    opts.set_prevent_scroll(true);
    let _ = el.focus_with_options(&opts);
}

pub(crate) fn focus_active_item(el: &web_sys::HtmlElement) {
    // Without a focused item the panel itself takes focus, so arrow keys work right away.
    let item = el.query_selector("[tabindex='0']").ok().flatten();
    focus_in_place(item.as_ref().and_then(|i| i.dyn_ref::<web_sys::HtmlElement>()).unwrap_or(el));
}

pub(crate) fn viewport_size(win: &web_sys::Window) -> (f32, f32) {
    let vw = win
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1024.0) as f32;
    let vh = win
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(768.0) as f32;
    (vw, vh)
}

pub(crate) struct HoistedSlot {
    pub slot_el: web_sys::HtmlElement,
    live_el: web_sys::HtmlElement,
    placeholder: web_sys::Comment,
}

impl HoistedSlot {
    pub(crate) fn restore(self) {
        let still_in_slot = self
            .live_el
            .parent_node()
            .is_some_and(|p| p.is_same_node(Some(self.slot_el.as_ref())));
        if let Some(orig_parent) = self.placeholder.parent_node() {
            if still_in_slot {
                let _ = orig_parent.replace_child(&self.live_el, &self.placeholder);
            } else {
                let _ = orig_parent.remove_child(&self.placeholder);
            }
        } else if still_in_slot {
            self.live_el.remove();
        }
        self.slot_el.remove();
    }
}

pub(crate) fn find_node_element(
    root: &web_sys::Element,
    node_id: NodeId,
) -> Option<web_sys::HtmlElement> {
    let sel = format!("[data-nv-id=\"{}\"]", node_id.raw());
    let list = root.query_selector_all(&sel).ok()?;
    for i in 0..list.length() {
        if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            && nativeview_backend_web::owned_target(&el, root)
            && let Ok(html) = el.dyn_into::<web_sys::HtmlElement>()
        {
            return Some(html);
        }
    }
    None
}

pub(crate) fn hoist_node_into_slot(
    doc: &web_sys::Document,
    root: &web_sys::Element,
    stack_el: &web_sys::HtmlElement,
    slot_el: &web_sys::HtmlElement,
    node_id: NodeId,
    used: &mut Vec<NodeId>,
) -> Option<HoistedSlot> {
    if used.contains(&node_id) {
        return None;
    }
    let live_el = find_node_element(root, node_id)?;
    if live_el.contains(Some(stack_el.as_ref())) || live_el.is_same_node(Some(root)) {
        return None;
    }
    let orig_parent = live_el.parent_node()?;
    let placeholder = doc.create_comment("nv-cm-hoist");
    orig_parent.replace_child(&placeholder, &live_el).ok()?;
    if slot_el.append_child(&live_el).is_err() {
        let _ = orig_parent.replace_child(&live_el, &placeholder);
        return None;
    }
    used.push(node_id);
    Some(HoistedSlot {
        slot_el: slot_el.clone(),
        live_el,
        placeholder,
    })
}

fn find_context_menu_node(
    state: &nativeview_backend_web::WebEventState,
    el: &web_sys::Element,
    root: &web_sys::Element,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
) -> Option<(NodeId, Option<web_sys::HtmlElement>)> {
    if el.closest("[data-nv-cm-popover]").ok().flatten().is_some() {
        return None;
    }
    let chain = nativeview_backend_web::collect_ancestors(el, root);
    let map = specs.lock().unwrap_or_else(|e| e.into_inner());
    let (id, owner) = find_trigger(state, &chain, |id| map.get(&id).is_some_and(|(_, disabled)| !disabled))?;
    Some((id, owner.dyn_into::<web_sys::HtmlElement>().ok()))
}

pub(crate) fn attach_root_listeners(
    ctx: &mut WebRootEventsCtx<'_>,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
) {
    let (root, trigger_specs) = (ctx.root.clone(), Arc::clone(specs));
    let state = std::rc::Rc::clone(ctx.sinks.state());
    let trigger = move |el: &web_sys::Element, _| find_context_menu_node(&state.borrow(), el, &root, &trigger_specs);
    let (root, specs, sinks) = (ctx.root.clone(), Arc::clone(specs), ctx.sinks.clone());
    ctx.keep(attach_menu_requests(ctx.root, trigger, move |(node, trigger_el), request| {
        open_popover_for_node(&root, *node, request, trigger_el.clone(), &specs, &sinks);
    }));
}
