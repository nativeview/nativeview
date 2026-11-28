//! Isolated ShadowRoot Visual Layout & Recomposition Inspector overlay (`wasm32`).
//!
//! Attaches ONE `<div data-nve-inspector-host>` directly to `document.body` — **strictly outside**
//! `mount_root` — so SSR hydration, `collect_ancestors`, and `NodeStore` never observe it.
//! Uses a fixed-size pool of 64 recycled flash `<div>`s and 32 recycled stacking-context badge
//! `<div>`s (zero per-commit DOM node creation or teardown churn).

#[path = "inspector_dom_view.rs"]
mod view;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nve_abi::hash::HashMap;
use nve_abi::NodeId;
use nve_layout::{InspectorFlags, InspectorHeatTracker, SceneDirtyKind};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::table_system::WebStoreRenderer;

use view::{
    element_at_point, find_nve_element, make_btn, make_div, now_ms, BandElements, FlashSlot,
    PickerGuards, SharedOverlay, FLASH_DURATION_MS, MAX_FLASH_POOL, MAX_SC_POOL, OVERLAY_CSS,
};

pub(crate) struct WebInspectorOverlay {
    inner: Rc<RefCell<SharedOverlay>>,
    _hud_click: Closure<dyn FnMut(web_sys::MouseEvent)>,
}

fn sync_picker_listeners(inner: &Rc<RefCell<SharedOverlay>>) {
    let want_picker = inner.borrow().flags.get().contains(InspectorFlags::PICKER_MODE);
    let has_picker = inner.borrow().picker.is_some();
    if want_picker == has_picker {
        return;
    }
    if !want_picker {
        inner.borrow_mut().detach_picker();
        return;
    }
    let Some(win) = web_sys::window() else { return };

    let inner_move = Rc::clone(inner);
    let move_cb = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
        let Ok(mut st) = inner_move.try_borrow_mut() else { return };
        if !st.flags.get().contains(InspectorFlags::PICKER_MODE) {
            return;
        }
        let target_in_hud = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|n| st.host.contains(Some(&n)) || st.hud.contains(Some(&n)));
        if target_in_hud {
            return;
        }
        let hit = element_at_point(ev.client_x() as f64, ev.client_y() as f64, &st.mount_root)
            .or_else(|| find_nve_element(ev.target(), &st.mount_root));
        if hit.is_some() {
            st.hovered_el = hit.clone();
            st.pinned_el = None;
            if let Some(ref el) = hit
                && st.flags.get().contains(InspectorFlags::BOX_MODEL)
            {
                st.render_box_model_for(el, None);
            }
        }
    });

    let inner_ptr = Rc::clone(inner);
    let ptr_cb = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
        let Ok(st) = inner_ptr.try_borrow() else { return };
        if !st.flags.get().contains(InspectorFlags::PICKER_MODE) {
            return;
        }
        let target_in_hud = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|n| st.host.contains(Some(&n)) || st.hud.contains(Some(&n)));
        if target_in_hud {
            return;
        }
        if element_at_point(ev.client_x() as f64, ev.client_y() as f64, &st.mount_root).is_some() {
            ev.prevent_default();
            ev.stop_propagation();
            ev.stop_immediate_propagation();
        }
    });

    let inner_click = Rc::clone(inner);
    let click_cb = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |ev: web_sys::MouseEvent| {
        let Ok(mut st) = inner_click.try_borrow_mut() else { return };
        if !st.flags.get().contains(InspectorFlags::PICKER_MODE) {
            return;
        }
        let target_in_hud = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|n| st.host.contains(Some(&n)) || st.hud.contains(Some(&n)));
        if target_in_hud {
            return;
        }
        if let Some(hit) = element_at_point(ev.client_x() as f64, ev.client_y() as f64, &st.mount_root) {
            ev.prevent_default();
            ev.stop_propagation();
            ev.stop_immediate_propagation();
            st.pinned_el = Some(hit.clone());
            st.hovered_el = Some(hit.clone());
            if st.flags.get().contains(InspectorFlags::BOX_MODEL) {
                st.render_box_model_for(&hit, None);
            }
        }
    });

    let inner_key = Rc::clone(inner);
    let key_cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        if ev.key() != "Escape" {
            return;
        }
        let should_detach = {
            let Ok(st) = inner_key.try_borrow_mut() else { return };
            let cur = st.flags.get();
            if cur.contains(InspectorFlags::PICKER_MODE) {
                ev.prevent_default();
                ev.stop_propagation();
                st.flags.set(cur.without(InspectorFlags::PICKER_MODE));
                st.refresh_hud();
                true
            } else {
                false
            }
        };
        if should_detach {
            inner_key.borrow_mut().detach_picker();
        }
    });

    let _ = win.add_event_listener_with_callback_and_bool("pointermove", move_cb.as_ref().unchecked_ref(), true);
    let _ = win.add_event_listener_with_callback_and_bool("pointerdown", ptr_cb.as_ref().unchecked_ref(), true);
    let _ = win.add_event_listener_with_callback_and_bool("pointerup", ptr_cb.as_ref().unchecked_ref(), true);
    let _ = win.add_event_listener_with_callback_and_bool("click", click_cb.as_ref().unchecked_ref(), true);
    let _ = win.add_event_listener_with_callback_and_bool("keydown", key_cb.as_ref().unchecked_ref(), true);
    inner.borrow_mut().picker = Some(PickerGuards {
        _move: move_cb,
        _ptr: ptr_cb,
        _click: click_cb,
        _key: key_cb,
    });
}

