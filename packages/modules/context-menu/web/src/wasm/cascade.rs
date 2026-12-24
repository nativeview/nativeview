//! Live DOM desktop cascading submenu popover management for `nativeview-context-menu-web`,
//! driven by [`crate::cascade::CascadeHoverState`].

use nativeview_backend_web::WebRootEventSinks;
use nativeview_context_menu::ContextMenuEventBufExt;
use nativeview_context_menu::policy::{menu_padding_y, menu_viewport_margin};
use nativeview_layout::overlay::{Point, Rect};
use nativeview_store::NodeId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::cascade::{CascadeHoverAction, CascadeHoverState};
use crate::menu::{CachedMenuSpec, MenuNavState, render_cascade_panel_html};
use crate::panel::PanelHit;
use crate::wasm::events::resolve_panel_target;
use crate::wasm::triggers::viewport_size;

/// Below this viewport width a submenu replaces its parent panel instead of opening beside it.
const MIN_CASCADE_VIEWPORT_WIDTH: f32 = 480.0;

/// Live side-by-side cascading submenu DOM state owned by [`super::ActivePopover`].
#[derive(Default)]
pub(crate) struct CascadeDom {
    is_rtl: bool,
    pub state: CascadeHoverState,
    sub_element: Option<web_sys::HtmlElement>,
    trigger: Option<web_sys::Element>,
    sub_click_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
    sub_enter_cb: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

impl CascadeDom {
    /// Cascade of a menu whose trigger lays out right-to-left when `is_rtl`.
    pub fn new(is_rtl: bool) -> Self {
        Self { is_rtl, ..Self::default() }
    }

    /// Closes and removes any open cascading submenu popover and detaches its DOM listeners.
    pub fn close(&mut self) {
        self.state.reset();
        self.unmount();
    }

    /// Removes the submenu element but keeps `self.state`.
    fn unmount(&mut self) {
        if let Some(trigger) = self.trigger.take() {
            let _ = trigger.set_attribute("aria-expanded", "false");
        }
        let (click, enter) = (self.sub_click_cb.take(), self.sub_enter_cb.take());
        let Some(el) = self.sub_element.take() else { return };
        for (event, cb) in [("click", click), ("pointerenter", enter)] {
            if let Some(cb) = cb {
                let _ = el.remove_event_listener_with_callback(event, cb.as_ref().unchecked_ref());
            }
        }
        super::hide_top_layer(&el);
        el.remove();
    }

    /// Opens the submenu of a clicked row next to the panel. Returns `false` when the viewport is
    /// too narrow for a second panel and the caller should navigate in place instead.
    #[allow(clippy::too_many_arguments)]
    pub fn open_from_click(
        &mut self,
        sub_id: u32,
        row: &web_sys::Element,
        parent_el: &web_sys::HtmlElement,
        spec: &CachedMenuSpec,
        parent_nav: &MenuNavState,
        node_id: NodeId,
        sinks: &WebRootEventSinks,
    ) -> bool {
        let Some(win) = web_sys::window() else {
            return false;
        };
        let (vw, vh) = viewport_size(&win);
        if vw < MIN_CASCADE_VIEWPORT_WIDTH {
            return false;
        }
        let already_open = self.sub_element.is_some() && self.state.open_submenu_id() == Some(sub_id);
        if !already_open && let CascadeHoverAction::Open(id) = self.state.on_row_click(Some(sub_id)) {
            self.open_submenu(id, spec, parent_nav, parent_el, row, vw, vh, node_id, sinks);
        }
        true
    }

    /// The open cascading submenu popover.
    pub fn panel(&self) -> Option<&web_sys::HtmlElement> {
        self.sub_element.as_ref()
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

    /// Handles `pointermove` on the parent popover on desktop viewports (at least [`MIN_CASCADE_VIEWPORT_WIDTH`] wide),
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
        let (vw, vh) = viewport_size(&win);
        if vw < MIN_CASCADE_VIEWPORT_WIDTH {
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
        let hits = parent_nav.panel_child_hits(spec, true);
        let Some((hit, btn)) = resolve_panel_target(parent_el, &target, &hits) else {
            return;
        };
        // Only item rows (actions, submenu triggers) move the cascade.
        let hovered_sub_id = match hit {
            PanelHit::Submenu(id) => Some(id),
            PanelHit::Action { .. } | PanelHit::DisabledAction => None,
            PanelHit::Back | PanelHit::Inert => return,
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
        self.unmount();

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

        // Inside the stack it inherits the menu's direction, color scheme, and metrics.
        let Some(stack) = parent_el.parent_element() else {
            return;
        };
        let _ = stack.append_child(&el);
        super::show_top_layer(&el);

        let p_rect = parent_el.get_bounding_client_rect();
        let t_rect = trigger_btn.get_bounding_client_rect();
        let s_rect = el.get_bounding_client_rect();
        let (sw, sh) = (s_rect.width() as f32, s_rect.height() as f32);
        let margin = menu_viewport_margin();
        // Overlap the parent's edge, and line up the first submenu row with the row that opened it.
        let overlap = menu_padding_y();
        let after = p_rect.right() as f32 - overlap;
        let before = p_rect.left() as f32 - sw + overlap;
        let left_x = match (after + sw + margin <= vw, before >= margin) {
            (true, false) => after,
            (false, true) => before,
            (fits_after, _) => {
                let x = if self.is_rtl || !fits_after { before } else { after };
                x.clamp(margin, (vw - sw - margin).max(margin))
            }
        };
        let top_y = (t_rect.top() as f32 - menu_padding_y() - 1.0)
            .clamp(margin, (vh - sh - margin).max(margin));
        let _ = el
            .style()
            .set_property("left", &format!("{}px", left_x.round() as i32));
        let _ = el
            .style()
            .set_property("top", &format!("{}px", top_y.round() as i32));

        let enter_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
            super::on_cascade_panel_enter();
        });
        let _ =
            el.add_event_listener_with_callback("pointerenter", enter_cb.as_ref().unchecked_ref());

        let sinks_click = sinks.clone();
        // The panel is re-rendered (and this listener replaced) whenever its rows change.
        let hits = sub_nav.panel_child_hits(spec, false);
        let panel = el.clone();
        let click_cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
            ev.stop_propagation();
            let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            else {
                return;
            };
            if let Some((PanelHit::Action { id: item_id, keep_open }, _)) =
                resolve_panel_target(&panel, &target, &hits)
            {
                sinks_click
                    .emit(|q, sid, ts| q.push_context_menu_action(sid, node_id, ts, item_id));
                if !keep_open {
                    super::close_open_popover(true);
                }
            }
        });
        let _ = el.add_event_listener_with_callback("click", click_cb.as_ref().unchecked_ref());

        let _ = trigger_btn.set_attribute("aria-expanded", "true");
        self.trigger = Some(trigger_btn.clone());
        self.sub_element = Some(el);
        self.sub_enter_cb = Some(enter_cb);
        self.sub_click_cb = Some(click_cb);
    }
}
