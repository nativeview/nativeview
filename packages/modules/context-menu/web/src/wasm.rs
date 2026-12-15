//! `wasm32` live DOM top-layer Popover mount, `contextmenu` + touch long-press listeners,
//! roving-focus keyboard navigation, document light-dismiss, trigger focus restoration, and
//! live deferred resolution updates.

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::{WebRootEventSinks, WebRootEventsCtx};
use nativeview_context_menu::policy::{
    CONTEXT_MENU_CORNER_RADIUS_PX, CONTEXT_MENU_ITEM_HEIGHT_PX, CONTEXT_MENU_LONG_PRESS_MS,
    CONTEXT_MENU_MAX_WIDTH_PX, CONTEXT_MENU_MIN_WIDTH_PX, CONTEXT_MENU_PADDING_X_PX,
    CONTEXT_MENU_PADDING_Y_PX, clamp_menu_origin, menu_bg_color, menu_border_color,
    menu_destructive_color, menu_disabled_alpha, menu_hover_bg_color, menu_separator_color,
    menu_subtitle_color, menu_text_color,
};
use nativeview_context_menu::{ContextMenu, ContextMenuEvent, ContextMenuEventBufExt};
use nativeview_store::{NodeId, Rgba};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavOutcome, MenuNavState, render_menu_html};
use crate::wasm_cascade::CascadeDom;

fn rgba_hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Builds the top-layer Popover stylesheet directly from single-source `CONTEXT_MENU_POLICY`.
fn build_popover_css() -> String {
    let min_w = CONTEXT_MENU_MIN_WIDTH_PX;
    let max_w = CONTEXT_MENU_MAX_WIDTH_PX;
    let item_h = CONTEXT_MENU_ITEM_HEIGHT_PX;
    let radius = CONTEXT_MENU_CORNER_RADIUS_PX;
    let pad_y = CONTEXT_MENU_PADDING_Y_PX;
    let pad_x = CONTEXT_MENU_PADDING_X_PX;
    let item_pad_x = pad_x.saturating_sub(4);
    let disabled_alpha = menu_disabled_alpha();

    let bg_l = rgba_hex(menu_bg_color(false));
    let border_l = rgba_hex(menu_border_color(false));
    let text_l = rgba_hex(menu_text_color(false));
    let sub_l = rgba_hex(menu_subtitle_color(false));
    let hover_l = rgba_hex(menu_hover_bg_color(false));
    let destr_l = rgba_hex(menu_destructive_color(false));
    let sep_l = rgba_hex(menu_separator_color(false));

    let bg_d = rgba_hex(menu_bg_color(true));
    let border_d = rgba_hex(menu_border_color(true));
    let text_d = rgba_hex(menu_text_color(true));
    let sub_d = rgba_hex(menu_subtitle_color(true));
    let hover_d = rgba_hex(menu_hover_bg_color(true));
    let destr_d = rgba_hex(menu_destructive_color(true));
    let sep_d = rgba_hex(menu_separator_color(true));

    format!(
        "[data-nv-cm-popover]{{position:fixed;inset:auto;margin:0;padding:{pad_y}px 0;\
         min-width:{min_w}px;max-width:{max_w}px;border-radius:{radius}px;border:1px solid {border_l};\
         background:{bg_l};color:{text_l};box-shadow:0 12px 32px rgba(15,23,42,.18);\
         font-family:system-ui,-apple-system,sans-serif;font-size:14px;z-index:2147483647;}}\
         .nv-cm-title{{padding:4px {pad_x}px 6px;font-size:12px;font-weight:600;color:{sub_l};}}\
         .nv-cm-sec{{padding:4px {pad_x}px 2px;font-size:11px;font-weight:600;text-transform:uppercase;color:{sub_l};}}\
         .nv-cm-sep{{height:1px;margin:4px 0;background:{sep_l};}}\
         .nv-cm-item,.nv-cm-back{{display:flex;align-items:center;gap:8px;width:calc(100% - 8px);margin:0 4px;\
         min-height:{item_h}px;padding:4px {item_pad_x}px;border:0;border-radius:6px;background:transparent;\
         color:inherit;text-align:left;cursor:pointer;font:inherit;box-sizing:border-box;}}\
         .nv-cm-item:hover,.nv-cm-item:focus,.nv-cm-item:focus-visible,.nv-cm-back:hover,.nv-cm-back:focus,.nv-cm-back:focus-visible{{background:{hover_l};outline:none;}}\
         .nv-cm-item[data-destructive='true']{{color:{destr_l};}}\
         .nv-cm-item[aria-disabled='true']{{opacity:{disabled_alpha};cursor:not-allowed;}}\
         .nv-cm-check{{width:14px;text-align:center;flex:none;}}\
         .nv-cm-body{{display:flex;flex-direction:column;flex:1;min-width:0;}}\
         .nv-cm-sub{{font-size:12px;color:{sub_l};}}\
         .nv-cm-chev{{margin-left:auto;opacity:.65;}}\
         @media(prefers-color-scheme:dark){{\
         [data-nv-cm-popover]{{border-color:{border_d};background:{bg_d};color:{text_d};}}\
         .nv-cm-sep{{background:{sep_d};}}\
         .nv-cm-title,.nv-cm-sec,.nv-cm-sub{{color:{sub_d};}}\
         .nv-cm-item:hover,.nv-cm-item:focus,.nv-cm-item:focus-visible,.nv-cm-back:hover,.nv-cm-back:focus,.nv-cm-back:focus-visible{{background:{hover_d};}}\
         .nv-cm-item[data-destructive='true']{{color:{destr_d};}}}}"
    )
}

