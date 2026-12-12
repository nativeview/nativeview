//! `wasm32` live DOM top-layer Popover mount, `contextmenu` + touch long-press listeners,
//! roving-focus keyboard navigation, outside-dismiss, and live deferred resolution updates.

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::WebRootEventsCtx;
use nativeview_context_menu::policy::{
    CONTEXT_MENU_LONG_PRESS_MS, CONTEXT_MENU_MAX_WIDTH_PX, CONTEXT_MENU_MIN_WIDTH_PX,
};
use nativeview_context_menu::{ContextMenu, ContextMenuEvent, ContextMenuEventBufExt};
use nativeview_store::NodeId;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavOutcome, MenuNavState, render_menu_html};

/// CSS injected once into `<head>` for top-layer context menu popovers.
const POPOVER_CSS: &str = "\
[data-nv-cm-popover]{position:fixed;inset:auto;margin:0;padding:6px 0;min-width:180px;max-width:320px;\
border-radius:10px;border:1px solid #cbd5e1;background:#ffffff;color:#0f172a;\
box-shadow:0 12px 32px rgba(15,23,42,.18);font-family:system-ui,-apple-system,sans-serif;font-size:14px;z-index:2147483647;}\
.nv-cm-title{padding:4px 12px 6px;font-size:12px;font-weight:600;color:#64748b;}\
.nv-cm-sec{padding:4px 12px 2px;font-size:11px;font-weight:600;text-transform:uppercase;color:#64748b;}\
.nv-cm-sep{height:1px;margin:4px 0;background:#e2e8f0;}\
.nv-cm-item,.nv-cm-back{display:flex;align-items:center;gap:8px;width:calc(100% - 8px);margin:0 4px;min-height:32px;padding:4px 8px;\
border:0;border-radius:6px;background:transparent;color:inherit;text-align:left;cursor:pointer;font:inherit;box-sizing:border-box;}\
.nv-cm-item:hover,.nv-cm-item:focus,.nv-cm-item:focus-visible,.nv-cm-back:hover,.nv-cm-back:focus,.nv-cm-back:focus-visible{background:#eff6ff;outline:none;}\
.nv-cm-item[data-destructive='true']{color:#dc2626;}\
.nv-cm-item[aria-disabled='true']{opacity:.45;cursor:not-allowed;}\
.nv-cm-check{width:14px;text-align:center;flex:none;}\
.nv-cm-body{display:flex;flex-direction:column;flex:1;min-width:0;}\
.nv-cm-sub{font-size:12px;color:#64748b;}\
.nv-cm-chev{margin-left:auto;opacity:.65;}\
@media(prefers-color-scheme:dark){\
[data-nv-cm-popover]{border-color:#334155;background:#1e293b;color:#f8fafc;}\
.nv-cm-sep{background:#334155;}\
.nv-cm-title,.nv-cm-sec,.nv-cm-sub{color:#94a3b8;}\
.nv-cm-item:hover,.nv-cm-item:focus,.nv-cm-item:focus-visible,.nv-cm-back:hover,.nv-cm-back:focus,.nv-cm-back:focus-visible{background:#334155;}\
.nv-cm-item[data-destructive='true']{color:#f87171;}}";

pub(crate) struct ActivePopover {
    pub node_id: NodeId,
    pub nav: MenuNavState,
    pub element: web_sys::HtmlElement,
}

#[derive(Default)]
struct TouchLongPress {
    timer_id: Option<i32>,
    start_x: f64,
    start_y: f64,
    _cb: Option<Closure<dyn FnMut()>>,
}

thread_local! {
    static ACTIVE_POPOVER: RefCell<Option<ActivePopover>> = const { RefCell::new(None) };
    static TOUCH_STATE: RefCell<TouchLongPress> = RefCell::new(TouchLongPress::default());
}

fn ensure_popover_stylesheet(doc: &web_sys::Document) {
    if doc.get_element_by_id("nv-cm-styles").is_some() {
        return;
    }
    if let Ok(style) = doc.create_element("style") {
        let _ = style.set_attribute("id", "nv-cm-styles");
        style.set_text_content(Some(POPOVER_CSS));
        if let Some(head) = doc.head() {
            let _ = head.append_child(&style);
        }
    }
}

fn show_top_layer(el: &web_sys::HtmlElement) {
    let f = js_sys::Reflect::get(el.as_ref(), &JsValue::from_str("showPopover"));
    if let Ok(val) = f
        && let Some(func) = val.dyn_ref::<js_sys::Function>()
    {
        let _ = func.call0(el.as_ref());
    }
}

fn hide_top_layer(el: &web_sys::HtmlElement) {
    let f = js_sys::Reflect::get(el.as_ref(), &JsValue::from_str("hidePopover"));
    if let Ok(val) = f
        && let Some(func) = val.dyn_ref::<js_sys::Function>()
    {
        let _ = func.call0(el.as_ref());
    }
}

fn focus_active_item(el: &web_sys::HtmlElement) {
    if let Ok(Some(item)) = el.query_selector("[tabindex='0']")
        && let Some(html) = item.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html.focus();
    }
}

