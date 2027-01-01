//! Top-layer lifting and ghost marking for [`super::dom`], without touching the state the
//! backend owns on its elements (`style`, `class`, `aria-*`: `[INV:web-plugin-dom-ownership]`)
//! and without reading the DOM back (`[INV:web-no-dom-readback]`):
//!
//! - A lifted element gets the plugin attribute [`LIFT_ATTR`], `popover="manual"` +
//!   `showPopover()` (top layer; the backend's `:where(.nv[popover])` reset and this module's
//!   sheet keep the UA popover box styles away), and its fixed viewport box (including resolved
//!   pixel padding when percent/container units were authored) as a persisted Web Animation.
//! - When `popover` top-layer is unavailable and an ancestor traps `position: fixed`, the element
//!   temporarily reparents into `document.body` while inheriting its ancestor's scoped `--nv-*`
//!   palette tokens, direction, color-scheme, and typography via `@layer nv-base` rules inside the
//!   placeholder's `<style>` (removed automatically on `unlift`).
//! - Its in-flow slot is kept by a placeholder `<div>` carrying its Option-5 layered structural,
//!   `show_on`, `@media`, `@container`, and state sizing rules plus non-core `data-*` attributes.
//! - A ghost (a cross-fading or covered source) is `inert`: no hit testing, focus, or
//!   accessibility tree.

use std::sync::atomic::{AtomicU64, Ordering};

use js_sys::{Object, Reflect};
use nativeview_backend_web::document_host::create_style_element;
use nativeview_engine::LayoutRect;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element, Node};

use crate::waapi_dom::{call0, element_hold, set};

use super::placeholder::PlaceholderSpec;

/// Marks a lifted element (value is its unique numeric lift key).
pub(super) const LIFT_ATTR: &str = "data-nv-proj-lift";
/// Key of a placeholder (and of its scoped Option-5 rules).
pub(super) const PLACEHOLDER_ATTR: &str = "data-nv-proj-ph";
/// `id` of the projection sheet in `<head>`.
const SHEET_ID: &str = "nv-projection";
/// Option-5 cascade layer order plus zero-specificity UA `[popover]` box resets, ensuring
/// standalone/iframe documents and shadow roots preserve exact Option-5 cascade ordering even
/// without `NV_BASE_RESET_CSS`.
const SHEET_CSS: &str = concat!(
    "@layer nv-base,nv-s,nv-m,nv-cq,nv-mcq,",
    "nv-st0,nv-st0-m,nv-st0-cq,nv-st0-mcq,",
    "nv-st1,nv-st1-m,nv-st1-cq,nv-st1-mcq,",
    "nv-st2,nv-st2-m,nv-st2-cq,nv-st2-mcq,",
    "nv-st3,nv-st3-m,nv-st3-cq,nv-st3-mcq,",
    "nv-st4,nv-st4-m,nv-st4-cq,nv-st4-mcq,",
    "nv-st5,nv-st5-m,nv-st5-cq,nv-st5-mcq,",
    "nv-st6,nv-st6-m,nv-st6-cq,nv-st6-mcq,",
    "nv-st7,nv-st7-m,nv-st7-cq,nv-st7-mcq,",
    "nv-st8,nv-st8-m,nv-st8-cq,nv-st8-mcq;",
    "@layer nv-base{:where([data-nv-proj-lift][popover]){padding:0;border:0 solid transparent;",
    "background:transparent;color:inherit;overflow:visible}}",
);

/// An element lifted into the top layer for a shared-element flight.
pub(super) struct Lifted {
    el: Element,
    placeholder: Element,
    geometry: Option<Animation>,
    /// Current fixed viewport box applied to `el`.
    rect: LayoutRect,
    /// Per-side resolved physical `[top, right, bottom, left]` pixel padding for `%`/`cq*` sides.
    resolved_padding: Option<[Option<f32>; 4]>,
    /// Original parent node when the non-popover fallback reparented `el` into `<body>` or its
    /// enclosing `ShadowRoot`.
    reparented_origin: Option<Node>,
    /// Last observed viewport `(x, y)` of `placeholder`; scroll deltas shift `rect` by the
    /// exact delta of the placeholder rather than assuming `placeholder` sits at `rect`.
    placeholder_origin: Option<(f32, f32)>,
    popover: bool,
}

