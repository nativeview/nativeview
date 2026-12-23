//! `wasm32` live DOM top-layer Popover stack mount (`Menu` + hoisted live `Preview` + interactive
//! `MenuAccessory` views), roving-focus keyboard navigation, document light-dismiss, trigger focus
//! restoration, programmatic `dismiss_revision`, and live deferred resolution updates.

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::WebRootEventSinks;
use nativeview_context_menu::policy::{CONTEXT_MENU_MAX_WIDTH_PX, CONTEXT_MENU_MIN_WIDTH_PX};
use nativeview_context_menu::{ContextMenuEventBufExt, MenuAccessory, PreviewConfig};
use nativeview_store::NodeId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavOutcome, MenuNavState, render_menu_html};
use crate::panel::PanelHit;
use crate::stack::{WebStackSizes, build_popover_css, layout_web_stack, preview_border_radius};
use crate::wasm_cascade::CascadeDom;
pub(crate) use crate::wasm_triggers::{attach_root_listeners, hide_top_layer, show_top_layer};
use crate::wasm_triggers::{HoistedSlot, focus_active_item, hoist_node_into_slot, viewport_size};

pub(crate) struct ActivePopover {
    pub node_id: NodeId,
    pub open_dismiss_revision: u32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub root: web_sys::Element,
    pub nav: MenuNavState,
    pub stack_el: web_sys::HtmlElement,
    pub element: web_sys::HtmlElement,
    hoisted_preview: Option<HoistedSlot>,
    hoisted_accessories: Vec<(usize, HoistedSlot)>,
    preview_snapshot: Option<PreviewConfig>,
    accessories_snapshot: Vec<MenuAccessory>,
    preview_click_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
    pub cascade: CascadeDom,
    pub sinks: WebRootEventSinks,
    pub requested_deferred: Vec<u32>,
    pub previous_focus: Option<web_sys::HtmlElement>,
    click_cb: Closure<dyn FnMut(web_sys::Event)>,
    move_cb: Closure<dyn FnMut(web_sys::Event)>,
    key_cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    stack_key_cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    doc_pointerdown: Option<(web_sys::Document, Closure<dyn FnMut(web_sys::Event)>)>,
}

impl ActivePopover {
    fn restore_hoisted(&mut self) {
        if let Some(pv) = self.hoisted_preview.take() {
            if let Some(cb) = self.preview_click_cb.take() {
                let _ = pv
                    .slot_el
                    .remove_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
            }
            pv.restore();
        } else {
            self.preview_click_cb = None;
        }
        for (_, acc) in self.hoisted_accessories.drain(..) {
            acc.restore();
        }
    }

