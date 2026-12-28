//! Isolated ShadowRoot Visual Layout & Recomposition Inspector overlay (`wasm32`).
//!
//! Attaches ONE `<div data-nv-inspector-host>` directly to the owner document's `<body>` —
//! **strictly outside** `mount_root` — so SSR hydration, `collect_ancestors`, and `NodeStore`
//! never observe it. Strictly splits DOM reads from DOM writes so commits trigger at most one
//! batched layout flush when paint-flashes activate.

use crate::dom_view as view;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_layout::{InspectorFlags, InspectorHeatTracker, SceneDirtyKind};
use nativeview_store::{IndexVec, NodeIndex};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;


use view::{
    element_at_point, find_nv_element, make_btn, make_div, now_ms, owner_doc_and_win,
    BandElements, FlashSlot, PickerGuards, ScBadgeRead, SessionGuards, SharedOverlay,
    FLASH_DURATION_MS, MAX_FLASH_POOL, MAX_SC_POOL, OVERLAY_CSS,
};

struct FlashRead {
    node_idx: u32,
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    color: &'static str,
}

pub(crate) struct WebInspectorOverlay {
    inner: Rc<RefCell<SharedOverlay>>,
    _hud_click: Closure<dyn FnMut(web_sys::MouseEvent)>,
}

fn target_is_in_hud(ev_target: Option<web_sys::EventTarget>, st: &SharedOverlay) -> bool {
    ev_target
        .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
        .is_some_and(|n| st.host.contains(Some(&n)) || st.hud.contains(Some(&n)))
}

/// Resolves the target NV element for pointer/mouse/synthetic click events inside `PICKER_MODE`.
/// Synthetic / keyboard `.click()` events report `(0, 0)` with `detail == 0`, so those resolve via
/// `ev.target()` first before falling back to `elementFromPoint`.
fn resolve_picker_target(ev: &web_sys::Event, mount_root: &web_sys::Element) -> Option<web_sys::Element> {
    if let Some(me) = ev.dyn_ref::<web_sys::MouseEvent>() {
        if ev.type_() == "click" && me.client_x() == 0 && me.client_y() == 0 && me.detail() == 0 {
            return find_nv_element(ev.target(), mount_root)
                .or_else(|| element_at_point(0.0, 0.0, mount_root));
        }
        return element_at_point(me.client_x() as f64, me.client_y() as f64, mount_root)
            .or_else(|| find_nv_element(ev.target(), mount_root));
    }
    find_nv_element(ev.target(), mount_root)
}

fn sync_picker_listeners(inner: &Rc<RefCell<SharedOverlay>>) {
    let (want_picker, has_picker, win) = {
        let st = inner.borrow();
        (
            st.flags.get().contains(InspectorFlags::PICKER_MODE),
            st.picker.is_some(),
            owner_doc_and_win(&st.mount_root).map(|(_, w)| w),
        )
    };
    if want_picker == has_picker {
        return;
    }
    if !want_picker {
        inner.borrow_mut().detach_picker();
        return;
    }
    let Some(win) = win else { return };

    let inner_move = Rc::clone(inner);
    let move_cb = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
        let Ok(mut st) = inner_move.try_borrow_mut() else { return };
        if !st.flags.get().contains(InspectorFlags::PICKER_MODE) || target_is_in_hud(ev.target(), &st) {
            return;
        }
        if let Some(el) = resolve_picker_target(ev.unchecked_ref(), &st.mount_root) {
            st.hovered_el = Some(el.clone());
            if st.flags.get().contains(InspectorFlags::BOX_MODEL)
                && let Some(read) = st.read_box_model(&el)
            {
                st.write_box_model(&read, None);
            }
        }
    });

    let inner_sup = Rc::clone(inner);
    let suppress_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        let Ok(st) = inner_sup.try_borrow() else { return };
        if !st.flags.get().contains(InspectorFlags::PICKER_MODE) || target_is_in_hud(ev.target(), &st) {
            return;
        }
        if resolve_picker_target(&ev, &st.mount_root).is_some() {
            ev.prevent_default();
            ev.stop_propagation();
            ev.stop_immediate_propagation();
        }
    });

    let inner_click = Rc::clone(inner);
    let click_cb = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |ev: web_sys::MouseEvent| {
        let detached = {
            let Ok(mut st) = inner_click.try_borrow_mut() else { return };
            if !st.flags.get().contains(InspectorFlags::PICKER_MODE) || target_is_in_hud(ev.target(), &st) {
                return;
            }
            if let Some(hit) = resolve_picker_target(ev.unchecked_ref(), &st.mount_root) {
                ev.prevent_default();
                ev.stop_propagation();
                ev.stop_immediate_propagation();
                st.pinned_el = Some(hit.clone());
                st.hovered_el = Some(hit.clone());
                // DevTools semantics: clicking pins the node and exits PICKER_MODE so subsequent
                // pointer motion never unpins it.
                let next = st.flags.get().without(InspectorFlags::PICKER_MODE);
                st.flags.set(next);
                if next.contains(InspectorFlags::BOX_MODEL)
                    && let Some(read) = st.read_box_model(&hit)
                {
                    st.write_box_model(&read, None);
                }
                st.refresh_hud();
                Some((next, st.on_flags_change.clone()))
            } else {
                None
            }
        };
        if let Some((next, on_flags_change)) = detached {
            inner_click.borrow_mut().detach_picker();
            if let Some(cb) = on_flags_change {
                cb(next);
            }
        }
    });

    let _ = win.add_event_listener_with_callback_and_bool("pointermove", move_cb.as_ref().unchecked_ref(), true);
    for ev in ["pointerdown", "pointerup", "mousedown", "mouseup", "contextmenu"] {
        let _ = win.add_event_listener_with_callback_and_bool(ev, suppress_cb.as_ref().unchecked_ref(), true);
    }
    let _ = win.add_event_listener_with_callback_and_bool("click", click_cb.as_ref().unchecked_ref(), true);
    inner.borrow_mut().picker = Some(PickerGuards {
        _move: move_cb,
        _suppress: suppress_cb,
        _click: click_cb,
    });
}