impl Lifted {
    /// Lifts `el` (laid out at viewport `rect`) above every clip and stacking context, leaving a
    /// responsive placeholder described by `spec` in its slot. `None` when `el` is already in the
    /// top layer (an open popover or modal dialog) or detached.
    pub(super) fn lift(el: &Element, rect: LayoutRect, spec: &PlaceholderSpec) -> Option<Self> {
        // Top-layer state is browser-owned (light dismiss, Escape).
        if el.matches(":popover-open, :modal").unwrap_or(false) {
            return None;
        }
        let (parent, doc) = (el.parent_node()?, el.owner_document()?);
        let root_node = el.get_root_node();
        let in_shadow_root = !root_node.is_same_node(Some(doc.as_ref()))
            && Reflect::has(&root_node, &JsValue::from_str("host")).unwrap_or(false);
        install_sheet(&doc, in_shadow_root.then_some(&root_node));
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        let key_str = key.to_string();

        let _ = el.set_attribute(LIFT_ATTR, &key_str);
        let popover = nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::Popover)
            && el.set_attribute("popover", "manual").is_ok()
            && call0(el, "showPopover")
            // A cancelled `beforetoggle` leaves it closed.
            && el.matches(":popover-open").unwrap_or(false);
        if !popover {
            let _ = el.remove_attribute("popover");
        }

        let mut reparented_origin = None;
        let placeholder = match build_placeholder(&doc, key, &key_str, rect, spec, !popover && spec.needs_reparent_fallback) {
            Some(ph) => ph,
            None => {
                if popover {
                    call0(el, "hidePopover");
                    let _ = el.remove_attribute("popover");
                }
                let _ = el.remove_attribute(LIFT_ATTR);
                return None;
            }
        };
        if parent.insert_before(&placeholder, Some(el)).is_err() {
            if popover {
                call0(el, "hidePopover");
                let _ = el.remove_attribute("popover");
            }
            let _ = el.remove_attribute(LIFT_ATTR);
            return None;
        }
        if !popover && spec.needs_reparent_fallback {
            // Stay inside the enclosing `ShadowRoot` when lifting inside Shadow DOM so shadow
            // stylesheets remain active; otherwise reparent into `<body>` / `<html>`.
            let reparent_host: Option<Node> = if in_shadow_root {
                Some(root_node)
            } else {
                doc.body()
                    .map(Node::from)
                    .or_else(|| doc.document_element().map(Node::from))
            };
            if let Some(host) = reparent_host
                && !parent.is_same_node(Some(&host))
                && host.append_child(el).is_ok()
            {
                reparented_origin = Some(parent);
            }
        }

