//! `wasm32` root `contextmenu` + touch long-press trigger listeners and live DOM element hoisting
//! / restoration for `nativeview-context-menu-web`.
//!
//! Performs zero DOM attribute/style read-backs and writes zero core-owned attributes or inline
//! styles (`[INV:web-no-dom-readback]`, `[INV:web-plugin-dom-ownership]`).

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::WebRootEventsCtx;
use nativeview_context_menu::policy::CONTEXT_MENU_LONG_PRESS_MS;
use nativeview_context_menu::{ContextMenu, ContextMenuEvent};
use nativeview_store::NodeId;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen::closure::Closure;

use crate::menu::CachedMenuSpec;
use crate::wasm::open_popover_for_node;

pub(crate) fn show_top_layer(el: &web_sys::HtmlElement) {
    let f = js_sys::Reflect::get(el.as_ref(), &JsValue::from_str("showPopover"));
    if let Ok(val) = f
        && let Some(func) = val.dyn_ref::<js_sys::Function>()
    {
        let _ = func.call0(el.as_ref());
    }
}

pub(crate) fn hide_top_layer(el: &web_sys::HtmlElement) {
    let f = js_sys::Reflect::get(el.as_ref(), &JsValue::from_str("hidePopover"));
    if let Ok(val) = f
        && let Some(func) = val.dyn_ref::<js_sys::Function>()
    {
        let _ = func.call0(el.as_ref());
    }
}

pub(crate) fn focus_active_item(el: &web_sys::HtmlElement) {
    if let Ok(Some(item)) = el.query_selector("[tabindex='0']")
        && let Some(html) = item.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html.focus();
    }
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
    pub node_id: NodeId,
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
        node_id,
        slot_el: slot_el.clone(),
        live_el,
        placeholder,
    })
}

#[derive(Default)]
struct TouchLongPress {
    timer_id: Option<i32>,
    start_x: f64,
    start_y: f64,
    _cb: Option<Closure<dyn FnMut()>>,
}

thread_local! {
    static TOUCH_STATE: RefCell<TouchLongPress> = RefCell::new(TouchLongPress::default());
}

fn cancel_touch_timer() {
    TOUCH_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        if let Some(id) = st.timer_id.take()
            && let Some(win) = web_sys::window()
        {
            win.clear_timeout_with_handle(id);
        }
        st._cb = None;
    });
}

fn find_context_menu_node(
    target: Option<web_sys::EventTarget>,
    root: &web_sys::Element,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
) -> Option<(NodeId, Option<web_sys::HtmlElement>)> {
    let el = nativeview_backend_web::target_to_element(target)?;
    let chain = nativeview_backend_web::collect_ancestors(&el, root);
    let map = specs.lock().unwrap_or_else(|e| e.into_inner());
    chain.into_iter().find_map(|(nid, anc_el)| {
        let (_, disabled) = map.get(&nid)?;
        (!*disabled).then(|| (nid, anc_el.dyn_into::<web_sys::HtmlElement>().ok()))
    })
}

pub(crate) fn attach_root_listeners(
    ctx: &mut WebRootEventsCtx<'_>,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
) {
    let r1 = ctx.root.clone();
    let sinks1 = ctx.sinks.clone();
    let specs1 = Arc::clone(specs);
    ctx.on_root("contextmenu", false, move |ev| {
        let Some((nid, trigger_el)) = find_context_menu_node(ev.target(), &r1, &specs1) else {
            return;
        };
        ev.prevent_default();
        let (x, y) = ev
            .dyn_ref::<web_sys::MouseEvent>()
            .map_or((16.0, 16.0), |m| (m.client_x() as f32, m.client_y() as f32));
        open_popover_for_node(&r1, nid, x, y, trigger_el, &specs1, &sinks1);
    });

    let r2 = ctx.root.clone();
    let sinks2 = ctx.sinks.clone();
    let specs2 = Arc::clone(specs);
    ctx.on_root("touchstart", false, move |ev| {
        cancel_touch_timer();
        let Some(te) = ev.dyn_ref::<web_sys::TouchEvent>() else {
            return;
        };
        let touches = te.touches();
        if touches.length() != 1 {
            return;
        }
        let Some(touch) = touches.get(0) else { return };
        let Some((nid, trigger_el)) = find_context_menu_node(ev.target(), &r2, &specs2) else {
            return;
        };
        let x = f64::from(touch.client_x());
        let y = f64::from(touch.client_y());
        let root_t = r2.clone();
        let specs_t = Arc::clone(&specs2);
        let sinks_t = sinks2.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            open_popover_for_node(
                &root_t,
                nid,
                x as f32,
                y as f32,
                trigger_el.clone(),
                &specs_t,
                &sinks_t,
            );
        });
        if let Some(win) = web_sys::window()
            && let Ok(tid) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                cb.as_ref().unchecked_ref(),
                i32::from(CONTEXT_MENU_LONG_PRESS_MS),
            )
        {
            TOUCH_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.timer_id = Some(tid);
                st.start_x = x;
                st.start_y = y;
                st._cb = Some(cb);
            });
        }
    });

    ctx.on_root("touchmove", false, move |ev| {
        let Some(te) = ev.dyn_ref::<web_sys::TouchEvent>() else {
            return;
        };
        if let Some(touch) = te.touches().get(0) {
            let x = f64::from(touch.client_x());
            let y = f64::from(touch.client_y());
            let moved = TOUCH_STATE.with(|cell| {
                let st = cell.borrow();
                let dx = x - st.start_x;
                let dy = y - st.start_y;
                (dx * dx + dy * dy) > 100.0
            });
            if moved {
                cancel_touch_timer();
            }
        }
    });
    ctx.on_root("touchend", false, |_| cancel_touch_timer());
    ctx.on_root("touchcancel", false, |_| cancel_touch_timer());

    let _ = ContextMenu::KEY;
    let _ = ContextMenuEvent::Action;
}