type CloseCallbacks = (Option<Rc<dyn Fn()>>, Option<(Rc<dyn Fn(InspectorFlags)>, InspectorFlags)>);

fn close_from_overlay(st: &mut SharedOverlay) -> CloseCallbacks {
    st.flags.set(InspectorFlags::NONE);
    st.teardown_dom();
    (st.on_close.clone(), st.on_flags_change.clone().map(|cb| (cb, InspectorFlags::NONE)))
}

fn attach_session_guards(inner: &Rc<RefCell<SharedOverlay>>) {
    let Some((doc, win)) = owner_doc_and_win(&inner.borrow().mount_root) else { return };
    let inner_esc = Rc::clone(inner);
    let escape_cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        if ev.key() != "Escape" || ev.repeat() || ev.is_composing() { return; }
        let outcome = {
            let Ok(mut st) = inner_esc.try_borrow_mut() else { return };
            let cur = st.flags.get();
            if cur.contains(InspectorFlags::PICKER_MODE) {
                let next = cur.without(InspectorFlags::PICKER_MODE);
                st.flags.set(next);
                st.hovered_el = None;
                st.refresh_box_model();
                st.refresh_hud();
                Some((true, None, st.on_flags_change.clone().map(|cb| (cb, next))))
            } else if st.pinned_el.is_some() {
                st.pinned_el = None;
                st.hovered_el = None;
                st.hide_box_model();
                Some((false, None, None))
            } else if cur.is_enabled() {
                let (close_cb, flags_cb) = close_from_overlay(&mut st);
                Some((false, close_cb, flags_cb))
            } else {
                None
            }
        };
        let Some((detach_picker, close_cb, flags_cb)) = outcome else { return };
        ev.prevent_default();
        ev.stop_propagation();
        if detach_picker { inner_esc.borrow_mut().detach_picker(); }
        if let Some((cb, next)) = flags_cb { cb(next); }
        if let Some(cb) = close_cb { cb(); }
    });

    let inner_pos = Rc::clone(inner);
    let reposition_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        if let Ok(st) = inner_pos.try_borrow() {
            st.refresh_box_and_sc(false, false);
        }
    });

    let inner_clr = Rc::clone(inner);
    let clear_hover_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        let Ok(mut st) = inner_clr.try_borrow_mut() else { return };
        if st.hovered_el.take().is_some() && st.pinned_el.is_none() {
            st.hide_box_model();
        }
    });

    let _ = win.add_event_listener_with_callback_and_bool("keydown", escape_cb.as_ref().unchecked_ref(), true);
    let _ = win.add_event_listener_with_callback_and_bool("scroll", reposition_cb.as_ref().unchecked_ref(), true);
    let _ = win.add_event_listener_with_callback("resize", reposition_cb.as_ref().unchecked_ref());
    let _ = win.add_event_listener_with_callback("blur", clear_hover_cb.as_ref().unchecked_ref());
    if let Some(de) = doc.document_element() {
        let _ = de.add_event_listener_with_callback("pointerleave", clear_hover_cb.as_ref().unchecked_ref());
    }
    inner.borrow_mut().session_guards = Some(SessionGuards {
        _escape: escape_cb,
        _reposition: reposition_cb,
        _clear_hover: clear_hover_cb,
    });
}