        let geometry = element_hold(el, &geometry_frame(rect, popover, spec.resolved_padding));
        let placeholder_origin = placeholder_origin(&placeholder);
        Some(Self {
            el: el.clone(),
            placeholder,
            geometry,
            rect,
            resolved_padding: spec.resolved_padding,
            reparented_origin,
            placeholder_origin,
            popover,
        })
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
        if let Some(replacement) = element_hold(&self.el, &geometry_frame(next, self.popover, self.resolved_padding)) {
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

    /// Returns the element to its slot and removes the placeholder (never stranding a reparented
    /// element in `document.body` if the placeholder or origin was detached during the flight).
    pub(super) fn unlift(self) {
        if let Some(g) = self.geometry {
            g.cancel();
        }
        if self.popover {
            call0(&self.el, "hidePopover");
            let _ = self.el.remove_attribute("popover");
        }
        if let Some(origin) = self.reparented_origin {
            if let Some(ph_parent) = self.placeholder.parent_node() {
                let _ = ph_parent.insert_before(&self.el, Some(&self.placeholder));
            } else if origin.is_connected() {
                let _ = origin.append_child(&self.el);
            } else {
                self.el.remove();
            }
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

fn shadow_has_sheet(shadow_root: &Node) -> bool {
    let Ok(func) = Reflect::get(shadow_root, &JsValue::from_str("getElementById")) else {
        return false;
    };
    let Ok(func) = func.dyn_into::<js_sys::Function>() else {
        return false;
    };
    func.call1(shadow_root, &JsValue::from_str(SHEET_ID))
        .ok()
        .is_some_and(|v| !v.is_null() && !v.is_undefined())
}

fn install_sheet(doc: &web_sys::Document, shadow_root: Option<&Node>) {
    if let Some(sr) = shadow_root {
        if shadow_has_sheet(sr) {
            return;
        }
        if let Some(style) = create_style_element(doc) {
            style.set_id(SHEET_ID);
            style.set_text_content(Some(SHEET_CSS));
            let _ = sr.append_child(&style);
        }
        return;
    }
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
    nativeview_abi::num::write_f32(&mut s, if v.is_finite() { v } else { 0.0 });
    s.push_str("px");
    JsValue::from_str(&s)
}

/// The lifted element's fixed viewport box (pinning ONLY the specific padding sides authored with
/// percent or container-query units, leaving `px`/`vw`/`vh`/`calc(...)` sides untouched).
fn geometry_frame(rect: LayoutRect, popover: bool, resolved_padding: Option<[Option<f32>; 4]>) -> Object {
    let frame = Object::new();
    let (zero, auto, none) = (px(0.0), JsValue::from_str("auto"), JsValue::from_str("none"));
    set(&frame, "position", &JsValue::from_str("fixed"));
    set(&frame, "left", &px(rect.x));
    set(&frame, "top", &px(rect.y));
    set(&frame, "right", &auto);
    set(&frame, "bottom", &auto);
    set(&frame, "width", &px(rect.width.max(0.0)));
    set(&frame, "height", &px(rect.height.max(0.0)));
    set(&frame, "boxSizing", &JsValue::from_str("border-box"));
    for k in ["marginTop", "marginRight", "marginBottom", "marginLeft", "minWidth", "minHeight"] {
        set(&frame, k, &zero);
    }
    set(&frame, "maxWidth", &none);
    set(&frame, "maxHeight", &none);
    if let Some([top, right, bottom, left]) = resolved_padding {
        if let Some(v) = top { set(&frame, "paddingTop", &px(v)); }
        if let Some(v) = right { set(&frame, "paddingRight", &px(v)); }
        if let Some(v) = bottom { set(&frame, "paddingBottom", &px(v)); }
        if let Some(v) = left { set(&frame, "paddingLeft", &px(v)); }
    }
    if !popover {
        set(&frame, "zIndex", &JsValue::from_str("2147483647"));
    }
    frame
}

/// An invisible, inert `<div>` that takes the lifted node's slot with its Option-5 layered
/// structural, `show_on`, `@media`, `@container`, and state sizing rules plus non-core `data-*`
/// selector attributes.
fn build_placeholder(
    doc: &web_sys::Document,
    key: u64,
    key_str: &str,
    rect: LayoutRect,
    spec: &PlaceholderSpec,
    include_inherited_lift: bool,
) -> Option<Element> {
    let ph = doc.create_element("div").ok()?;
    let sheet = create_style_element(doc)?;
    let css = spec.build_css(PLACEHOLDER_ATTR, LIFT_ATTR, key, rect, include_inherited_lift);
    sheet.set_text_content(Some(&css));
    let _ = ph.set_attribute(PLACEHOLDER_ATTR, key_str);
    let _ = ph.set_attribute("inert", "");
    for (attr, val) in &spec.data_attrs {
        let _ = ph.set_attribute(attr, val);
    }
    ph.append_child(&sheet).ok()?;
    Some(ph)
}