pub(crate) struct ActivePopover {
    pub node_id: NodeId,
    pub nav: MenuNavState,
    pub element: web_sys::HtmlElement,
    pub cascade: CascadeDom,
    pub sinks: WebRootEventSinks,
    pub requested_deferred: Vec<u32>,
    pub previous_focus: Option<web_sys::HtmlElement>,
    click_cb: Closure<dyn FnMut(web_sys::Event)>,
    move_cb: Closure<dyn FnMut(web_sys::Event)>,
    key_cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    doc_pointerdown: Option<(web_sys::Document, Closure<dyn FnMut(web_sys::Event)>)>,
}

impl ActivePopover {
    fn detach_listeners(&mut self) {
        self.cascade.close();
        let _ = self
            .element
            .remove_event_listener_with_callback("click", self.click_cb.as_ref().unchecked_ref());
        let _ = self.element.remove_event_listener_with_callback(
            "pointermove",
            self.move_cb.as_ref().unchecked_ref(),
        );
        let _ = self
            .element
            .remove_event_listener_with_callback("keydown", self.key_cb.as_ref().unchecked_ref());
        if let Some((ref doc, ref cb)) = self.doc_pointerdown {
            let _ = doc.remove_event_listener_with_callback(
                "pointerdown",
                cb.as_ref().unchecked_ref(),
            );
        }
    }
}

pub(crate) fn on_cascade_panel_enter() {
    ACTIVE_POPOVER.with(|slot| {
        if let Some(active) = slot.borrow_mut().as_mut() {
            active.cascade.state.on_enter_submenu_panel();
        }
    });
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
        let css = build_popover_css();
        style.set_text_content(Some(&css));
        if let Some(head) = doc.head() {
            let _ = head.append_child(&style);
        }
    }
}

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

fn focus_active_item(el: &web_sys::HtmlElement) {
    if let Ok(Some(item)) = el.query_selector("[tabindex='0']")
        && let Some(html) = item.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html.focus();
    }
}

/// Refreshes an already-open popover in place when `ContextMenu` spec or `deferred_resolution`
/// updates from Rust, re-clamping roving focus and requesting any newly introduced deferred IDs.
pub(crate) fn refresh_open_popover_if_matching(node: NodeId, spec: &CachedMenuSpec) {
    let newly_pending = ACTIVE_POPOVER.with(|slot| {
        let mut guard = slot.borrow_mut();
        let active = guard.as_mut()?;
        if active.node_id != node {
            return None;
        }
        active.cascade.close();
        active.nav.reclamp_focus(spec);
        let mut html = String::new();
        render_menu_html(spec, &active.nav, &mut html);
        active.element.set_inner_html(&html);
        focus_active_item(&active.element);

        let mut fresh = Vec::new();
        for &def_id in &spec.pending_deferred_ids {
            if !active.requested_deferred.contains(&def_id) {
                active.requested_deferred.push(def_id);
                fresh.push(def_id);
            }
        }
        Some((active.sinks.clone(), fresh))
    });
    if let Some((sinks, fresh)) = newly_pending {
        for def_id in fresh {
            sinks.emit(|q, sid, ts| q.push_context_menu_deferred_request(sid, node, ts, def_id));
        }
    }
}