/// Refreshes an already-open popover in place when `ContextMenu` spec or `deferred_resolution`
/// updates from Rust.
pub(crate) fn refresh_open_popover_if_matching(node: NodeId, spec: &CachedMenuSpec) {
    ACTIVE_POPOVER.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(active) = guard.as_mut() else {
            return;
        };
        if active.node_id != node {
            return;
        }
        let mut html = String::new();
        render_menu_html(spec, &active.nav, &mut html);
        active.element.set_inner_html(&html);
        focus_active_item(&active.element);
    });
}

/// Closes any currently open popover and emits `WillClose` + `DidClose` when `emit` is set.
pub(crate) fn close_open_popover(sinks: Option<&nativeview_backend_web::WebRootEventSinks>) {
    let closed_node = ACTIVE_POPOVER.with(|slot| {
        let active = slot.borrow_mut().take()?;
        hide_top_layer(&active.element);
        active.element.remove();
        Some(active.node_id)
    });
    if let (Some(node_id), Some(sinks)) = (closed_node, sinks) {
        sinks.emit(|q, sid, ts| {
            q.push_context_menu_will_close(sid, node_id, ts);
            q.push_context_menu_did_close(sid, node_id, ts);
        });
    }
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

fn open_popover_for_node(
    node_id: NodeId,
    client_x: f32,
    client_y: f32,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
    sinks: &nativeview_backend_web::WebRootEventSinks,
) {
    let spec = {
        let map = specs.lock().unwrap_or_else(|e| e.into_inner());
        let Some((s, disabled)) = map.get(&node_id) else {
            return;
        };
        if *disabled {
            return;
        }
        s.clone()
    };

    close_open_popover(Some(sinks));

    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    ensure_popover_stylesheet(&doc);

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

    let est_w = f32::from(CONTEXT_MENU_MIN_WIDTH_PX).min(f32::from(CONTEXT_MENU_MAX_WIDTH_PX));
    let est_h = ((spec.items.len().max(1) as f32) * 34.0 + 16.0).min(vh * 0.75);
    let nav = MenuNavState::open(&spec, client_x, client_y, est_w, est_h, vw, vh);

    sinks.emit(|q, sid, ts| q.push_context_menu_will_open(sid, node_id, ts));

    let Ok(raw_el) = doc.create_element("div") else {
        return;
    };
    let Ok(el) = raw_el.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    let _ = el.set_attribute("popover", "manual");
    let _ = el.set_attribute("role", "menu");
    let _ = el.set_attribute("data-nv-cm-popover", "true");
    let _ = el
        .style()
        .set_property("left", &format!("{}px", nav.anchor_x));
    let _ = el
        .style()
        .set_property("top", &format!("{}px", nav.anchor_y));

    let mut html = String::new();
    render_menu_html(&spec, &nav, &mut html);
    el.set_inner_html(&html);

    if let Some(body) = doc.body() {
        let _ = body.append_child(&el);
    }
    show_top_layer(&el);
    let rect = el.get_bounding_client_rect();
    let (clamped_x, clamped_y) = nativeview_context_menu::policy::clamp_menu_origin(
        client_x,
        client_y,
        rect.width() as f32,
        rect.height() as f32,
        vw,
        vh,
    );
    let _ = el
        .style()
        .set_property("left", &format!("{}px", clamped_x.round() as i32));
    let _ = el
        .style()
        .set_property("top", &format!("{}px", clamped_y.round() as i32));
    focus_active_item(&el);

    let pending = spec.pending_deferred_ids.clone();
    for &deferred_id in &pending {
        sinks.emit(|q, sid, ts| q.push_context_menu_deferred_request(sid, node_id, ts, deferred_id));
    }
    sinks.emit(|q, sid, ts| q.push_context_menu_did_open(sid, node_id, ts));

    // Attach popover-local click & keyboard handlers.
    let specs_click = Arc::clone(specs);
    let sinks_click = sinks.clone();
    let click_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        ev.stop_propagation();
        let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
            return;
        };
        let Ok(Some(btn)) = target.closest("button") else {
            return;
        };
        if btn.has_attribute("data-nv-cm-back") {
            ACTIVE_POPOVER.with(|slot| {
                if let Some(active) = slot.borrow_mut().as_mut() {
                    let map = specs_click.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some((s, _)) = map.get(&active.node_id) {
                        let _ = active.nav.handle_key(s, "ArrowLeft");
                        let mut html = String::new();
                        render_menu_html(s, &active.nav, &mut html);
                        active.element.set_inner_html(&html);
                        focus_active_item(&active.element);
                    }
                }
            });
            return;
        }
        if let Some(sub_str) = btn.get_attribute("data-nv-cm-submenu")
            && let Ok(sub_id) = sub_str.parse::<u32>()
        {
            ACTIVE_POPOVER.with(|slot| {
                if let Some(active) = slot.borrow_mut().as_mut() {
                    let map = specs_click.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some((s, _)) = map.get(&active.node_id) {
                        active.nav.submenu_path.push(sub_id);
                        let rows = active.nav.active_rows(s);
                        active.nav.focused_index = rows.iter().position(FlatMenuRow::is_focusable);
                        let mut html = String::new();
                        render_menu_html(s, &active.nav, &mut html);
                        active.element.set_inner_html(&html);
                        focus_active_item(&active.element);
                    }
                }
            });
            return;
        }
        if let Some(id_str) = btn.get_attribute("data-nv-cm-id")
            && let Ok(item_id) = id_str.parse::<u32>()
        {
            if btn.get_attribute("aria-disabled").as_deref() == Some("true") {
                return;
            }
            let keep_open = btn.get_attribute("data-keeps-open").as_deref() == Some("true");
            let active_node = ACTIVE_POPOVER.with(|slot| slot.borrow().as_ref().map(|a| a.node_id));
            if let Some(nid) = active_node {
                sinks_click.emit(|q, sid, ts| q.push_context_menu_action(sid, nid, ts, item_id));
                if !keep_open {
                    close_open_popover(Some(&sinks_click));
                }
            }
        }
    });
    let _ = el.add_event_listener_with_callback("click", click_cb.as_ref().unchecked_ref());
    click_cb.forget();

    let specs_key = Arc::clone(specs);
    let sinks_key = sinks.clone();
    let key_cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        let key = ev.key();
        let outcome = ACTIVE_POPOVER.with(|slot| {
            let mut guard = slot.borrow_mut();
            let active = guard.as_mut()?;
            let map = specs_key.lock().unwrap_or_else(|e| e.into_inner());
            let (s, _) = map.get(&active.node_id)?;
            let out = active.nav.handle_key(s, &key);
            if matches!(out, MenuNavOutcome::Updated) {
                let mut html = String::new();
                render_menu_html(s, &active.nav, &mut html);
                active.element.set_inner_html(&html);
                focus_active_item(&active.element);
            }
            Some((active.node_id, out))
        });
        let Some((nid, outcome)) = outcome else { return };
        if !matches!(outcome, MenuNavOutcome::Ignored) {
            ev.prevent_default();
            ev.stop_propagation();
        }
        match outcome {
            MenuNavOutcome::Activate { item_id, keep_open } => {
                sinks_key.emit(|q, sid, ts| q.push_context_menu_action(sid, nid, ts, item_id));
                if !keep_open {
                    close_open_popover(Some(&sinks_key));
                }
            }
            MenuNavOutcome::Close => close_open_popover(Some(&sinks_key)),
            MenuNavOutcome::Updated | MenuNavOutcome::Ignored => {}
        }
    });
    let _ = el.add_event_listener_with_callback("keydown", key_cb.as_ref().unchecked_ref());
    key_cb.forget();

    ACTIVE_POPOVER.with(|slot| {
        *slot.borrow_mut() = Some(ActivePopover {
            node_id,
            nav,
            element: el,
        });
    });
}