fn schedule_flash_decay(inner: &Rc<RefCell<SharedOverlay>>) {
    if inner.borrow().decay_timer_id.is_some() {
        return;
    }
    let Some(win) = web_sys::window() else { return };
    let inner_cb = Rc::clone(inner);
    let cb = Closure::<dyn FnMut()>::new(move || {
        let reschedule = {
            let Ok(mut st) = inner_cb.try_borrow_mut() else { return };
            st.decay_timer_id = None;
            let now = now_ms();
            let mut any_left = false;
            for slot in &mut st.flashes {
                if slot.active {
                    if now >= slot.expires_at_ms {
                        slot.active = false;
                        slot.expires_at_ms = 0.0;
                        let _ = slot.el.set_attribute("data-active", "0");
                        let _ = slot.el.style().set_property("display", "none");
                        let _ = slot.el.style().set_property("opacity", "0");
                    } else {
                        any_left = true;
                    }
                }
            }
            st.refresh_hud();
            any_left
        };
        if reschedule {
            schedule_flash_decay(&inner_cb);
        }
    });
    if let Ok(id) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
        cb.as_ref().unchecked_ref(),
        FLASH_DURATION_MS as i32 + 20,
    ) {
        let mut st = inner.borrow_mut();
        st.decay_timer_id = Some(id);
        st._decay_cb = Some(cb);
    }
}