fn schedule_flash_decay(inner: &Rc<RefCell<SharedOverlay>>) {
    let win = {
        let st = inner.borrow();
        if st.decay_timer_id.is_some() {
            return;
        }
        owner_doc_and_win(&st.mount_root).map(|(_, w)| w)
    };
    let Some(win) = win else { return };
    let inner_cb = Rc::clone(inner);
    let cb = Closure::<dyn FnMut()>::new(move || {
        let reschedule = {
            let Ok(mut st) = inner_cb.try_borrow_mut() else { return };
            st.decay_timer_id = None;
            let now = owner_doc_and_win(&st.mount_root).map_or(0.0, |(_, w)| now_ms(&w));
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
    pub(crate) fn attach(
        mount_root: web_sys::Element,
        flags: Rc<Cell<InspectorFlags>>,
        on_close: Option<Rc<dyn Fn()>>,
        on_flags_change: Option<Rc<dyn Fn(InspectorFlags)>>,
    ) -> Self {
        let (doc, _) = owner_doc_and_win(&mount_root).expect("mount_root owner document & window");
        let host: web_sys::HtmlElement = doc
            .create_element("div")
            .expect("inspector host")
            .unchecked_into();
        let _ = host.set_attribute("data-nv-inspector-host", "1");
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
            let arr = [make_div(&doc, cls), make_div(&doc, cls), make_div(&doc, cls), make_div(&doc, cls)];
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
            on_close,
            on_flags_change,
            bands: BandElements { layer: box_layer, margin, border, padding, content, outline, tooltip },
            flashes,
            flash_cursor: 0,
            sc_pool,
            sc_elements: Vec::new(),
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
            session_guards: None,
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
            let (close_cb, flags_cb) = {
                let mut st = inner_hud.borrow_mut();
                let cur = st.flags.get();
                if flag_name == "close" {
                    close_from_overlay(&mut st)
                } else {
                    let next = match flag_name.as_str() {
                        "box" => cur.toggle(InspectorFlags::BOX_MODEL),
                        "flashes" => cur.toggle(InspectorFlags::PAINT_FLASHES),
                        "sc" => cur.toggle(InspectorFlags::STACKING_BADGES),
                        "pick" => cur.toggle(InspectorFlags::PICKER_MODE),
                        _ => cur,
                    };
                    if !cur.contains(InspectorFlags::PICKER_MODE)
                        && next.contains(InspectorFlags::PICKER_MODE)
                    {
                        st.pinned_el = None;
                    }
                    st.flags.set(next);
                    if !next.contains(InspectorFlags::PAINT_FLASHES) {
                        st.clear_flashes();
                    }
                    st.refresh_box_and_sc(true, true);
                    st.refresh_hud();
                    let notify = (next != cur)
                        .then(|| st.on_flags_change.clone().map(|cb| (cb, next)))
                        .flatten();
                    (None, notify)
                }
            };
            if let Some((cb, next)) = flags_cb {
                cb(next);
            }
            if let Some(cb) = close_cb {
                cb();
            } else {
                sync_picker_listeners(&inner_hud);
            }
        });
        let _ = hud.add_event_listener_with_callback("click", hud_click.as_ref().unchecked_ref());
        attach_session_guards(&inner);
        inner.borrow().refresh_hud();
        sync_picker_listeners(&inner);

        Self { inner, _hud_click: hud_click }
    }

    pub(crate) fn sync_flags_and_view(
        &mut self,
        flags: InspectorFlags,
        sc_candidates: &[NodeId],
        live_elements: &HashMap<NodeId, web_sys::Element>,
        node_count: usize,
        commit_us: u64,
    ) {
        {
            let mut st = self.inner.borrow_mut();
            let prev = st.flags.get();
            if !prev.contains(InspectorFlags::PICKER_MODE) && flags.contains(InspectorFlags::PICKER_MODE) {
                st.pinned_el = None;
            }
            st.flags.set(flags);
            st.last_node_count = node_count;
            st.last_commit_us = commit_us;

            // Phase 1: Read only.
            let mut sc_reads: Vec<ScBadgeRead> = Vec::with_capacity(MAX_SC_POOL);
            st.read_sc_badges(sc_candidates, live_elements, &mut sc_reads);
            let box_read = flags
                .contains(InspectorFlags::BOX_MODEL)
                .then(|| st.pinned_el.as_ref().or(st.hovered_el.as_ref()).and_then(|e| st.read_box_model(e)))
                .flatten();

            // Phase 2: Write only.
            if !flags.contains(InspectorFlags::PAINT_FLASHES) {
                st.clear_flashes();
            }
            st.write_sc_badges(&sc_reads);
            match box_read.as_ref() {
                Some(b) => st.write_box_model(b, None),
                None => st.hide_box_model(),
            }
            st.refresh_hud();
        }
        sync_picker_listeners(&self.inner);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_after_commit(
        &mut self,
        flags: InspectorFlags,
        sc_candidates: &[NodeId],
        live_elements: &HashMap<NodeId, web_sys::Element>,
        node_flushes: &IndexVec<NodeIndex, (NodeId, u64, u64)>,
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

            // Phase 1: Pure DOM READS (zero writes while querying layout/computed style).
            let mut flash_reads: Vec<FlashRead> = Vec::new();
            if flags.contains(InspectorFlags::PAINT_FLASHES) {
                flash_reads.reserve(heat.active_flashes().len().min(MAX_FLASH_POOL));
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
                    flash_reads.push(FlashRead {
                        node_idx: id.index() as u32,
                        left: r.left(),
                        top: r.top(),
                        width: r.width(),
                        height: r.height(),
                        color,
                    });
                }
            }
            let mut sc_reads: Vec<ScBadgeRead> = Vec::with_capacity(MAX_SC_POOL);
            st.read_sc_badges(sc_candidates, live_elements, &mut sc_reads);
            let box_target = flags
                .contains(InspectorFlags::BOX_MODEL)
                .then(|| st.pinned_el.clone().or_else(|| st.hovered_el.clone()))
                .flatten();
            let box_read = box_target.as_ref().and_then(|el| {
                let read = st.read_box_model(el)?;
                let flushes = nativeview_backend_web::key_events::parse_dom_node_id(&read.nid)
                    .and_then(|nid| node_flushes.get(nid.node_index()).filter(|&&(o, _, _)| o == nid))
                    .map(|&(_, count, _)| count);
                Some((read, flushes))
            });

            // Phase 2: Pure DOM WRITES (zero reads).
            let expiry = owner_doc_and_win(&st.mount_root)
                .map_or(FLASH_DURATION_MS, |(_, w)| now_ms(&w) + FLASH_DURATION_MS);
            let mut touched_slots = [0usize; MAX_FLASH_POOL];
            let mut touched_len = 0usize;
            for fr in &flash_reads {
                let idx = st.flash_cursor % MAX_FLASH_POOL;
                st.flash_cursor = st.flash_cursor.wrapping_add(1);
                let slot = &mut st.flashes[idx];
                slot.active = true;
                slot.expires_at_ms = expiry;
                let _ = slot.el.set_attribute("data-active", "1");
                let _ = slot.el.set_attribute("data-node-id", &fr.node_idx.to_string());
                let s = slot.el.style();
                let _ = s.set_property("transition", "none");
                let _ = s.set_property("display", "block");
                let _ = s.set_property("left", &format!("{:.1}px", fr.left));
                let _ = s.set_property("top", &format!("{:.1}px", fr.top));
                let _ = s.set_property("width", &format!("{:.1}px", fr.width));
                let _ = s.set_property("height", &format!("{:.1}px", fr.height));
                let _ = s.set_property("border-color", fr.color);
                let _ = s.set_property("opacity", "1");
                touched_slots[touched_len] = idx;
                touched_len += 1;
            }
            st.write_sc_badges(&sc_reads);
            if let Some((ref read, flushes)) = box_read {
                st.write_box_model(read, flushes);
            } else if !flags.contains(InspectorFlags::BOX_MODEL) {
                st.hide_box_model();
            }
            st.refresh_hud();

            // Phase 3: ONE single layout flush to kick off CSS opacity fade-out on all new flashes.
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
        if flashed_any {
            schedule_flash_decay(&self.inner);
        }
    }

    pub(crate) fn set_on_close(&self, cb: Option<Rc<dyn Fn()>>) {
        self.inner.borrow_mut().on_close = cb;
    }

    pub(crate) fn set_on_flags_change(&self, cb: Option<Rc<dyn Fn(InspectorFlags)>>) {
        self.inner.borrow_mut().on_flags_change = cb;
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.inner.borrow().host.is_connected()
    }

    pub(crate) fn reset_view(&mut self) {
        let mut st = self.inner.borrow_mut();
        st.cancel_decay_timer();
        st.clear_flashes();
        st.clear_sc_badges();
        st.sc_elements.clear();
        st.hide_box_model();
        st.pinned_el = None;
        st.hovered_el = None;
        st.last_node_count = 0;
        st.refresh_hud();
    }
}

impl Drop for WebInspectorOverlay {
    fn drop(&mut self) {
        let mut st = self.inner.borrow_mut();
        let _ = st.hud.remove_event_listener_with_callback(
            "click",
            self._hud_click.as_ref().unchecked_ref(),
        );
        st.teardown_dom();
    }
}
