//! Transform-free DOM-side `PresenceMode::PopLayout` pinning on `wasm32`.
//!
//! Captures the exact pre-exit border-box geometry of an exiting `PopLayout` root in
//! `before_live_commit` (before the commit mutates layout or reflows siblings), using CSSOM
//! `offsetLeft`/`offsetTop`/`offsetWidth`/`offsetHeight` accumulated to the node's real CSS
//! `position: absolute` containing block (handling positioned parents, `position: static`
//! parents, static ancestors with `transform`/`filter`/`backdrop-filter`/`container-type`,
//! static `<table>`/`<td>` ancestors, intermediate static scroll containers, and percent,
//! container-unit, `calc()`, `auto`, or logical RTL margins), and pins it via a persisted WAAPI
//! hold (`PRESENCE_POP_PIN_ID`) so core-owned inline `style` stays untouched
//! (`[INV:web-plugin-dom-ownership]`).

use std::cell::RefCell;

use js_sys::{Object, Reflect};
use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Position};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::{element_hold, set};

/// `id` of the persisted WAAPI geometry hold pinning an exiting `PopLayout` element.
pub const PRESENCE_POP_PIN_ID: &str = "nv-presence-pop-pin";

/// Transform-free border-box coordinates relative to the element's `position: absolute`
/// containing block (with intermediate non-CB scroll offsets subtracted).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PopPinBox {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

thread_local! {
    static PENDING: RefCell<HashMap<(u64, NodeId), PopPinBox>> = RefCell::default();
    static PINS: RefCell<HashMap<(u64, NodeId), Animation>> = RefCell::default();
}

/// Returns `true` when `(inst, node)` already holds an active DOM-side `PopLayout` pin.
pub(crate) fn is_pinned(inst: u64, node: NodeId) -> bool {
    PINS.with(|p| p.borrow().contains_key(&(inst, node)))
}

/// Captures `el`'s transform-free pre-exit geometry for `(inst, node)` before DOM mutations run.
pub(crate) fn capture_before_exit(
    inst: u64,
    store: &NodeStore,
    node: NodeId,
    el: &Element,
    live: &HashMap<NodeId, Element>,
) {
    if is_pinned(inst, node) || !el.is_connected() {
        return;
    }
    if let Some(geom) = measure_transform_free(store, node, el, live) {
        PENDING.with(|m| {
            m.borrow_mut().insert((inst, node), geom);
        });
    }
}

/// Applies the captured (or freshly measured) transform-free `PopLayout` pin onto `el`.
pub(crate) fn apply_pin(
    inst: u64,
    store: &NodeStore,
    node: NodeId,
    el: &Element,
    live: &HashMap<NodeId, Element>,
) {
    if is_pinned(inst, node) || !el.is_connected() {
        return;
    }
    let geom = PENDING
        .with(|m| m.borrow_mut().remove(&(inst, node)))
        .or_else(|| measure_transform_free(store, node, el, live));
    let Some(geom) = geom else {
        return;
    };
    let frame = pin_frame(geom);
    if let Some(anim) = element_hold(el, &frame) {
        anim.set_id(PRESENCE_POP_PIN_ID);
        PINS.with(|p| {
            if let Some(old) = p.borrow_mut().insert((inst, node), anim) {
                old.cancel();
            }
        });
    }
}

/// Cancels and removes any active or pending `PopLayout` pin for `(inst, node)`.
pub(crate) fn unpin(inst: u64, node: NodeId) {
    PENDING.with(|m| {
        m.borrow_mut().remove(&(inst, node));
    });
    PINS.with(|p| {
        if let Some(anim) = p.borrow_mut().remove(&(inst, node)) {
            anim.cancel();
        }
    });
}

/// Cancels and removes every `PopLayout` pin owned by `inst`.
pub(crate) fn unpin_instance(inst: u64) {
    PENDING.with(|m| {
        m.borrow_mut().retain(|&(i, _), _| i != inst);
    });
    PINS.with(|p| {
        let mut map = p.borrow_mut();
        let keys: Vec<(u64, NodeId)> = map.keys().copied().filter(|&(i, _)| i == inst).collect();
        for key in keys {
            if let Some(anim) = map.remove(&key) {
                anim.cancel();
            }
        }
    });
}

