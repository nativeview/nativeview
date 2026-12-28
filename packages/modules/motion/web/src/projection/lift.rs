//! Top-layer lifting and ghost marking for [`super::dom`], without touching the state the
//! backend owns on its elements (`style`, `class`, `aria-*`: `[INV:web-plugin-dom-ownership]`)
//! and without reading the DOM back (`[INV:web-no-dom-readback]`):
//!
//! - A lifted element gets the plugin attribute [`LIFT_ATTR`], `popover="manual"` +
//!   `showPopover()` (top layer; the backend's `:where(.nv[popover])` reset and this module's
//!   sheet keep the UA popover box styles away), and its fixed viewport box as a persisted Web
//!   Animation (`position`, insets, size, margins; `z-index` when the browser has no popovers).
//! - Its in-flow slot is kept by a placeholder `<div>` this module creates: it carries the
//!   node's structural CSS (margins, flex / grid placement) from the `NodeStore`, pinned to the
//!   measured size, in a `<style>` child scoped to its own [`PLACEHOLDER_ATTR`] key.
//! - A ghost (a cross-fading or covered source) is `inert`: no hit testing, focus, or
//!   accessibility tree.
//!
//! Its `<style>` elements carry the page's CSP `nonce` like the backend's own sheets.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use js_sys::Object;
use nativeview_backend_web::document_host::create_style_element;
use nativeview_engine::LayoutRect;
use wasm_bindgen::JsValue;
use web_sys::{Animation, Element};

use crate::waapi_dom::{call0, element_hold, set};

/// Marks a lifted element.
pub(super) const LIFT_ATTR: &str = "data-nv-proj-lift";
/// Key of a placeholder (and of its scoped rule).
pub(super) const PLACEHOLDER_ATTR: &str = "data-nv-proj-ph";
/// `id` of the projection sheet in `<head>`.
const SHEET_ID: &str = "nv-projection";
/// UA `[popover]` box styles reset at zero specificity in the backend's base layer, so a lifted
/// element keeps its own padding, border, colors, and overflow.
const SHEET_CSS: &str = concat!(
    "@layer nv-base{:where([data-nv-proj-lift][popover]){padding:0;border:none;",
    "background:transparent;color:inherit;overflow:visible}}",
);

/// An element lifted into the top layer for a shared-element flight.
pub(super) struct Lifted {
    el: Element,
    placeholder: Element,
    geometry: Option<Animation>,
    /// Current fixed viewport box applied to `el`.
    rect: LayoutRect,
    /// Last observed viewport `(x, y)` of `placeholder`; scroll deltas shift `rect` by the
    /// exact delta of the placeholder rather than assuming `placeholder` sits at `rect`.
    placeholder_origin: Option<(f32, f32)>,
    popover: bool,
}

impl Lifted {
    /// Lifts `el` (laid out at viewport `rect`) above every clip and stacking context, leaving a
    /// placeholder with the node's structural CSS `placement` in its slot. `None` when `el` is
    /// already in the top layer (an open popover or modal dialog) or detached.
    pub(super) fn lift(el: &Element, rect: LayoutRect, placement: &str) -> Option<Self> {
        // Top-layer state is browser-owned (light dismiss, Escape).
        if el.matches(":popover-open, :modal").unwrap_or(false) {
            return None;
        }
        let (parent, doc) = (el.parent_node()?, el.owner_document()?);
        install_sheet(&doc);
        let placeholder = placeholder(&doc, rect, placement)?;
        parent.insert_before(&placeholder, Some(el)).ok()?;
        let _ = el.set_attribute(LIFT_ATTR, "");
        let popover = nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::Popover)
            && el.set_attribute("popover", "manual").is_ok()
            && call0(el, "showPopover")
            // A cancelled `beforetoggle` leaves it closed.
            && el.matches(":popover-open").unwrap_or(false);
        if !popover {
            let _ = el.remove_attribute("popover");
        }
        let geometry = element_hold(el, &geometry_frame(rect, popover));
        let placeholder_origin = placeholder_origin(&placeholder);
        Some(Self { el: el.clone(), placeholder, geometry, rect, placeholder_origin, popover })
    }

    /// Document owning the in-flow placeholder (where capture-phase scroll events arrive).
    pub(super) fn document(&self) -> Option<web_sys::Document> {
        self.placeholder.owner_document()
    }

    /// Shifts the lifted fixed box by its placeholder's viewport movement since the last
    /// measurement (for window or scroll-container scrolling while the flight is running).
    ///
    /// Creates the replacement WAAPI geometry hold before cancelling the previous one so no
    /// frame paints unpositioned.
    pub(super) fn sync_to_placeholder(&mut self) -> bool {
        let Some((px, py)) = placeholder_origin(&self.placeholder) else {
            return false;
        };
        let Some((prev_x, prev_y)) = self.placeholder_origin else {
            self.placeholder_origin = Some((px, py));
            return false;
        };
        let (dx, dy) = (px - prev_x, py - prev_y);
        if dx.abs() < 0.05 && dy.abs() < 0.05 {
            return false;
        }
        let next = LayoutRect { x: self.rect.x + dx, y: self.rect.y + dy, ..self.rect };
        if let Some(replacement) = element_hold(&self.el, &geometry_frame(next, self.popover)) {
            if let Some(prev) = self.geometry.replace(replacement) {
                prev.cancel();
            }
            self.rect = next;
            self.placeholder_origin = Some((px, py));
            return true;
        }
        false
    }

    pub(super) fn rect(&self) -> LayoutRect {
        self.rect
    }

    /// Returns the element to its slot and removes the placeholder.
    pub(super) fn unlift(self) {
        if let Some(g) = self.geometry {
            g.cancel();
        }
        if self.popover {
            call0(&self.el, "hidePopover");
            let _ = self.el.remove_attribute("popover");
        }
        let _ = self.el.remove_attribute(LIFT_ATTR);
        self.placeholder.remove();
    }
}

