//! Deterministic ToC click-to-scroll + `#hash` URL synchronization and single passive
//! rAF-throttled scroll-spy over `[data-testid="docs-main-scroll"]`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nve_docs::active_heading_for_scroll;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use crate::host::DocsHost;

use super::{DocsWebSession, schedule_session_repaint};

const SCROLL_SPY_OFFSET_PX: f32 = 48.0;

fn find_heading_element(doc: &web_sys::Document, anchor: &str) -> Option<web_sys::Element> {
    if anchor.is_empty() {
        return None;
    }
    if let Some(el) = doc.get_element_by_id(anchor) {
        return Some(el);
    }
    let list = doc.query_selector_all("[data-docs-heading-id]").ok()?;
    for idx in 0..list.length() {
        if let Some(node) = list.item(idx)
            && let Ok(el) = node.dyn_into::<web_sys::Element>()
            && el.get_attribute("data-docs-heading-id").as_deref() == Some(anchor)
        {
            return Some(el);
        }
    }
    None
}

/// Scrolls `[data-testid="docs-main-scroll"]` to `anchor` and optionally syncs `location.hash`
/// via `history.replaceState` without triggering a reload or extra history entry.
pub(super) fn scroll_to_heading_and_sync_hash(
    anchor: &str,
    sync_hash: bool,
    programmatic_scroll_target: &Cell<Option<i32>>,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(doc) = window.document() else {
        return;
    };
    let Some(target) = find_heading_element(&doc, anchor) else {
        return;
    };
    if let Ok(Some(main)) = doc.query_selector("[data-testid=\"docs-main-scroll\"]") {
        let main_top = main.get_bounding_client_rect().top();
        let target_top = target.get_bounding_client_rect().top();
        let next_scroll =
            (f64::from(main.scroll_top()) + (target_top - main_top) - 24.0).max(0.0).round() as i32;
        main.set_scroll_top(next_scroll);
        programmatic_scroll_target.set(Some(main.scroll_top()));
    }
    if sync_hash {
        let desired = format!("#{anchor}");
        let current = window.location().hash().unwrap_or_default();
        if current != desired
            && let Ok(history) = window.history()
        {
            let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&desired));
        }
    }
}

/// Reads the initial `#hash` fragment (without leading `#`), if present.
pub(super) fn initial_url_hash() -> Option<String> {
    let raw = web_sys::window()?.location().hash().ok()?;
    let trimmed = raw.strip_prefix('#').unwrap_or(&raw).trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Single capture-phase passive `scroll` listener on the mount container throttled with
/// `requestAnimationFrame` (zero listener leaks, zero per-frame closure allocations).
pub(super) struct TocScrollSpy {
    container: web_sys::Element,
    listener: Closure<dyn FnMut(web_sys::Event)>,
    alive: Rc<Cell<bool>>,
    _raf_cb: Rc<Closure<dyn FnMut()>>,
}

impl TocScrollSpy {
    pub(super) fn install(
        container: &web_sys::Element,
        host: Rc<DocsHost>,
        session: Weak<RefCell<DocsWebSession>>,
        programmatic_scroll_target: Rc<Cell<Option<i32>>>,
    ) -> Self {
        let alive = Rc::new(Cell::new(true));
        let raf_pending = Rc::new(Cell::new(false));

        let alive_raf = Rc::clone(&alive);
        let pending_raf = Rc::clone(&raf_pending);
        let target_raf = Rc::clone(&programmatic_scroll_target);
        let raf_cb = Rc::new(Closure::<dyn FnMut()>::new(move || {
            pending_raf.set(false);
            if !alive_raf.get() {
                return;
            }
            let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            let Ok(Some(main)) = doc.query_selector("[data-testid=\"docs-main-scroll\"]") else {
                return;
            };
            if let Some(expected) = target_raf.take()
                && (main.scroll_top() - expected).abs() <= 2
            {
                return;
            }
            let Ok(nodes) = main.query_selector_all("[data-docs-heading-id]") else {
                return;
            };
            let count = nodes.length();
            if count == 0 {
                return;
            }
            let main_top = main.get_bounding_client_rect().top();
            let mut headings: Vec<(String, f32)> = Vec::with_capacity(count as usize);
            for idx in 0..count {
                if let Some(node) = nodes.item(idx)
                    && let Ok(el) = node.dyn_into::<web_sys::Element>()
                    && let Some(id) = el.get_attribute("data-docs-heading-id")
                    && !id.is_empty()
                {
                    let rel_top = (el.get_bounding_client_rect().top() - main_top) as f32;
                    headings.push((id, rel_top));
                }
            }
            if headings.is_empty() {
                return;
            }
            let at_bottom = main.scroll_top() > 0
                && main.scroll_top() + main.client_height() >= main.scroll_height() - 2;
            let slices: Vec<(&str, f32)> =
                headings.iter().map(|(id, y)| (id.as_str(), *y)).collect();
            let next_anchor =
                active_heading_for_scroll(&slices, SCROLL_SPY_OFFSET_PX, at_bottom)
                    .map(str::to_owned);
            if host.state_handle().set_scroll_spy_anchor(next_anchor) {
                schedule_session_repaint(session.clone());
            }
        }));

        let raf_for_scroll = Rc::clone(&raf_cb);
        let pending_scroll = Rc::clone(&raf_pending);
        let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
            let is_main = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|el| el.get_attribute("data-testid"))
                .as_deref()
                == Some("docs-main-scroll");
            if !is_main || pending_scroll.get() {
                return;
            }
            if let Some(win) = web_sys::window() {
                pending_scroll.set(true);
                if win
                    .request_animation_frame(raf_for_scroll.as_ref().as_ref().unchecked_ref())
                    .is_err()
                {
                    pending_scroll.set(false);
                }
            }
        });

        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_capture(true);
        opts.set_passive(true);
        let _ = container.add_event_listener_with_callback_and_add_event_listener_options(
            "scroll",
            listener.as_ref().unchecked_ref(),
            &opts,
        );

        Self {
            container: container.clone(),
            listener,
            alive,
            _raf_cb: raf_cb,
        }
    }
}

impl Drop for TocScrollSpy {
    fn drop(&mut self) {
        self.alive.set(false);
        let _ = self.container.remove_event_listener_with_callback_and_bool(
            "scroll",
            self.listener.as_ref().unchecked_ref(),
            true,
        );
    }
}