/// Closes the currently open popover only when it belongs to `node`.
pub(crate) fn close_open_popover_if_matching(node: NodeId, emit_events: bool) {
    let matches = ACTIVE_POPOVER.with(|slot| slot.borrow().as_ref().is_some_and(|a| a.node_id == node));
    if matches {
        close_open_popover(emit_events);
    }
}

/// Closes any currently open popover, removes all attached event listeners, restores trigger
/// focus, and emits `WillClose` + `DidClose` when `emit_events` is `true`.
pub(crate) fn close_open_popover(emit_events: bool) {
    let closed = ACTIVE_POPOVER.with(|slot| slot.borrow_mut().take());
    let Some(mut active) = closed else {
        return;
    };
    active.detach_listeners();
    hide_top_layer(&active.element);
    active.element.remove();
    if let Some(ref prev) = active.previous_focus
        && prev.is_connected()
    {
        let _ = prev.focus();
    }
    if emit_events {
        let node_id = active.node_id;
        active.sinks.emit(|q, sid, ts| {
            q.push_context_menu_will_close(sid, node_id, ts);
            q.push_context_menu_did_close(sid, node_id, ts);
        });
    }
    // `active` drops here, releasing `click_cb`, `key_cb`, and `doc_pointerdown`.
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
    trigger_el: Option<web_sys::HtmlElement>,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
    sinks: &WebRootEventSinks,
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

    close_open_popover(true);

    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    ensure_popover_stylesheet(&doc);

    let previous_focus = doc
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        .or(trigger_el);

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
    let (clamped_x, clamped_y) = clamp_menu_origin(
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

    // Popover-local click listener (owned by ActivePopover, removed on close).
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
                    close_open_popover(true);
                }
            }
        }
    });
    let _ = el.add_event_listener_with_callback("click", click_cb.as_ref().unchecked_ref());

    // Desktop hover cascading submenu listener driven by CascadeHoverState.
    let specs_move = Arc::clone(specs);
    let move_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        ACTIVE_POPOVER.with(|slot| {
            if let Some(active) = slot.borrow_mut().as_mut() {
                let map = specs_move.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((s, _)) = map.get(&active.node_id) {
                    active.cascade.handle_parent_pointer_move(
                        &ev,
                        &active.element,
                        s,
                        &active.nav,
                        active.node_id,
                        &active.sinks,
                    );
                }
            }
        });
    });
    let _ = el.add_event_listener_with_callback("pointermove", move_cb.as_ref().unchecked_ref());

    // Popover-local keyboard listener (owned by ActivePopover, removed on close).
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
                active.cascade.close();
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
                    close_open_popover(true);
                }
            }
            MenuNavOutcome::Close => close_open_popover(true),
            MenuNavOutcome::Updated | MenuNavOutcome::Ignored => {}
        }
    });
    let _ = el.add_event_listener_with_callback("keydown", key_cb.as_ref().unchecked_ref());

    // Document-level outside pointer-down light-dismiss (owned by ActivePopover, removed on close).
    let doc_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        let is_inside = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|target_el| target_el.closest("[data-nv-cm-popover]").ok().flatten())
            .is_some();
        if !is_inside {
            close_open_popover(true);
        }
    });
    let _ = doc.add_event_listener_with_callback("pointerdown", doc_cb.as_ref().unchecked_ref());

    ACTIVE_POPOVER.with(|slot| {
        *slot.borrow_mut() = Some(ActivePopover {
            node_id,
            nav,
            element: el,
            cascade: CascadeDom::default(),
            sinks: sinks.clone(),
            requested_deferred: pending,
            previous_focus,
            click_cb,
            move_cb,
            key_cb,
            doc_pointerdown: Some((doc, doc_cb)),
        });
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
    // 1. Desktop right-click / Shift+F10 / Menu key (`contextmenu`).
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
        open_popover_for_node(nid, x, y, trigger_el, &specs1, &sinks1);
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
        let Some((nid, trigger_el)) = find_context_menu_node(ev.target(), &r2, &specs2) else {
            return;
        };
        let x = f64::from(touch.client_x());
        let y = f64::from(touch.client_y());
        let specs_t = Arc::clone(&specs2);
        let sinks_t = sinks2.clone();
        let cb = Closure::<dyn FnMut()>::new(move || {
            open_popover_for_node(nid, x as f32, y as f32, trigger_el.clone(), &specs_t, &sinks_t);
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
