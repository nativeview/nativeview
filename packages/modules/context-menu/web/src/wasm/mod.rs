//! `wasm32` live DOM top-layer Popover stack mount (`Menu` + hoisted live `Preview` + interactive
//! `MenuAccessory` views), roving-focus keyboard navigation, document light-dismiss, trigger focus
//! restoration, programmatic `dismiss_revision`, and live deferred resolution updates.

mod cascade;
mod events;
mod scrub;
mod triggers;

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::menu_request::MenuRequest;
use nativeview_backend_web::menu_scrub::{end_scrub, resample_scrub};
use nativeview_backend_web::{MenuInput, WebRootEventSinks};
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, ContextMenuEventBufExt, MenuAccessory, PreviewConfig,
    PreviewSize, StackRect,
};
use nativeview_store::NodeId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::css::build_popover_css;
use crate::menu::{CachedMenuSpec, MenuNavState, render_menu_html};
use crate::stack::{
    StackAnchor, WebStackSizes, accessory_transition_css, layout_web_stack,
    preview_background_css, preview_border_radius, resolved_accessory_edge,
};
use crate::wasm::cascade::CascadeDom;
use crate::wasm::events::{PreviewMount, attach_popover_listeners, strip_node_ids};
pub(crate) use crate::wasm::triggers::{attach_root_listeners, hide_top_layer, show_top_layer};
use crate::wasm::triggers::{
    HoistedSlot, find_node_element, focus_active_item, focus_in_place, hoist_node_into_slot, viewport_size,
};

