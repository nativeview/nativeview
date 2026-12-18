//! Live DOM desktop cascading submenu popover management for `nativeview-context-menu-web`,
//! driven by [`crate::cascade::CascadeHoverState`].

use nativeview_backend_web::WebRootEventSinks;
use nativeview_context_menu::ContextMenuEventBufExt;
use nativeview_layout::overlay::{Point, Rect};
use nativeview_store::NodeId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::cascade::{CascadeHoverAction, CascadeHoverState};
use crate::menu::{CachedMenuSpec, MenuNavState, render_cascade_panel_html};
use crate::panel::PanelHit;

/// Live side-by-side cascading submenu DOM state owned by [`super::wasm::ActivePopover`].
#[derive(Default)]
pub(crate) struct CascadeDom {
    pub state: CascadeHoverState,
    sub_element: Option<web_sys::HtmlElement>,
    sub_click_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
    sub_enter_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

impl CascadeDom {
    /// Closes and removes any open cascading submenu popover and detaches its DOM listeners.
    pub fn close(&mut self) {
        self.state.reset();
        if let Some(el) = self.sub_element.take() {
            if let Some(cb) = self.sub_click_cb.take() {
                let _ = el.remove_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
            }
            if let Some(cb) = self.sub_enter_cb.take() {
                let _ = el.remove_event_listener_with_callback(
                    "pointerenter",
                    cb.as_ref().unchecked_ref(),
                );
            }
            super::wasm::hide_top_layer(&el);
            el.remove();
        } else {
            self.sub_click_cb = None;
            self.sub_enter_cb = None;
        }
    }

    /// Returns the live viewport bounding rect of the open cascading submenu popover, if any.
    fn sub_rect(&self) -> Option<Rect> {
        let el = self.sub_element.as_ref()?;
        let r = el.get_bounding_client_rect();
        Some(Rect::new(
            r.left() as f32,
            r.top() as f32,
            r.width() as f32,
            r.height() as f32,
        ))
    }

    /// Handles `pointermove` on the parent popover on desktop viewports (`innerWidth >= 480`),
    /// opening/holding/closing the side-by-side cascading submenu via [`CascadeHoverState`].
    pub fn handle_parent_pointer_move(
        &mut self,
        ev: &web_sys::Event,
        parent_el: &web_sys::HtmlElement,
        spec: &CachedMenuSpec,
        parent_nav: &MenuNavState,
        node_id: NodeId,
        sinks: &WebRootEventSinks,
    ) {
        let Some(win) = web_sys::window() else {
            return;
        };
        let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1024.0) as f32;
        let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(768.0) as f32;
        if vw < 480.0 {
            return;
        }

        // Bypass hover corridor on touch pointers.
        if let Some(pe) = ev.dyn_ref::<web_sys::PointerEvent>()
            && pe.pointer_type() == "touch"
        {
            return;
        }
        let Some(me) = ev.dyn_ref::<web_sys::MouseEvent>() else {
            return;
        };
        let cursor = Point::new(me.client_x() as f32, me.client_y() as f32);

        let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
            return;
        };
        let Some(child) = nativeview_backend_web::owned_child_index(parent_el, &target) else {
            return;
        };
        // Only item rows (actions, submenu triggers) move the cascade.
        let hovered_sub_id = match parent_nav.panel_hits(spec, true).get(child).copied() {
            Some(PanelHit::Submenu(id)) => Some(id),
            Some(PanelHit::Action { .. } | PanelHit::DisabledAction) => None,
            Some(PanelHit::Back | PanelHit::Inert) | None => return,
        };
        let Some(btn) = parent_el.children().item(child as u32) else {
            return;
        };
        let sub_rect = self.sub_rect();

        match self.state.on_row_hover(hovered_sub_id, cursor, sub_rect) {
            CascadeHoverAction::Hold | CascadeHoverAction::None => {}
            CascadeHoverAction::Close => self.close(),
            CascadeHoverAction::Open(sub_id) => {
                self.open_submenu(sub_id, spec, parent_nav, parent_el, &btn, vw, vh, node_id, sinks);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_submenu(
        &mut self,
        sub_id: u32,
        spec: &CachedMenuSpec,
        parent_nav: &MenuNavState,
        parent_el: &web_sys::HtmlElement,
        trigger_btn: &web_sys::Element,
        vw: f32,
        vh: f32,
        node_id: NodeId,
        sinks: &WebRootEventSinks,
    ) {
        // Tear down previous cascade element while keeping `self.state`.
        if let Some(old) = self.sub_element.take() {
            if let Some(cb) = self.sub_click_cb.take() {
                let _ =
                    old.remove_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
            }
            if let Some(cb) = self.sub_enter_cb.take() {
                let _ = old.remove_event_listener_with_callback(
                    "pointerenter",
                    cb.as_ref().unchecked_ref(),
                );
            }
            super::wasm::hide_top_layer(&old);
            old.remove();
        }

        let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let Ok(el_raw) = doc.create_element("div") else {
            return;
        };
        let Ok(el) = el_raw.dyn_into::<web_sys::HtmlElement>() else {
            return;
        };
        let _ = el.set_attribute("data-nv-cm-popover", "");
        let _ = el.set_attribute("data-nv-cm-cascade", "true");
        let _ = el.set_attribute("popover", "manual");
        let _ = el.set_attribute("role", "menu");

        let mut sub_nav = parent_nav.clone();
        sub_nav.submenu_path.push(sub_id);
        sub_nav.focused_index = None;
        let mut html = String::new();
        render_cascade_panel_html(spec, &sub_nav, &mut html);
        el.set_inner_html(&html);

        if let Some(body) = doc.body() {
            let _ = body.append_child(&el);
        }
        super::wasm::show_top_layer(&el);

        let p_rect = parent_el.get_bounding_client_rect();
        let t_rect = trigger_btn.get_bounding_client_rect();
        let s_rect = el.get_bounding_client_rect();
        let sw = s_rect.width() as f32;
        let sh = s_rect.height() as f32;
        let margin = 8.0_f32;
        let right_x = p_rect.right() as f32 - 2.0;
        let left_x = if right_x + sw + margin <= vw {
            right_x
        } else {
            (p_rect.left() as f32 - sw + 2.0).max(margin)
        };
        let top_y = (t_rect.top() as f32).clamp(margin, (vh - sh - margin).max(margin));
        let _ = el
            .style()
            .set_property("left", &format!("{}px", left_x.round() as i32));
        let _ = el
            .style()
            .set_property("top", &format!("{}px", top_y.round() as i32));

        let enter_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
            super::wasm::on_cascade_panel_enter();
        });
        let _ =
            el.add_event_listener_with_callback("pointerenter", enter_cb.as_ref().unchecked_ref());

        let sinks_click = sinks.clone();
        // The panel is re-rendered (and this listener replaced) whenever its rows change.
        let hits = sub_nav.panel_hits(spec, false);
        let panel = el.clone();
        let click_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
            ev.stop_propagation();
            let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            else {
                return;
            };
            let child = nativeview_backend_web::owned_child_index(&panel, &target);
            if let Some(&PanelHit::Action { id: item_id, keep_open }) = child.and_then(|i| hits.get(i)) {
                sinks_click
                    .emit(|q, sid, ts| q.push_context_menu_action(sid, node_id, ts, item_id));
                if !keep_open {
                    super::wasm::close_open_popover(true);
                }
            }
        });
        let _ = el.add_event_listener_with_callback("click", click_cb.as_ref().unchecked_ref());

        self.sub_element = Some(el);
        self.sub_enter_cb = Some(enter_cb);
        self.sub_click_cb = Some(click_cb);
    }
}