/// Makes `el` a ghost.
pub(super) fn mark_ghost(el: &Element) -> Element {
    let _ = el.set_attribute("inert", "");
    el.clone()
}

/// Undoes [`mark_ghost`].
pub(super) fn unmark_ghost(el: &Element) {
    let _ = el.remove_attribute("inert");
}

fn install_sheet(doc: &web_sys::Document) {
    if doc.get_element_by_id(SHEET_ID).is_some() {
        return;
    }
    if let (Some(style), Some(head)) = (create_style_element(doc), doc.head()) {
        style.set_id(SHEET_ID);
        style.set_text_content(Some(SHEET_CSS));
        let _ = head.append_child(&style);
    }
}

fn placeholder_origin(placeholder: &Element) -> Option<(f32, f32)> {
    if !placeholder.is_connected() {
        return None;
    }
    let r = placeholder.get_bounding_client_rect();
    let (x, y) = (r.left() as f32, r.top() as f32);
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

fn px(v: f32) -> JsValue {
    let mut s = String::with_capacity(12);
    nativeview_abi::num::write_f32(&mut s, v);
    s.push_str("px");
    JsValue::from_str(&s)
}

/// The lifted element's fixed viewport box.
fn geometry_frame(rect: LayoutRect, popover: bool) -> Object {
    let frame = Object::new();
    let (zero, auto, none) = (px(0.0), JsValue::from_str("auto"), JsValue::from_str("none"));
    set(&frame, "position", &JsValue::from_str("fixed"));
    set(&frame, "left", &px(rect.x));
    set(&frame, "top", &px(rect.y));
    set(&frame, "right", &auto);
    set(&frame, "bottom", &auto);
    set(&frame, "width", &px(rect.width));
    set(&frame, "height", &px(rect.height));
    set(&frame, "boxSizing", &JsValue::from_str("border-box"));
    for k in ["marginTop", "marginRight", "marginBottom", "marginLeft", "minWidth", "minHeight"] {
        set(&frame, k, &zero);
    }
    set(&frame, "maxWidth", &none);
    set(&frame, "maxHeight", &none);
    if !popover {
        set(&frame, "zIndex", &JsValue::from_str("2147483647"));
    }
    frame
}

/// An invisible, inert `<div>` that takes the lifted node's slot: the node's structural CSS,
/// pinned to its border box.
fn placeholder(doc: &web_sys::Document, rect: LayoutRect, placement: &str) -> Option<Element> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let key = NEXT.fetch_add(1, Ordering::Relaxed);
    let ph = doc.create_element("div").ok()?;
    let sheet = create_style_element(doc)?;
    let mut css = String::with_capacity(placement.len() + 320);
    let _ = write!(css, "[{PLACEHOLDER_ATTR}=\"{key}\"]{{{placement};width:");
    nativeview_abi::num::write_f32(&mut css, rect.width);
    css.push_str("px;height:");
    nativeview_abi::num::write_f32(&mut css, rect.height);
    css.push_str(concat!(
        "px;min-width:0;min-height:0;max-width:none;max-height:none;flex:none;",
        "box-sizing:border-box;visibility:hidden;pointer-events:none;transform:none;",
        "transition:none;animation:none;anchor-name:none;view-transition-name:none}",
    ));
    sheet.set_text_content(Some(&css));
    let _ = ph.set_attribute(PLACEHOLDER_ATTR, &key.to_string());
    let _ = ph.set_attribute("inert", "");
    ph.append_child(&sheet).ok()?;
    Some(ph)
}