fn px(v: f32) -> JsValue {
    let mut s = String::with_capacity(16);
    write_f32(&mut s, if v.is_finite() { v } else { 0.0 });
    s.push_str("px");
    JsValue::from_str(&s)
}

fn pin_frame(g: PopPinBox) -> Object {
    let frame = Object::new();
    let (zero, auto, none) = (px(0.0), JsValue::from_str("auto"), JsValue::from_str("none"));
    set(&frame, "position", &JsValue::from_str("absolute"));
    set(&frame, "left", &px(g.left));
    set(&frame, "top", &px(g.top));
    set(&frame, "right", &auto);
    set(&frame, "bottom", &auto);
    set(&frame, "width", &px(g.width.max(0.0)));
    set(&frame, "height", &px(g.height.max(0.0)));
    set(&frame, "boxSizing", &JsValue::from_str("border-box"));
    for k in ["marginTop", "marginRight", "marginBottom", "marginLeft", "minWidth", "minHeight"] {
        set(&frame, k, &zero);
    }
    set(&frame, "maxWidth", &none);
    set(&frame, "maxHeight", &none);
    frame
}

/// Returns `true` when `anc` establishes a CSS `position: absolute` containing block in the
/// `NodeStore` (`position != static`, non-identity `Transform` or `perspective`, `filter`,
/// `backdrop-filter` / glass plugin, `container-type != Normal`, or `.nv-sv` containment).
fn establishes_abs_cb(store: &NodeStore, anc: NodeId) -> bool {
    store
        .try_row::<Layout>(anc)
        .is_some_and(|l| l.position() != Position::Static)
        || crate::establishes_containing_block(store, anc)
}

/// Cross-realm CSSOM numeric getter (`offsetLeft`/`offsetTop`/`offsetWidth`/`offsetHeight`):
/// works identically for main-document and `<iframe>` HTML elements, returning `None` for `<svg>`.
fn offset_num(el: &Element, prop: &str) -> Option<f32> {
    Reflect::get(el, &JsValue::from_str(prop))
        .ok()
        .and_then(|v| v.as_f64())
        .map(|n| n as f32)
        .filter(|n| n.is_finite())
}

/// Cross-realm CSSOM `offsetParent` getter (safe across `<iframe>` realms where
/// `el instanceof window.HTMLElement` is false).
fn offset_parent_of(el: &Element) -> Option<Element> {
    let v = Reflect::get(el, &JsValue::from_str("offsetParent")).ok()?;
    (!v.is_null() && !v.is_undefined() && v.is_object()).then(|| v.unchecked_into::<Element>())
}

/// Detects whether an outside-`NodeStore` `<body>` element is positioned (establishing its own
/// containing block distinct from the initial containing block) without reading computed styles.
fn is_positioned_body(body: &Element, el: &Element) -> bool {
    if offset_num(el, "offsetWidth").is_none() {
        return false;
    }
    let (mut dx, mut dy) = doc_layout_offset(el);
    // Subtract intermediate static scroll container offsets strictly between `el` and `body` so
    // `(dx, dy)` matches `neutralized_relative_rect` even inside scrolled static containers.
    let mut cur = el.parent_element();
    while let Some(anc) = cur {
        if body.is_same_node(Some(&anc)) {
            break;
        }
        dx -= anc.scroll_left() as f32;
        dy -= anc.scroll_top() as f32;
        cur = anc.parent_element();
    }
    let Some((bx, by, _, _)) = neutralized_relative_rect(el, Some(body)) else {
        return false;
    };
    let Some((ix, iy, _, _)) = neutralized_relative_rect(el, None) else {
        return false;
    };
    let body_diff = (bx - ix).abs() + (by - iy).abs();
    if body_diff < 0.5 {
        return false;
    }
    (dx - bx).abs() + (dy - by).abs() < (dx - ix).abs() + (dy - iy).abs()
}