    fn detach_listeners(&mut self) {
        self.cascade.close();
        self.restore_hoisted();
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
        let _ = self.stack_el.remove_event_listener_with_callback(
            "keydown",
            self.stack_key_cb.as_ref().unchecked_ref(),
        );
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

thread_local! {
    static ACTIVE_POPOVER: RefCell<Option<ActivePopover>> = const { RefCell::new(None) };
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

fn mount_hoisted_extras(
    doc: &web_sys::Document,
    root: &web_sys::Element,
    stack_el: &web_sys::HtmlElement,
    spec: &CachedMenuSpec,
    node_id: NodeId,
    sinks: &WebRootEventSinks,
) -> (
    Option<HoistedSlot>,
    Option<Closure<dyn FnMut(web_sys::Event)>>,
    Vec<(usize, HoistedSlot)>,
) {
    let mut used = Vec::with_capacity(1 + spec.accessories.len());
    let mut preview_slot = None;
    let mut preview_cb = None;

    if let Some(pv) = spec.preview
        && let Some(pv_node_id) = pv.custom_node_id
        && let Ok(raw) = doc.create_element("div")
        && let Ok(slot_el) = raw.dyn_into::<web_sys::HtmlElement>()
    {
        let _ = slot_el.set_attribute("class", "nv-cm-preview-slot");
        let _ = slot_el.set_attribute("data-nv-cm-popover", "true");
        let _ = slot_el.set_attribute("data-nv-cm-preview", "true");
        let radius = preview_border_radius(&pv);
        let _ = slot_el
            .style()
            .set_property("border-radius", &format!("{radius}px"));
        if pv.width.is_finite() && pv.width > 0.0 {
            let _ = slot_el
                .style()
                .set_property("width", &format!("{}px", pv.width));
        }
        if pv.height.is_finite() && pv.height > 0.0 {
            let _ = slot_el
                .style()
                .set_property("height", &format!("{}px", pv.height));
        }
        if let Some(hoisted) =
            hoist_node_into_slot(doc, root, stack_el, &slot_el, pv_node_id, &mut used)
        {
            let sinks_pv = sinks.clone();
            let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
                ev.stop_propagation();
                sinks_pv.emit(|q, sid, ts| q.push_context_menu_preview_commit(sid, node_id, ts));
                close_open_popover(true);
            });
            let _ = slot_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
            let _ = stack_el.append_child(&slot_el);
            preview_slot = Some(hoisted);
            preview_cb = Some(cb);
        }
    }

    let mut accessories = Vec::with_capacity(spec.accessories.len());
    for (idx, acc) in spec.accessories.iter().enumerate() {
        let Ok(raw) = doc.create_element("div") else {
            continue;
        };
        let Ok(slot_el) = raw.dyn_into::<web_sys::HtmlElement>() else {
            continue;
        };
        let _ = slot_el.set_attribute("class", "nv-cm-accessory-slot");
        if acc.interactive {
            let _ = slot_el.set_attribute("data-nv-cm-popover", "true");
        }
        let _ = slot_el.set_attribute("data-nv-cm-accessory", "true");
        let _ = slot_el.set_attribute(
            "data-interactive",
            if acc.interactive { "true" } else { "false" },
        );
        let _ = slot_el.style().set_property(
            "pointer-events",
            if acc.interactive { "auto" } else { "none" },
        );
        if let Some(hoisted) =
            hoist_node_into_slot(doc, root, stack_el, &slot_el, acc.node_id, &mut used)
        {
            let _ = stack_el.append_child(&slot_el);
            accessories.push((idx, hoisted));
        }
    }

    (preview_slot, preview_cb, accessories)
}

fn position_stack(
    root: &web_sys::Element,
    panel_el: &web_sys::HtmlElement,
    preview: Option<&HoistedSlot>,
    accessories: &[(usize, HoistedSlot)],
    spec: &CachedMenuSpec,
    anchor_x: f32,
    anchor_y: f32,
) {
    let Some(win) = web_sys::window() else {
        return;
    };
    let viewport = viewport_size(&win);
    let panel_rect = panel_el.get_bounding_client_rect();
    let preview_sz = preview.map(|pv| {
        let r = pv.slot_el.get_bounding_client_rect();
        (r.width() as f32, r.height() as f32)
    });
    let acc_sizes: Vec<(usize, (f32, f32))> = accessories
        .iter()
        .map(|(idx, acc)| {
            let r = acc.slot_el.get_bounding_client_rect();
            (*idx, (r.width() as f32, r.height() as f32))
        })
        .collect();
    let sizes = WebStackSizes {
        menu: (panel_rect.width() as f32, panel_rect.height() as f32),
        preview: preview_sz,
        accessories: acc_sizes,
    };
    let is_rtl = root.matches(":dir(rtl)").unwrap_or(false);
    let layout = layout_web_stack(spec, anchor_x, anchor_y, viewport, &sizes, is_rtl);

    let _ = panel_el
        .style()
        .set_property("left", &format!("{}px", layout.menu.x.round() as i32));
    let _ = panel_el
        .style()
        .set_property("top", &format!("{}px", layout.menu.y.round() as i32));

    if let (Some(pv_slot), Some(pv_rect)) = (preview, layout.preview) {
        let _ = pv_slot
            .slot_el
            .style()
            .set_property("left", &format!("{}px", pv_rect.x.round() as i32));
        let _ = pv_slot
            .slot_el
            .style()
            .set_property("top", &format!("{}px", pv_rect.y.round() as i32));
    }

    for (idx, acc_slot) in accessories {
        if let Some((_, r)) = layout.accessories.iter().find(|(k, _)| k == idx) {
            let _ = acc_slot
                .slot_el
                .style()
                .set_property("left", &format!("{}px", r.x.round() as i32));
            let _ = acc_slot
                .slot_el
                .style()
                .set_property("top", &format!("{}px", r.y.round() as i32));
        }
    }
}

/// Refreshes an already-open popover in place when `ContextMenu` spec or `deferred_resolution`
/// updates from Rust, re-clamping roving focus, updating hoisted extras, and requesting newly
/// introduced deferred IDs. Closes cleanly if `dismiss_revision` changed.
pub(crate) fn refresh_open_popover_if_matching(node: NodeId, spec: &CachedMenuSpec) {
    let action = ACTIVE_POPOVER.with(|slot| {
        let mut guard = slot.borrow_mut();
        let active = guard.as_mut()?;
        if active.node_id != node {
            return None;
        }
        if spec.dismiss_revision != active.open_dismiss_revision {
            return Some((active.sinks.clone(), Vec::new(), true));
        }
        active.cascade.close();
        active.nav.reclamp_focus(spec);
        let mut html = String::new();
        render_menu_html(spec, &active.nav, &mut html);
        active.element.set_inner_html(&html);

        if active.preview_snapshot != spec.preview || active.accessories_snapshot != spec.accessories {
            active.restore_hoisted();
            if let Some(doc) = active.root.owner_document() {
                let (pv, pv_cb, accs) = mount_hoisted_extras(
                    &doc,
                    &active.root,
                    &active.stack_el,
                    spec,
                    node,
                    &active.sinks,
                );
                active.hoisted_preview = pv;
                active.preview_click_cb = pv_cb;
                active.hoisted_accessories = accs;
                active.preview_snapshot = spec.preview;
                active.accessories_snapshot = spec.accessories.clone();
            }
        }

        position_stack(
            &active.root,
            &active.element,
            active.hoisted_preview.as_ref(),
            &active.hoisted_accessories,
            spec,
            active.anchor_x,
            active.anchor_y,
        );
        focus_active_item(&active.element);

        let mut fresh = Vec::new();
        for &def_id in &spec.pending_deferred_ids {
            if !active.requested_deferred.contains(&def_id) {
                active.requested_deferred.push(def_id);
                fresh.push(def_id);
            }
        }
        Some((active.sinks.clone(), fresh, false))
    });
    if let Some((sinks, fresh, should_close)) = action {
        if should_close {
            close_open_popover(true);
            return;
        }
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

/// Closes any currently open popover, restores hoisted DOM elements, removes all attached event
/// listeners, restores trigger focus, and emits `WillClose` + `DidClose` when `emit_events` is `true`.
pub(crate) fn close_open_popover(emit_events: bool) {
    let closed = ACTIVE_POPOVER.with(|slot| slot.borrow_mut().take());
    let Some(mut active) = closed else {
        return;
    };
    active.detach_listeners();
    hide_top_layer(&active.stack_el);
    active.stack_el.remove();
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
}

pub(crate) fn open_popover_for_node(
    root: &web_sys::Element,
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
    let Some(doc) = root.owner_document().or_else(|| win.document()) else { return };
    ensure_popover_stylesheet(&doc);

    let previous_focus = doc
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        .or(trigger_el);

    let (vw, vh) = viewport_size(&win);
    let est_w = f32::from(CONTEXT_MENU_MIN_WIDTH_PX).min(f32::from(CONTEXT_MENU_MAX_WIDTH_PX));
    let est_h = ((spec.items.len().max(1) as f32) * 34.0 + 16.0).min(vh * 0.75);
    let nav = MenuNavState::open(&spec, client_x, client_y, est_w, est_h, vw, vh);

    sinks.emit(|q, sid, ts| q.push_context_menu_will_open(sid, node_id, ts));

    let Ok(stack_raw) = doc.create_element("div") else {
        return;
    };
    let Ok(stack_el) = stack_raw.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    let _ = stack_el.set_attribute("popover", "manual");
    let _ = stack_el.set_attribute("data-nv-cm-stack", "true");

    let Ok(raw_el) = doc.create_element("div") else {
        return;
    };
    let Ok(el) = raw_el.dyn_into::<web_sys::HtmlElement>() else {
        return;
    };
    let _ = el.set_attribute("class", "nv-cm-panel");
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
    let _ = stack_el.append_child(&el);

    let (hoisted_preview, preview_click_cb, hoisted_accessories) =
        mount_hoisted_extras(&doc, root, &stack_el, &spec, node_id, sinks);

    // Mount inside `root` so clicks/events inside hoisted interactive `MenuAccessory` subtrees
    // bubble directly to `RootEventDelegator` while `showPopover()` lifts the whole stack into
    // the browser's CSS Top Layer.
    let _ = root.append_child(&stack_el);
    show_top_layer(&stack_el);

    position_stack(
        root,
        &el,
        hoisted_preview.as_ref(),
        &hoisted_accessories,
        &spec,
        client_x,
        client_y,
    );
    focus_active_item(&el);

    let pending = spec.pending_deferred_ids.clone();

    let specs_click = Arc::clone(specs);
    let sinks_click = sinks.clone();
    let click_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        ev.stop_propagation();
        let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
            return;
        };
        let action = ACTIVE_POPOVER.with(|slot| {
            let mut guard = slot.borrow_mut();
            let active = guard.as_mut()?;
            let map = specs_click.lock().unwrap_or_else(|e| e.into_inner());
            let (s, _) = map.get(&active.node_id)?;
            let child = nativeview_backend_web::owned_child_index(&active.element, &target)?;
            match active.nav.panel_hits(s, true).get(child).copied()? {
                PanelHit::DisabledAction | PanelHit::Inert => return None,
                PanelHit::Action { id, keep_open } => return Some((active.node_id, id, keep_open)),
                PanelHit::Back => {
                    let _ = active.nav.handle_key(s, "ArrowLeft");
                }
                PanelHit::Submenu(sub_id) => {
                    active.nav.submenu_path.push(sub_id);
                    let rows = active.nav.active_rows(s);
                    active.nav.focused_index = rows.iter().position(FlatMenuRow::is_focusable);
                }
            }
            let mut html = String::new();
            render_menu_html(s, &active.nav, &mut html);
            active.element.set_inner_html(&html);
            position_stack(
                &active.root,
                &active.element,
                active.hoisted_preview.as_ref(),
                &active.hoisted_accessories,
                s,
                active.anchor_x,
                active.anchor_y,
            );
            focus_active_item(&active.element);
            None
        });
        if let Some((nid, item_id, keep_open)) = action {
            sinks_click.emit(|q, sid, ts| q.push_context_menu_action(sid, nid, ts, item_id));
            if !keep_open {
                close_open_popover(true);
            }
        }
    });
    let _ = el.add_event_listener_with_callback("click", click_cb.as_ref().unchecked_ref());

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
                position_stack(
                    &active.root,
                    &active.element,
                    active.hoisted_preview.as_ref(),
                    &active.hoisted_accessories,
                    s,
                    active.anchor_x,
                    active.anchor_y,
                );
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