fn find_context_menu_node(
    target: Option<web_sys::EventTarget>,
    root: &web_sys::Element,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
) -> Option<NodeId> {
    let el = nativeview_backend_web::target_to_element(target)?;
    let chain = nativeview_backend_web::collect_ancestors(&el, root);
    let map = specs.lock().unwrap_or_else(|e| e.into_inner());
    chain.iter().find_map(|&(nid, _)| {
        let (_, disabled) = map.get(&nid)?;
        (!*disabled).then_some(nid)
    })
}

pub(crate) fn attach_root_listeners(
    ctx: &mut WebRootEventsCtx<'_>,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
) {
    // 1. Desktop right-click / Shift+F10 / Menu key (`contextmenu`).
    let r1 = ctx.root.clone();
    let sinks1 = ctx.sinks.clone();
    let specs1 = Arc::clone(specs);
    ctx.on_root("contextmenu", false, move |ev| {
        let Some(nid) = find_context_menu_node(ev.target(), &r1, &specs1) else {
            return;
        };
        ev.prevent_default();
        let (x, y) = ev
            .dyn_ref::<web_sys::MouseEvent>()
            .map_or((16.0, 16.0), |m| (m.client_x() as f32, m.client_y() as f32));
        open_popover_for_node(nid, x, y, &specs1, &sinks1);
    });

    // 2. Touch long-press trigger (`CONTEXT_MENU_LONG_PRESS_MS`).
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
        let Some(nid) = find_context_menu_node(ev.target(), &r2, &specs2) else {
            return;
        };
        let x = f64::from(touch.client_x());
        let y = f64::from(touch.client_y());
        let specs_t = Arc::clone(&specs2);
        let sinks_t = sinks2.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            open_popover_for_node(nid, x as f32, y as f32, &specs_t, &sinks_t);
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

    // 3. Outside pointer-down light-dismiss.
    let sinks3 = ctx.sinks.clone();
    ctx.on_root("pointerdown", false, move |ev| {
        let is_inside = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("[data-nv-cm-popover]").ok().flatten())
            .is_some();
        if !is_inside {
            close_open_popover(Some(&sinks3));
        }
    });
    let _ = ContextMenu::KEY;
    let _ = ContextMenuEvent::Action;
}