pub(crate) struct ActivePopover {
    pub node_id: NodeId,
    pub open_dismiss_revision: u32,
    /// Decides the presentation: a menu opened by touch dims the page, lifts a preview, and uses
    /// touch-sized rows; any other is a compact panel next to an item already in plain sight.
    pub input: MenuInput,
    pub anchor: StackAnchor,
    pub is_rtl: bool,
    /// The highlight follows the keyboard (`data-keys`), not the pointer.
    pub keyboard_highlight: bool,
    pub root: web_sys::Element,
    pub nav: MenuNavState,
    pub stack_el: web_sys::HtmlElement,
    pub backdrop_el: Option<web_sys::HtmlElement>,
    pub element: web_sys::HtmlElement,
    pub(crate) hoisted_preview: Option<PreviewMount>,
    pub(crate) hoisted_accessories: Vec<(usize, HoistedSlot)>,
    preview_snapshot: Option<PreviewConfig>,
    pub(crate) accessories_snapshot: Vec<MenuAccessory>,
    preview_click_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
    pub cascade: CascadeDom,
    pub specs: Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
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
        end_scrub();
        self.cascade.close();
        self.restore_hoisted();
        if let Some(backdrop) = self.backdrop_el.take() {
            backdrop.remove();
        }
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

thread_local! {
    static ACTIVE_POPOVER: RefCell<Option<ActivePopover>> = const { RefCell::new(None) };
}

pub(crate) fn with_active_popover<R>(f: impl FnOnce(&mut ActivePopover) -> Option<R>) -> Option<R> {
    ACTIVE_POPOVER.with(|slot| {
        let mut guard = slot.borrow_mut();
        f(guard.as_mut()?)
    })
}

pub(crate) fn on_cascade_panel_enter() {
    with_active_popover(|active| {
        active.cascade.on_enter_submenu_panel();
        Some(())
    });
}

pub(crate) fn on_cascade_dwell_timeout() {
    with_active_popover(|active| {
        let map = active.specs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((spec, _)) = map.get(&active.node_id) {
            active.cascade.handle_dwell_timeout(
                &active.element,
                spec,
                &active.nav,
                active.node_id,
                &active.sinks,
            );
        }
        Some(())
    });
}

fn mount_backdrop(
    doc: &web_sys::Document,
    stack_el: &web_sys::HtmlElement,
) -> Option<web_sys::HtmlElement> {
    let el = doc.create_element("div").ok()?.dyn_into::<web_sys::HtmlElement>().ok()?;
    let _ = el.set_attribute("class", "nv-cm-backdrop");
    let _ = el.set_attribute("data-nv-cm-backdrop", "true");
    stack_el.append_child(&el).ok()?;
    Some(el)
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
    input: MenuInput,
    sinks: &WebRootEventSinks,
) -> (
    Option<PreviewMount>,
    Option<Closure<dyn FnMut(web_sys::Event)>>,
    Vec<(usize, HoistedSlot)>,
) {
    let mut used = Vec::with_capacity(1 + spec.accessories.len());
    let mut preview_mount = None;
    let mut preview_cb = None;

    // Only a touch menu covers the page, so only it needs to show again what it acts on. Without a
    // `Preview` it lifts the trigger itself.
    let lifted = (input == MenuInput::Touch).then(|| spec.preview.unwrap_or_default());
    if let Some(pv) = lifted
        && let Ok(raw) = doc.create_element("div")
        && let Ok(slot_el) = raw.dyn_into::<web_sys::HtmlElement>()
    {
        let _ = slot_el.set_attribute("class", "nv-cm-preview-slot");
        let _ = slot_el.set_attribute("data-nv-cm-popover", "true");
        let _ = slot_el.set_attribute("data-nv-cm-preview", "true");
        let radius = preview_border_radius(&pv);
        let _ = slot_el.style().set_property("border-radius", &format!("{radius}px"));
        if let Some(bg_css) = preview_background_css(&pv) {
            let _ = slot_el.style().set_property("background-color", &bg_css);
        }
        if pv.width.is_finite() && pv.width > 0.0 {
            let _ = slot_el.set_attribute("data-sized", "");
            let _ = slot_el.style().set_property("width", &format!("{}px", pv.width));
        }
        if pv.height.is_finite() && pv.height > 0.0 {
            let _ = slot_el.style().set_property("height", &format!("{}px", pv.height));
        }

        let mounted = if let Some(pv_node_id) = pv.custom_node_id {
            hoist_node_into_slot(doc, root, stack_el, &slot_el, pv_node_id, &mut used).map(
                |hoisted| PreviewMount {
                    hoisted: Some(hoisted),
                    slot_el: slot_el.clone(),
                },
            )
        } else {
            let lifts_trigger = pv.target_node_id.is_none();
            find_node_element(root, pv.target_node_id.unwrap_or(node_id)).and_then(|target_el| {
                let size = target_el.get_bounding_client_rect();
                if !(pv.width.is_finite() && pv.width > 0.0) {
                    let _ = slot_el.set_attribute("data-sized", "");
                    let _ = slot_el.style().set_property("width", &format!("{}px", size.width()));
                }
                if !(pv.height.is_finite() && pv.height > 0.0) {
                    let _ = slot_el.style().set_property("height", &format!("{}px", size.height()));
                }
                if lifts_trigger {
                    let _ = slot_el.set_attribute("data-lift", "trigger");
                }
                let clone = target_el.clone_node_with_deep(true).ok()?;
                let clone_el = clone.dyn_into::<web_sys::Element>().ok()?;
                strip_node_ids(&clone_el);
                slot_el.append_child(&clone_el).ok()?;
                Some(PreviewMount {
                    hoisted: None,
                    slot_el: slot_el.clone(),
                })
            })
        };

        if let Some(pm) = mounted {
            let sinks_pv = sinks.clone();
            let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
                ev.stop_propagation();
                sinks_pv.emit(|q, sid, ts| q.push_context_menu_preview_commit(sid, node_id, ts));
                close_open_popover(true);
            });
            let _ = slot_el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
            let _ = stack_el.append_child(&slot_el);
            preview_mount = Some(pm);
            preview_cb = Some(cb);
        }
    }

    let mut accessories = Vec::with_capacity(spec.accessories.len());
    for (idx, acc) in spec.accessories.iter().enumerate() {
        let Ok(raw) = doc.create_element("div") else { continue };
        let Ok(slot_el) = raw.dyn_into::<web_sys::HtmlElement>() else { continue };
        let _ = slot_el.set_attribute("class", "nv-cm-accessory-slot");
        if acc.interactive {
            let _ = slot_el.set_attribute("data-nv-cm-popover", "true");
        }
        let _ = slot_el.set_attribute("data-nv-cm-accessory", "true");
        let _ = slot_el.set_attribute("data-interactive", if acc.interactive { "true" } else { "false" });
        let _ = slot_el
            .style()
            .set_property("pointer-events", if acc.interactive { "auto" } else { "none" });
        if let Some(hoisted) =
            hoist_node_into_slot(doc, root, stack_el, &slot_el, acc.node_id, &mut used)
        {
            let _ = stack_el.append_child(&slot_el);
            accessories.push((idx, hoisted));
        }
    }

    (preview_mount, preview_cb, accessories)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn position_stack(
    panel_el: &web_sys::HtmlElement,
    preview: Option<&PreviewMount>,
    accessories: &[(usize, HoistedSlot)],
    spec: &CachedMenuSpec,
    anchor: StackAnchor,
    is_rtl: bool,
    apply_entrance: bool,
) {
    let Some(win) = web_sys::window() else { return };
    let viewport = viewport_size(&win);
    // Layout size: the bounding rect is scaled down while the entrance animation runs.
    let layout_size = |el: &web_sys::HtmlElement| (el.offset_width() as f32, el.offset_height() as f32);
    let preview_sz = preview.map(|pv| layout_size(&pv.slot_el));
    let acc_sizes: Vec<(usize, (f32, f32))> = accessories
        .iter()
        .map(|(idx, acc)| (*idx, layout_size(&acc.slot_el)))
        .collect();
    let sizes = WebStackSizes {
        menu: layout_size(panel_el),
        preview: preview_sz,
        accessories: acc_sizes,
    };
    let layout = layout_web_stack(spec, anchor, viewport, &sizes, is_rtl);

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
        if spec.preview.is_some_and(|pv| {
            pv.size_mode == PreviewSize::Stretch && !(pv.width.is_finite() && pv.width > 0.0)
        }) {
            let _ = pv_slot.slot_el.set_attribute("data-sized", "");
            let _ = pv_slot
                .slot_el
                .style()
                .set_property("width", &format!("{}px", pv_rect.w.round() as i32));
        }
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
            if let Some(acc) = spec.accessories.get(*idx) {
                let edge = resolved_accessory_edge(acc, *r, &layout);
                if matches!(
                    acc.alignment,
                    AccessoryAlignment::StretchTarget | AccessoryAlignment::StretchScreen
                ) {
                    match edge {
                        AccessoryEdge::Top | AccessoryEdge::Bottom | AccessoryEdge::Auto => {
                            let _ = acc_slot
                                .slot_el
                                .style()
                                .set_property("width", &format!("{}px", r.w.round() as i32));
                            let _ = acc_slot.slot_el.set_attribute("data-stretched", "horizontal");
                        }
                        AccessoryEdge::Leading | AccessoryEdge::Trailing => {
                            let _ = acc_slot
                                .slot_el
                                .style()
                                .set_property("height", &format!("{}px", r.h.round() as i32));
                            let _ = acc_slot.slot_el.set_attribute("data-stretched", "vertical");
                        }
                    }
                }
                if apply_entrance {
                    let delay_ms = acc.transition_delay_ms.raw();
                    if let Some(anim) =
                        accessory_transition_css(acc.transition, edge, delay_ms, is_rtl)
                    {
                        let _ = acc_slot.slot_el.style().set_property("animation", &anim);
                        if delay_ms > 0 {
                            let _ = acc_slot.slot_el.style().set_property(
                                "animation-delay",
                                &format!("{}ms", delay_ms.min(1000)),
                            );
                        }
                    } else {
                        let _ = acc_slot.slot_el.style().set_property("animation", "none");
                    }
                }
            }
        }
    }
}