/// Finds the nearest `NodeStore` ancestor establishing `node`'s `position: absolute` containing
/// block (falling back to `el.offsetParent` when the containing block lives outside the store,
/// skipping static `<table>`/`<td>`/`<th>` table offsetParents and honoring positioned `<body>`).
fn abs_containing_block(
    store: &NodeStore,
    node: NodeId,
    el: &Element,
    live: &HashMap<NodeId, Element>,
) -> Option<Element> {
    let mut cur = store.parent(node);
    while let Some(anc) = cur {
        if establishes_abs_cb(store, anc)
            && let Some(cb_el) = live.get(&anc)
        {
            return Some(cb_el.clone());
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    let doc = el.owner_document()?;
    let body = doc.body().map(Element::from);
    let doc_el = doc.document_element();
    let mut cur_op = offset_parent_of(el);
    for _ in 0..64 {
        let op = cur_op?;
        if doc_el.as_ref().is_some_and(|d| op.is_same_node(Some(d))) {
            return None;
        }
        if body.as_ref().is_some_and(|b| op.is_same_node(Some(b))) {
            return is_positioned_body(&op, el).then_some(op);
        }
        // Static `<table>`/`<td>`/`<th>` elements appear in CSSOM `offsetParent` even though they
        // do not establish a `position: absolute` containing block.
        if op.matches("table, td, th").unwrap_or(false) {
            cur_op = offset_parent_of(&op);
            continue;
        }
        return Some(op);
    }
    None
}

/// Transform-free `(left, top)` of `el` in document (ICB) layout coordinates via `offsetParent`
/// chaining (immune to transforms on `el` and every ancestor, and safe across `<iframe>` realms).
fn doc_layout_offset(el: &Element) -> (f32, f32) {
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let mut cur: Option<Element> = Some(el.clone());
    for _ in 0..64 {
        let Some(node) = cur else { break };
        let (Some(ol), Some(ot)) = (offset_num(&node, "offsetLeft"), offset_num(&node, "offsetTop")) else {
            break;
        };
        x += ol;
        y += ot;
        let Some(op) = offset_parent_of(&node) else { break };
        // Add `op`'s border width when stepping past a positioned/table offsetParent.
        let is_doc_root = node.owner_document().is_some_and(|doc| {
            doc.body().is_some_and(|b| op.is_same_node(Some(b.as_ref())))
                || doc.document_element().is_some_and(|d| op.is_same_node(Some(&d)))
        });
        if is_doc_root {
            break;
        }
        x += op.client_left() as f32;
        y += op.client_top() as f32;
        cur = Some(op);
    }
    (x, y)
}

/// Measures `el`'s exact transform-free border box in its `position: absolute` containing block's
/// coordinate space, accounting for intermediate non-CB scroll containers, non-positioned
/// (`position: static`) parents, and static transformed/filtered/table ancestors.
fn measure_transform_free(
    store: &NodeStore,
    node: NodeId,
    el: &Element,
    live: &HashMap<NodeId, Element>,
) -> Option<PopPinBox> {
    let cb = abs_containing_block(store, node, el, live);
    let doc = el.owner_document();
    let body = doc.as_ref().and_then(|d| d.body()).map(Element::from);
    let doc_el = doc.as_ref().and_then(|d| d.document_element());
    if let (Some(ow), Some(oh)) = (offset_num(el, "offsetWidth"), offset_num(el, "offsetHeight")) {
        if ow <= 0.0 && oh <= 0.0 {
            return None;
        }
        let op = offset_parent_of(el);
        let cb_is_body = cb
            .as_ref()
            .is_some_and(|c| body.as_ref().is_some_and(|b| c.is_same_node(Some(b))));
        let (mut left, mut top) = match (&cb, &op) {
            // Fast path: `offsetParent` IS the real containing block.
            (Some(c), Some(o)) if c.is_same_node(Some(o)) => (
                offset_num(el, "offsetLeft").unwrap_or(0.0),
                offset_num(el, "offsetTop").unwrap_or(0.0),
            ),
            // Positioned `<body>` containing block (e.g. through a static `<table>`/`<td>`):
            // `doc_layout_offset` already stops at `<body>`'s padding edge.
            (Some(_), _) if cb_is_body => doc_layout_offset(el),
            // Containing block differs from `offsetParent` (e.g. `position: static` ancestor with
            // `transform` / `filter` / `container-type`, or intermediate `<table>`/`<td>`).
            (Some(c), _) => {
                let (ex, ey) = doc_layout_offset(el);
                let (cx, cy) = doc_layout_offset(c);
                (ex - cx - c.client_left() as f32, ey - cy - c.client_top() as f32)
            }
            // Containing block is the initial containing block (`position: static` chain to root).
            (None, _) => doc_layout_offset(el),
        };
        // Subtract scroll offsets of intermediate static scroll containers strictly between `el`
        // and its containing block `cb` (stopping before `<body>`/`<html>` when `cb.is_none()` so
        // document/viewport scroll is never subtracted from ICB coordinates).
        let mut cur = el.parent_element();
        while let Some(anc) = cur {
            if cb.as_ref().is_some_and(|c| c.is_same_node(Some(&anc))) {
                break;
            }
            if cb.is_none()
                && (body.as_ref().is_some_and(|b| b.is_same_node(Some(&anc)))
                    || doc_el.as_ref().is_some_and(|d| d.is_same_node(Some(&anc))))
            {
                break;
            }
            left -= anc.scroll_left() as f32;
            top -= anc.scroll_top() as f32;
            cur = anc.parent_element();
        }
        // Refine fractional sub-pixels when `el`'s transform-neutralized bounding box agrees with
        // integer CSSOM offsets (proving no ancestor scale/rotation/skew).
        let mut width = ow;
        let mut height = oh;
        if let Some((rx, ry, rw, rh)) = neutralized_relative_rect(el, cb.as_ref())
            && (rw - ow).abs() < 0.6
            && (rh - oh).abs() < 0.6
        {
            width = rw;
            height = rh;
            if (rx - left).abs() < 0.6 && (ry - top).abs() < 0.6 {
                left = rx;
                top = ry;
            }
        }
        return Some(PopPinBox { left, top, width, height });
    }
    // Non-HTML elements (e.g. `<svg>`): neutralize own transforms and compute against `cb`.
    let (left, top, width, height) = neutralized_relative_rect(el, cb.as_ref())?;
    (width > 0.0 || height > 0.0).then_some(PopPinBox { left, top, width, height })
}

/// Temporarily neutralizes `el`'s own transforms via a persisted WAAPI hold and reads its
/// viewport rect relative to `cb` (or the initial containing block when `cb` is `None`).
fn neutralized_relative_rect(el: &Element, cb: Option<&Element>) -> Option<(f32, f32, f32, f32)> {
    let neutral_frame = Object::new();
    let none = JsValue::from_str("none");
    for prop in ["transform", "translate", "scale", "rotate"] {
        set(&neutral_frame, prop, &none);
    }
    let hold = element_hold(el, &neutral_frame);
    let r = el.get_bounding_client_rect();
    if let Some(a) = hold {
        a.cancel();
    }
    let (rw, rh) = (r.width() as f32, r.height() as f32);
    let (rx, ry) = match cb {
        Some(c) => {
            let cr = c.get_bounding_client_rect();
            (
                r.left() as f32 - cr.left() as f32 - c.client_left() as f32 + c.scroll_left() as f32,
                r.top() as f32 - cr.top() as f32 - c.client_top() as f32 + c.scroll_top() as f32,
            )
        }
        None => {
            let win = el.owner_document().and_then(|d| d.default_view()).or_else(web_sys::window);
            let sx = win.as_ref().and_then(|w| w.scroll_x().ok()).unwrap_or(0.0) as f32;
            let sy = win.as_ref().and_then(|w| w.scroll_y().ok()).unwrap_or(0.0) as f32;
            (r.left() as f32 + sx, r.top() as f32 + sy)
        }
    };
    (rx.is_finite() && ry.is_finite() && rw.is_finite() && rh.is_finite()).then_some((rx, ry, rw, rh))
}