    let stack_key_cb =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if ev.key() == "Escape" {
                ev.prevent_default();
                ev.stop_propagation();
                close_open_popover(true);
            }
        });
    let _ = stack_el
        .add_event_listener_with_callback("keydown", stack_key_cb.as_ref().unchecked_ref());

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
            open_dismiss_revision: spec.dismiss_revision,
            anchor_x: client_x,
            anchor_y: client_y,
            root: root.clone(),
            nav,
            stack_el,
            element: el,
            hoisted_preview,
            hoisted_accessories,
            preview_snapshot: spec.preview,
            accessories_snapshot: spec.accessories,
            preview_click_cb,
            cascade: CascadeDom::default(),
            sinks: sinks.clone(),
            requested_deferred: pending.clone(),
            previous_focus,
            click_cb,
            move_cb,
            key_cb,
            stack_key_cb,
            doc_pointerdown: Some((doc, doc_cb)),
        });
    });

    // Emit after `ACTIVE_POPOVER` is registered so synchronous deferred resolutions or spec
    // updates flushed inside `sinks.emit` immediately refresh the open popover in place.
    for &deferred_id in &pending {
        sinks.emit(|q, sid, ts| q.push_context_menu_deferred_request(sid, node_id, ts, deferred_id));
    }
    sinks.emit(|q, sid, ts| q.push_context_menu_did_open(sid, node_id, ts));
}