impl WebInspectorOverlay {
    pub(crate) fn attach(mount_root: web_sys::Element, flags: Rc<Cell<InspectorFlags>>) -> Self {
        let doc = web_sys::window()
            .and_then(|w| w.document())
            .expect("browser document");
        let host: web_sys::HtmlElement = doc
            .create_element("div")
            .expect("inspector host")
            .unchecked_into();
        let _ = host.set_attribute("data-nve-inspector-host", "1");
        let _ = host.set_attribute(
            "style",
            "position:fixed;inset:0;pointer-events:none;z-index:2147483647;",
        );
        if let Some(body) = doc.body() {
            let _ = body.append_child(&host);
        }

        let shadow = host
            .attach_shadow(&web_sys::ShadowRootInit::new(web_sys::ShadowRootMode::Open))
            .expect("attach inspector shadow root");
        let style_el = doc.create_element("style").expect("style el");
        style_el.set_text_content(Some(OVERLAY_CSS));
        let _ = shadow.append_child(&style_el);

        let flash_layer = make_div(&doc, "flash-layer");
        let _ = flash_layer.set_attribute("data-role", "flash-layer");
        let mut flashes = Vec::with_capacity(MAX_FLASH_POOL);
        for _ in 0..MAX_FLASH_POOL {
            let el = make_div(&doc, "flash");
            let _ = el.set_attribute("data-active", "0");
            let _ = flash_layer.append_child(&el);
            flashes.push(FlashSlot { el, expires_at_ms: 0.0, active: false });
        }
        let _ = shadow.append_child(&flash_layer);

        let sc_layer = make_div(&doc, "sc-layer");
        let _ = sc_layer.set_attribute("data-role", "sc-layer");
        let mut sc_pool = Vec::with_capacity(MAX_SC_POOL);
        for _ in 0..MAX_SC_POOL {
            let el = make_div(&doc, "sc");
            let _ = el.set_attribute("data-active", "0");
            let _ = sc_layer.append_child(&el);
            sc_pool.push(el);
        }
        let _ = shadow.append_child(&sc_layer);

        let box_layer = make_div(&doc, "box-layer");
        let _ = box_layer.set_attribute("data-role", "box-model");
        let make4 = |cls: &str| {
            let arr = [
                make_div(&doc, cls),
                make_div(&doc, cls),
                make_div(&doc, cls),
                make_div(&doc, cls),
            ];
            for e in &arr {
                let _ = box_layer.append_child(e);
            }
            arr
        };
        let margin = make4("band m");
        let border = make4("band b");
        let padding = make4("band p");
        let content = make_div(&doc, "band c");
        let _ = content.set_attribute("data-role", "box-content");
        let outline = make_div(&doc, "band o");
        let _ = outline.set_attribute("data-role", "box-outline");
        let tooltip = make_div(&doc, "tip");
        let _ = tooltip.set_attribute("data-role", "tooltip");
        let _ = box_layer.append_child(&content);
        let _ = box_layer.append_child(&outline);
        let _ = box_layer.append_child(&tooltip);
        let _ = shadow.append_child(&box_layer);

        let hud = make_div(&doc, "hud");
        let _ = hud.set_attribute("data-role", "hud");
        let dot = make_div(&doc, "dot");
        let title = make_div(&doc, "title");
        title.set_text_content(Some("INSPECT"));
        let btn_box = make_btn(&doc, "Box", "box", "");
        let btn_flashes = make_btn(&doc, "Flashes", "flashes", "");
        let btn_sc = make_btn(&doc, "SC", "sc", "");
        let btn_pick = make_btn(&doc, "Pick", "pick", "");
        let btn_close = make_btn(&doc, "×", "close", "btn btn-x");
        let stats_el = make_div(&doc, "stats");
        let _ = stats_el.set_attribute("data-role", "stats");
        for child in [&dot, &title, &btn_box, &btn_flashes, &btn_sc, &btn_pick, &stats_el, &btn_close] {
            let _ = hud.append_child(child);
        }
        let _ = shadow.append_child(&hud);

        let inner = Rc::new(RefCell::new(SharedOverlay {
            mount_root,
            host,
            flags,
            bands: BandElements {
                layer: box_layer,
                margin,
                border,
                padding,
                content,
                outline,
                tooltip,
            },
            flashes,
            flash_cursor: 0,
            sc_pool,
            hud: hud.clone(),
            hud_buttons: [
                (InspectorFlags::BOX_MODEL, btn_box),
                (InspectorFlags::PAINT_FLASHES, btn_flashes),
                (InspectorFlags::STACKING_BADGES, btn_sc),
                (InspectorFlags::PICKER_MODE, btn_pick),
            ],
            stats_el,
            pinned_el: None,
            hovered_el: None,
            last_node_count: 0,
            last_commit_us: 0,
            decay_timer_id: None,
            _decay_cb: None,
            picker: None,
        }));

        let inner_hud = Rc::clone(&inner);
        let hud_click = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |ev: web_sys::MouseEvent| {
            let Some(flag_name) = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|el| el.closest("[data-flag]").ok().flatten())
                .and_then(|el| el.get_attribute("data-flag"))
            else {
                return;
            };
            ev.stop_propagation();
            {
                let mut st = inner_hud.borrow_mut();
                let cur = st.flags.get();
                let next = match flag_name.as_str() {
                    "box" => cur.toggle(InspectorFlags::BOX_MODEL),
                    "flashes" => cur.toggle(InspectorFlags::PAINT_FLASHES),
                    "sc" => cur.toggle(InspectorFlags::STACKING_BADGES),
                    "pick" => cur.toggle(InspectorFlags::PICKER_MODE),
                    "close" => InspectorFlags::NONE,
                    _ => cur,
                };
                st.flags.set(next);
                if !next.contains(InspectorFlags::PAINT_FLASHES) {
                    st.clear_flashes();
                }
                if !next.contains(InspectorFlags::STACKING_BADGES) {
                    st.clear_sc_badges();
                }
                st.refresh_box_model();
                st.refresh_hud();
            }
            sync_picker_listeners(&inner_hud);
        });
        let _ = hud.add_event_listener_with_callback("click", hud_click.as_ref().unchecked_ref());
        inner.borrow().refresh_hud();
        sync_picker_listeners(&inner);

        Self { inner, _hud_click: hud_click }
    }

    pub(crate) fn sync_flags_and_view(
        &mut self,
        flags: InspectorFlags,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        _renderer: &WebStoreRenderer,
        _heat: &InspectorHeatTracker,
        node_count: usize,
        commit_us: u64,
    ) {
        {
            let mut st = self.inner.borrow_mut();
            st.flags.set(flags);
            st.last_node_count = node_count;
            st.last_commit_us = commit_us;
            if !flags.contains(InspectorFlags::PAINT_FLASHES) {
                st.clear_flashes();
            }
            st.refresh_sc_badges(live_elements);
            st.refresh_box_model();
            st.refresh_hud();
        }
        sync_picker_listeners(&self.inner);
    }

    pub(crate) fn sync_after_commit(
        &mut self,
        flags: InspectorFlags,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        renderer: &WebStoreRenderer,
        heat: &InspectorHeatTracker,
        node_count: usize,
        commit_us: u64,
    ) {
        let mut flashed_any = false;
        {
            let mut st = self.inner.borrow_mut();
            st.flags.set(flags);
            st.last_node_count = node_count;
            st.last_commit_us = commit_us;
            if flags.contains(InspectorFlags::PAINT_FLASHES) {
                let expiry = now_ms() + FLASH_DURATION_MS;
                let mut touched_slots = [0usize; MAX_FLASH_POOL];
                let mut touched_len = 0usize;
                for &id in heat.active_flashes().iter().take(MAX_FLASH_POOL) {
                    let Some(nh) = heat.heat_of(id) else { continue };
                    if nh.ttl_frames == 0 {
                        continue;
                    }
                    let Some(el) = live_elements.get(&id) else { continue };
                    let r = el.get_bounding_client_rect();
                    if r.width() <= 0.5 || r.height() <= 0.5 {
                        continue;
                    }
                    let color = match SceneDirtyKind::from_u8(nh.last_kind) {
                        SceneDirtyKind::CompositeOnly => "#38bdf8",
                        SceneDirtyKind::PaintOnly => "#f59e0b",
                        SceneDirtyKind::LayoutOrTree => "#ef4444",
                        SceneDirtyKind::None => continue,
                    };
                    let idx = st.flash_cursor % MAX_FLASH_POOL;
                    st.flash_cursor = st.flash_cursor.wrapping_add(1);
                    let slot = &mut st.flashes[idx];
                    slot.active = true;
                    slot.expires_at_ms = expiry;
                    let _ = slot.el.set_attribute("data-active", "1");
                    let _ = slot.el.set_attribute("data-node-id", &id.index().to_string());
                    let s = slot.el.style();
                    let _ = s.set_property("transition", "none");
                    let _ = s.set_property("display", "block");
                    let _ = s.set_property("left", &format!("{:.1}px", r.left()));
                    let _ = s.set_property("top", &format!("{:.1}px", r.top()));
                    let _ = s.set_property("width", &format!("{:.1}px", r.width()));
                    let _ = s.set_property("height", &format!("{:.1}px", r.height()));
                    let _ = s.set_property("border-color", color);
                    let _ = s.set_property("opacity", "1");
                    touched_slots[touched_len] = idx;
                    touched_len += 1;
                }
                if touched_len > 0 {
                    let _ = st.flashes[touched_slots[0]].el.offset_width();
                    for &idx in &touched_slots[..touched_len] {
                        let s = st.flashes[idx].el.style();
                        let _ = s.set_property("transition", "opacity 300ms ease-out");
                        let _ = s.set_property("opacity", "0");
                    }
                    flashed_any = true;
                }
            }
            st.refresh_sc_badges(live_elements);
            if flags.contains(InspectorFlags::BOX_MODEL)
                && let Some(el) = st.pinned_el.clone().or_else(|| st.hovered_el.clone())
            {
                let flushes = el
                    .get_attribute("data-nve-id")
                    .as_deref()
                    .and_then(crate::key_events::parse_dom_node_id)
                    .and_then(|nid| renderer.realized(nid))
                    .map(|r| r.full_style_flushes + r.composite_fast_flushes);
                st.render_box_model_for(&el, flushes);
            }
            st.refresh_hud();
        }
        if flashed_any {
            schedule_flash_decay(&self.inner);
        }
        sync_picker_listeners(&self.inner);
    }
}

impl Drop for WebInspectorOverlay {
    fn drop(&mut self) {
        let mut st = self.inner.borrow_mut();
        st.detach_picker();
        if let Some(id) = st.decay_timer_id.take()
            && let Some(win) = web_sys::window()
        {
            win.clear_timeout_with_handle(id);
        }
        st._decay_cb = None;
        let _ = st
            .hud
            .remove_event_listener_with_callback("click", self._hud_click.as_ref().unchecked_ref());
        st.host.remove();
    }
}