/// Refreshes an already-open popover in place when `ContextMenu` spec or `deferred_resolution`
/// updates from Rust, re-clamping roving focus, updating hoisted extras, and requesting newly
/// introduced deferred IDs. Closes cleanly if `dismiss_revision` changed.
pub(crate) fn refresh_open_popover_if_matching(node: NodeId, spec: &CachedMenuSpec) {
    let action = with_active_popover(|active| {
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

        let extras_remounted =
            active.preview_snapshot != spec.preview || active.accessories_snapshot != spec.accessories;
        if extras_remounted {
            active.restore_hoisted();
            if let Some(doc) = active.root.owner_document() {
                let (pv, pv_cb, accs) = mount_hoisted_extras(
                    &doc,
                    &active.root,
                    &active.stack_el,
                    spec,
                    node,
                    active.input,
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
            &active.element,
            active.hoisted_preview.as_ref(),
            &active.hoisted_accessories,
            spec,
            active.anchor,
            active.is_rtl,
            extras_remounted,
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
        resample_scrub();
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
    let Some(mut active) = closed else { return };
    active.detach_listeners();
    hide_top_layer(&active.stack_el);
    active.stack_el.remove();
    if let Some(ref prev) = active.previous_focus
        && prev.is_connected()
    {
        focus_in_place(prev);
    }
    if emit_events {
        let node_id = active.node_id;
        active.sinks.emit(|q, sid, ts| {
            q.push_context_menu_will_close(sid, node_id, ts);
            q.push_context_menu_did_close(sid, node_id, ts);
        });
    }
}

/// Whether the page chose a `color-scheme` around `el`. Without one, `light-dark()` is always light,
/// so the menu follows the system instead.
fn declares_color_scheme(win: &web_sys::Window, el: &web_sys::Element) -> bool {
    let scheme = win.get_computed_style(el).ok().flatten().and_then(|s| s.get_property_value("color-scheme").ok());
    scheme.is_none_or(|s| s != "normal")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_popover_for_node(
    root: &web_sys::Element,
    node_id: NodeId,
    MenuRequest { at: [client_x, client_y], input, held }: MenuRequest,
    trigger_el: Option<web_sys::HtmlElement>,
    specs: &Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
    sinks: &WebRootEventSinks,
) {
    let spec = {
        let map = specs.lock().unwrap_or_else(|e| e.into_inner());
        let Some((s, disabled)) = map.get(&node_id) else { return };
        if *disabled { return }
        s.clone()
    };

    close_open_popover(true);

    let Some(win) = web_sys::window() else { return };
    let Some(doc) = root.owner_document().or_else(|| win.document()) else { return };
    ensure_popover_stylesheet(&doc);

    let is_rtl = trigger_el
        .as_ref()
        .map_or(root, |el| el.as_ref())
        .matches(":dir(rtl)")
        .unwrap_or(false);
    let anchor = match (input, trigger_el.as_ref()) {
        (MenuInput::Touch | MenuInput::Keyboard, Some(el)) => {
            let r = el.get_bounding_client_rect();
            StackAnchor::Trigger(StackRect::new(
                r.left() as f32,
                r.top() as f32,
                r.width() as f32,
                r.height() as f32,
            ))
        }
        _ => StackAnchor::Point(client_x, client_y),
    };
    let previous_focus = doc
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        .or(trigger_el);

    let nav = MenuNavState::open(&spec, input == MenuInput::Keyboard);

    sinks.emit(|q, sid, ts| q.push_context_menu_will_open(sid, node_id, ts));

    let Ok(stack_raw) = doc.create_element("div") else { return };
    let Ok(stack_el) = stack_raw.dyn_into::<web_sys::HtmlElement>() else { return };
    let _ = stack_el.set_attribute("popover", "manual");
    let _ = stack_el.set_attribute("data-nv-cm-stack", "true");
    let _ = stack_el.set_attribute("data-input", input.as_str());
    let _ = stack_el.set_attribute("dir", if is_rtl { "rtl" } else { "ltr" });
    if !declares_color_scheme(&win, root) {
        let _ = stack_el.style().set_property("color-scheme", "light dark");
    }
    let backdrop_el =
        (input == MenuInput::Touch).then(|| mount_backdrop(&doc, &stack_el)).flatten();

    let Ok(raw_el) = doc.create_element("div") else { return };
    let Ok(el) = raw_el.dyn_into::<web_sys::HtmlElement>() else { return };
    let _ = el.set_attribute("class", "nv-cm-panel");
    let _ = el.set_attribute("role", "menu");
    let _ = el.set_attribute("data-nv-cm-popover", "true");
    let _ = el.set_attribute("tabindex", "-1");
    if input == MenuInput::Keyboard {
        let _ = el.set_attribute("data-keys", "");
    }

    let mut html = String::new();
    render_menu_html(&spec, &nav, &mut html);
    el.set_inner_html(&html);
    let _ = stack_el.append_child(&el);

    let (hoisted_preview, preview_click_cb, hoisted_accessories) =
        mount_hoisted_extras(&doc, root, &stack_el, &spec, node_id, input, sinks);

    // Mount inside `root` so clicks/events inside hoisted interactive `MenuAccessory` subtrees
    // bubble directly to `RootEventDelegator` while `showPopover()` lifts the whole stack into
    // the browser's CSS Top Layer.
    let _ = root.append_child(&stack_el);
    show_top_layer(&stack_el);

    position_stack(
        &el,
        hoisted_preview.as_ref(),
        &hoisted_accessories,
        &spec,
        anchor,
        is_rtl,
        true,
    );
    focus_active_item(&el);

    let pending = spec.pending_deferred_ids.clone();
    let listeners = attach_popover_listeners(&doc, &stack_el, &el, specs, sinks);

    ACTIVE_POPOVER.with(|slot| {
        *slot.borrow_mut() = Some(ActivePopover {
            node_id,
            open_dismiss_revision: spec.dismiss_revision,
            input,
            anchor,
            is_rtl,
            keyboard_highlight: input == MenuInput::Keyboard,
            root: root.clone(),
            nav,
            stack_el,
            backdrop_el,
            element: el,
            hoisted_preview,
            hoisted_accessories,
            preview_snapshot: spec.preview,
            accessories_snapshot: spec.accessories,
            preview_click_cb,
            cascade: CascadeDom::new(is_rtl),
            specs: Arc::clone(specs),
            sinks: sinks.clone(),
            requested_deferred: pending.clone(),
            previous_focus,
            click_cb: listeners.click_cb,
            move_cb: listeners.move_cb,
            key_cb: listeners.key_cb,
            stack_key_cb: listeners.stack_key_cb,
            doc_pointerdown: Some(listeners.doc_pointerdown),
        });
    });

    if let Some(contact) = held {
        crate::wasm::scrub::begin(root, contact);
    }

    // Emit after `ACTIVE_POPOVER` is registered so synchronous deferred resolutions or spec
    // updates flushed inside `sinks.emit` immediately refresh the open popover in place.
    for &deferred_id in &pending {
        sinks.emit(|q, sid, ts| q.push_context_menu_deferred_request(sid, node_id, ts, deferred_id));
    }
    sinks.emit(|q, sid, ts| q.push_context_menu_did_open(sid, node_id, ts));
}
