//! `wasm32` DOM event listener builders, preview snapshot helpers, and structural target hit
//! resolution for open Web context-menu popovers (zero DOM read-backs or core-owned writes).

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::{MenuInput, WebRootEventSinks};
use nativeview_context_menu::ContextMenuEventBufExt;
use nativeview_store::NodeId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavOutcome, render_menu_html};
use crate::panel::{PanelChild, PanelHit};
use crate::wasm::{close_open_popover, position_stack, with_active_popover};
use crate::wasm::triggers::{HoistedSlot, focus_active_item, focus_in_place};

/// Resolves a DOM click/hover `target` inside `panel_el` against `hits` using only structural
/// child containment (`owned_child_index`), supporting both flat rows and `.nv-cm-grid` groups.
pub(crate) fn resolve_panel_target(
    panel_el: &web_sys::Element,
    target: &web_sys::Element,
    hits: &[PanelChild],
) -> Option<(PanelHit, web_sys::Element)> {
    let idx = nativeview_backend_web::owned_child_index(panel_el, target)?;
    let child_el = panel_el.children().item(idx as u32)?;
    match hits.get(idx)? {
        PanelChild::Single(hit) => Some((*hit, child_el)),
        PanelChild::Group(inner) => {
            let sub_idx = nativeview_backend_web::owned_child_index(&child_el, target)?;
            let btn_el = child_el.children().item(sub_idx as u32)?;
            Some((*inner.get(sub_idx)?, btn_el))
        }
    }
}

pub(crate) fn strip_node_ids(el: &web_sys::Element) {
    let _ = el.remove_attribute("data-nv-id");
    if let Ok(list) = el.query_selector_all("[data-nv-id]") {
        for i in 0..list.length() {
            if let Some(child) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) {
                let _ = child.remove_attribute("data-nv-id");
            }
        }
    }
}

pub(crate) struct PreviewMount {
    pub hoisted: Option<HoistedSlot>,
    pub slot_el: web_sys::HtmlElement,
}

impl PreviewMount {
    pub(crate) fn restore(self) {
        if let Some(hoisted) = self.hoisted {
            hoisted.restore();
        } else {
            self.slot_el.remove();
        }
    }
}

pub(crate) struct PopoverListeners {
    pub click_cb: Closure<dyn FnMut(web_sys::Event)>,
    pub move_cb: Closure<dyn FnMut(web_sys::Event)>,
    pub key_cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    pub stack_key_cb: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
    pub doc_pointerdown: (web_sys::Document, Closure<dyn FnMut(web_sys::Event)>),
}

pub(crate) fn attach_popover_listeners(
    doc: &web_sys::Document,
    stack_el: &web_sys::HtmlElement,
    el: &web_sys::HtmlElement,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
    sinks: &WebRootEventSinks,
) -> PopoverListeners {
    let specs_click = Arc::clone(specs);
    let sinks_click = sinks.clone();
    let click_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        ev.stop_propagation();
        let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
            return;
        };
        let action = with_active_popover(|active| {
            let map = specs_click.lock().unwrap_or_else(|e| e.into_inner());
            let (s, _) = map.get(&active.node_id)?;
            let hits = active.nav.panel_child_hits(s, true);
            let (hit, row_el) = resolve_panel_target(&active.element, &target, &hits)?;
            match hit {
                PanelHit::DisabledAction | PanelHit::Inert => return None,
                PanelHit::Action { id, keep_open } => return Some((active.node_id, id, keep_open)),
                PanelHit::Back => {
                    let _ = active.nav.handle_key(s, "ArrowLeft");
                }
                PanelHit::Submenu(sub_id) => {
                    if active.input != MenuInput::Touch
                        && active.cascade.open_from_click(
                            sub_id, &row_el, &active.element, s, &active.nav, active.node_id, &active.sinks,
                        )
                    {
                        return None;
                    }
                    active.nav.submenu_path.push(sub_id);
                    let rows = active.nav.active_rows(s);
                    active.nav.focused_index = rows.iter().position(FlatMenuRow::is_focusable);
                }
            }
            let mut html = String::new();
            render_menu_html(s, &active.nav, &mut html);
            active.element.set_inner_html(&html);
            position_stack(
                &active.element,
                active.hoisted_preview.as_ref(),
                &active.hoisted_accessories,
                s,
                active.anchor,
                active.is_rtl,
                false,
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
        with_active_popover(|active| {
            // One highlight at a time: it follows the pointer again once the pointer moves.
            if std::mem::take(&mut active.keyboard_highlight) {
                let _ = active.element.remove_attribute("data-keys");
                focus_in_place(&active.element);
            }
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
            Some(())
        });
    });
    let _ = el.add_event_listener_with_callback("pointermove", move_cb.as_ref().unchecked_ref());

    let specs_key = Arc::clone(specs);
    let sinks_key = sinks.clone();
    let key_cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
        let key = ev.key();
        let outcome = with_active_popover(|active| {
            let map = specs_key.lock().unwrap_or_else(|e| e.into_inner());
            let (s, _) = map.get(&active.node_id)?;
            // "Into" and "out of" a submenu follow the reading direction.
            let key = match key.as_str() {
                "ArrowLeft" if active.is_rtl => "ArrowRight",
                "ArrowRight" if active.is_rtl => "ArrowLeft",
                other => other,
            };
            let out = active.nav.handle_key(s, key);
            if matches!(out, MenuNavOutcome::Updated) {
                active.cascade.close();
                let _ = active.element.set_attribute("data-keys", "");
                active.keyboard_highlight = true;
                let mut html = String::new();
                render_menu_html(s, &active.nav, &mut html);
                active.element.set_inner_html(&html);
                position_stack(
                    &active.element,
                    active.hoisted_preview.as_ref(),
                    &active.hoisted_accessories,
                    s,
                    active.anchor,
                    active.is_rtl,
                    false,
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
        let target_el = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        let is_inside = target_el
            .as_ref()
            .and_then(|el| el.closest("[data-nv-cm-popover]").ok().flatten())
            .is_some();
        if !is_inside {
            if target_el
                .as_ref()
                .and_then(|el| el.closest("[data-nv-cm-backdrop]").ok().flatten())
                .is_some()
            {
                ev.prevent_default();
                ev.stop_propagation();
            }
            close_open_popover(true);
        }
    });
    let _ = doc.add_event_listener_with_callback("pointerdown", doc_cb.as_ref().unchecked_ref());

    PopoverListeners {
        click_cb,
        move_cb,
        key_cb,
        stack_key_cb,
        doc_pointerdown: (doc.clone(), doc_cb),
    }
}
