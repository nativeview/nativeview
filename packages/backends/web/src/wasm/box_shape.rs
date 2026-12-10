//! Sparse zero-idle-cost `wasm32` `ResizeObserver` + `<svg data-nv-shape-chrome="1">` inner
//! border overlay manager for custom [`BoxShape`] nodes.
//!
//! Strictly obeys `[INV:web-no-dom-readback]`: tracks every overlay chrome element in Rust and
//! maps `ResizeObserverEntry.target` back to [`NodeId`] via a lazy `js_sys::WeakMap`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::tables::{Layout, Position, Visual};
use nativeview_tables::{BoxShape, BoxShapeRes, BoxShapeView};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};

use crate::css::box_shape::{
    SHAPE_CHROME_ATTR, needs_wasm_box_shape_overlay, write_path_data, write_path_data_view,
    write_visible_border_color,
};
use crate::table_system::shadow::DomShadow;
use crate::wasm::layout_observer::extract_entry_size;

const VECTOR_NS: &str = "http://www.w3.org/2000/svg";

#[wasm_bindgen(inline_js = "
export function nv_supports_css_border_shape() {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('border-shape', 'polygon(0 0)');
}
export function nv_supports_css_border_shape_round() {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('border-shape', 'polygon(round 1px, 0 0, 100% 0, 0 100%)');
}
export function nv_supports_css_corner_shape() {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('corner-shape', 'scoop');
}
")]
extern "C" {
    fn nv_supports_css_border_shape() -> bool;
    fn nv_supports_css_border_shape_round() -> bool;
    fn nv_supports_css_corner_shape() -> bool;
}

struct ShapeEntry {
    el: web_sys::Element,
    shape: BoxShape,
    shape_res_id: ResourceId,
    border_width: f32,
    border_stroke: String,
    outline_sig: (u32, u32, u32),
    needs_rel_pos: bool,
    chrome_el: Option<web_sys::Element>,
    path_el: Option<web_sys::Element>,
    last_w: f32,
    last_h: f32,
    last_clip_path: String,
}

#[derive(Default)]
struct SharedBoxShapeState {
    entries: HashMap<NodeId, ShapeEntry>,
    element_to_id: Option<js_sys::WeakMap>,
    path_scratch: String,
    clip_scratch: String,
    style_scratch: String,
}

struct ActiveShapeObserver {
    observer: web_sys::ResizeObserver,
    _cb: Closure<dyn Fn(js_sys::Array)>,
}

impl Drop for ActiveShapeObserver {
    fn drop(&mut self) { self.observer.disconnect(); }
}

/// Manages the lazy single-instance `ResizeObserver` and internal vector inner border overlays
/// for live DOM nodes with custom `Visual::border_shape`.
#[derive(Default)]
pub(crate) struct BoxShapeOverlayManager {
    shared: Rc<RefCell<SharedBoxShapeState>>,
    observer: Option<ActiveShapeObserver>,
    supports_border_shape: Option<bool>,
    supports_border_shape_round: Option<bool>,
    supports_corner_shape: Option<bool>,
}

impl BoxShapeOverlayManager {
    #[inline]
    pub(crate) fn is_tracked(&self, id: NodeId) -> bool {
        self.shared.try_borrow().is_ok_and(|s| s.entries.contains_key(&id))
    }

    #[inline]
    pub(crate) fn has_chrome_element(&self, parent: NodeId) -> bool {
        self.shared.try_borrow().is_ok_and(|s| s.entries.get(&parent).is_some_and(|e| e.chrome_el.is_some()))
    }

    #[inline]
    pub(crate) fn is_chrome_element(&self, parent: NodeId, el: &web_sys::Element) -> bool {
        self.shared.try_borrow().is_ok_and(|s| {
            s.entries.get(&parent).and_then(|e| e.chrome_el.as_ref()).is_some_and(|c| c.is_same_node(Some(el)))
        })
    }

    /// Re-applies cached CSSOM `clip-path` (and `position: relative` when needed) right after
    /// `sync_full_element` rewrites the element's `style` attribute.
    pub(crate) fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        let Ok(shared) = self.shared.try_borrow() else { return };
        let Some(entry) = shared.entries.get(&id).filter(|e| e.el.is_same_node(Some(el))) else { return };
        if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
            let style = html_el.style();
            if !entry.last_clip_path.is_empty() { let _ = style.set_property("clip-path", &entry.last_clip_path); }
            if entry.needs_rel_pos && entry.chrome_el.is_some() { let _ = style.set_property("position", "relative"); }
        }
    }

    /// Removes `id` from tracking, unobserving its element and detaching any chrome overlay.
    pub(crate) fn remove(&mut self, id: NodeId) -> bool {
        let (removed, empty) = {
            let Ok(mut shared) = self.shared.try_borrow_mut() else { return false };
            let entry = shared.entries.remove(&id);
            if let Some(ref e) = entry {
                unobserve_entry(&self.observer, &shared.element_to_id, e);
                teardown_entry_dom(e);
            }
            (entry.is_some(), shared.entries.is_empty())
        };
        if empty { self.disconnect_observer(); }
        removed
    }

    /// Disconnects the `ResizeObserver` and clears all tracked overlays on unmount / reset.
    pub(crate) fn clear(&mut self) {
        if let Ok(mut shared) = self.shared.try_borrow_mut() {
            for (_, entry) in shared.entries.drain() { teardown_entry_dom(&entry); }
            shared.element_to_id = None;
        }
        self.observer = None;
    }

    /// Reconciles shaped nodes after CSS rules flush in `commit_live_dom`.
    pub(crate) fn sync(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
    ) {
        let vis_tc = changes.table(Visual::slot());
        let has_entries = self.shared.try_borrow().is_ok_and(|s| !s.entries.is_empty());
        if !has_entries && vis_tc.is_none() && changes.created.is_empty() && retagged.is_empty() { return; }

        let mut candidates: Vec<NodeId> = Vec::new();
        for &id in &changes.created { if has_border_shape_row(store, id) { candidates.push(id); } }
        if let Some(tc) = vis_tc {
            for &id in &tc.nodes { if has_border_shape_row(store, id) || self.is_tracked(id) { candidates.push(id); } }
            for &id in &tc.detached { if self.is_tracked(id) { candidates.push(id); } }
        }
        if has_entries {
            if let Some(tc) = changes.table(Layout::slot()) {
                for &id in tc.nodes.iter().chain(&tc.detached) { if self.is_tracked(id) { candidates.push(id); } }
            }
            for &id in retagged { if self.is_tracked(id) || has_border_shape_row(store, id) { candidates.push(id); } }
        }
        if candidates.is_empty() { return; }
        candidates.sort_unstable();
        candidates.dedup();

        let supports = (
            *self.supports_border_shape.get_or_insert_with(nv_supports_css_border_shape),
            *self.supports_border_shape_round.get_or_insert_with(nv_supports_css_border_shape_round),
            *self.supports_corner_shape.get_or_insert_with(nv_supports_css_corner_shape),
        );
        for id in candidates { self.sync_one(doc, store, id, live_elements.get(&id), supports, dom_shadow); }
        if self.shared.try_borrow().is_ok_and(|s| s.entries.is_empty()) { self.disconnect_observer(); }
    }

    fn sync_one(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        id: NodeId,
        el_opt: Option<&web_sys::Element>,
        supports: (bool, bool, bool),
        dom_shadow: &mut DomShadow,
    ) {
        let Some(el) = el_opt.filter(|_| store.is_live(id)) else {
            if self.remove(id) { dom_shadow.invalidate_attr(id, "style"); }
            return;
        };
        let Some(vis) = store.try_row::<Visual>(id) else {
            if self.remove(id) { dom_shadow.invalidate_attr(id, "style"); }
            return;
        };
        let shape_res_id = vis.border_shape();
        let shape_view = (!shape_res_id.is_none())
            .then(|| store.resource::<BoxShapeRes>(shape_res_id))
            .flatten()
            .filter(|&s| needs_wasm_box_shape_overlay(s, supports.0, supports.1, supports.2));
        let Some(shape_view) = shape_view else {
            if self.remove(id) { dom_shadow.invalidate_attr(id, "style"); }
            return;
        };

        let bw = if vis.border_width().is_finite() && vis.border_width() > 0.0 { vis.border_width() } else { 0.0 };
        let mut border_stroke = String::new();
        if bw > 0.0 { let _ = write_visible_border_color(store, id, vis, &mut border_stroke); }
        let outline_sig = (vis.outline_width().to_bits(), vis.outline_color().0, vis.outline_offset().to_bits());
        let needs_rel_pos = !border_stroke.is_empty() && store.try_row::<Layout>(id).map_or(true, |l| l.position() == Position::Static);

        if !self.ensure_observer() { return; }
        let Ok(mut shared) = self.shared.try_borrow_mut() else { return };
        let SharedBoxShapeState { entries, element_to_id, path_scratch, clip_scratch, style_scratch } = &mut *shared;

        if let Some(entry) = entries.get_mut(&id) {
            if !entry.el.is_same_node(Some(el)) {
                unobserve_entry(&self.observer, element_to_id, entry);
                if let Some(c) = entry.chrome_el.take() { c.remove(); }
                entry.path_el = None;
                entry.el = el.clone();
                entry.last_w = 0.0;
                entry.last_h = 0.0;
                entry.last_clip_path.clear();
                observe_element(&self.observer, element_to_id, id, el);
            }
            let shape_changed = entry.shape_res_id != shape_res_id;
            if shape_changed { entry.shape = shape_view.to_owned(); entry.shape_res_id = shape_res_id; }
            let paint_changed = (entry.border_width - bw).abs() > 1e-4
                || entry.border_stroke != border_stroke
                || entry.outline_sig != outline_sig
                || entry.needs_rel_pos != needs_rel_pos;
            let was_rel = entry.needs_rel_pos && entry.chrome_el.is_some();
            entry.border_width = bw;
            entry.border_stroke = border_stroke;
            entry.outline_sig = outline_sig;
            entry.needs_rel_pos = needs_rel_pos;
            if was_rel && !needs_rel_pos {
                if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() { let _ = html_el.style().remove_property("position"); }
                dom_shadow.invalidate_attr(id, "style");
            }
            if (shape_changed || paint_changed) && entry.last_w > 0.0 && entry.last_h > 0.0 {
                render_entry_at_size(doc, entry, Some(shape_view), entry.last_w, entry.last_h, path_scratch, clip_scratch, style_scratch);
            }
        } else {
            observe_element(&self.observer, element_to_id, id, el);
            entries.insert(id, ShapeEntry {
                el: el.clone(), shape: shape_view.to_owned(), shape_res_id, border_width: bw,
                border_stroke, outline_sig, needs_rel_pos, chrome_el: None, path_el: None,
                last_w: 0.0, last_h: 0.0, last_clip_path: String::new(),
            });
        }
    }

    fn ensure_observer(&mut self) -> bool {
        if self.observer.is_some() { return true; }
        let shared = Rc::clone(&self.shared);
        let cb = Closure::<dyn Fn(js_sys::Array)>::new(move |entries: js_sys::Array| handle_shape_resize_entries(&shared, &entries));
        match web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
            Ok(observer) => {
                if let Ok(mut guard) = self.shared.try_borrow_mut() && guard.element_to_id.is_none() {
                    guard.element_to_id = Some(js_sys::WeakMap::new());
                }
                self.observer = Some(ActiveShapeObserver { observer, _cb: cb });
                true
            }
            Err(_) => false,
        }
    }

    fn disconnect_observer(&mut self) {
        self.observer = None;
        if let Ok(mut guard) = self.shared.try_borrow_mut() { guard.element_to_id = None; }
    }
}

#[inline]
fn has_border_shape_row(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id) && store.try_row::<Visual>(id).is_some_and(|v| !v.border_shape().is_none())
}

fn observe_element(observer: &Option<ActiveShapeObserver>, element_to_id: &Option<js_sys::WeakMap>, id: NodeId, el: &web_sys::Element) {
    let Some(active) = observer.as_ref() else { return };
    if let Some(map) = element_to_id.as_ref() { let _ = map.set(el.as_ref(), &JsValue::from_f64(id.raw() as f64)); }
    let opts = web_sys::ResizeObserverOptions::new();
    opts.set_box(web_sys::ResizeObserverBoxOptions::BorderBox);
    active.observer.observe_with_options(el, &opts);
}

fn unobserve_entry(observer: &Option<ActiveShapeObserver>, element_to_id: &Option<js_sys::WeakMap>, entry: &ShapeEntry) {
    if let Some(map) = element_to_id.as_ref() { let _ = map.delete(entry.el.as_ref()); }
    if let Some(active) = observer.as_ref() { active.observer.unobserve(&entry.el); }
}

fn teardown_entry_dom(entry: &ShapeEntry) {
    if let Some(ref chrome) = entry.chrome_el { chrome.remove(); }
    if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
        let style = html_el.style();
        let _ = style.remove_property("clip-path");
        if entry.needs_rel_pos { let _ = style.remove_property("position"); }
    }
}

fn handle_shape_resize_entries(shared: &Rc<RefCell<SharedBoxShapeState>>, entries: &js_sys::Array) {
    let len = entries.length();
    if len == 0 { return; }
    let Ok(mut guard) = shared.try_borrow_mut() else { return };
    let SharedBoxShapeState { entries: map, element_to_id, path_scratch, clip_scratch, style_scratch } = &mut *guard;
    let Some(id_map) = element_to_id.as_ref() else { return };
    for i in 0..len {
        let Ok(obs) = entries.get(i).dyn_into::<web_sys::ResizeObserverEntry>() else { continue };
        let target = obs.target();
        if !target.is_connected() { continue; }
        let Some(id) = id_map.get(target.as_ref()).as_f64().and_then(|r| NodeId::from_raw(r as u32)) else { continue };
        let Some(entry) = map.get_mut(&id).filter(|e| e.el.is_same_node(Some(&target))) else { continue };
        let (w, h) = extract_entry_size(&obs);
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 { continue; }
        if (w - entry.last_w).abs() < 0.01 && (h - entry.last_h).abs() < 0.01 { continue; }
        entry.last_w = w;
        entry.last_h = h;
        if let Some(doc) = target.owner_document() {
            render_entry_at_size(&doc, entry, None, w, h, path_scratch, clip_scratch, style_scratch);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_entry_at_size(
    doc: &web_sys::Document,
    entry: &mut ShapeEntry,
    shape_view: Option<BoxShapeView<'_>>,
    w: f32,
    h: f32,
    path_scratch: &mut String,
    clip_scratch: &mut String,
    style_scratch: &mut String,
) {
    path_scratch.clear();
    if let Some(view) = shape_view {
        write_path_data_view(view, 0.0, 0.0, w, h, 0.0, path_scratch);
    } else {
        write_path_data(&entry.shape, 0.0, 0.0, w, h, 0.0, path_scratch);
    }
    if path_scratch.is_empty() { return; }
    clip_scratch.clear();
    clip_scratch.push_str("path('");
    clip_scratch.push_str(path_scratch);
    clip_scratch.push_str("')");
    entry.last_clip_path.clear();
    entry.last_clip_path.push_str(clip_scratch);

    if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
        let style = html_el.style();
        let _ = style.set_property("clip-path", clip_scratch);
        if entry.needs_rel_pos { let _ = style.set_property("position", "relative"); }
    }

    if entry.border_width > 0.0 && !entry.border_stroke.is_empty() {
        let (chrome, path) = match (&entry.chrome_el, &entry.path_el) {
            (Some(c), Some(p)) => (c.clone(), p.clone()),
            _ => {
                let (Ok(chrome), Ok(path)) = (doc.create_element_ns(Some(VECTOR_NS), "svg"), doc.create_element_ns(Some(VECTOR_NS), "path")) else { return };
                let _ = chrome.set_attribute(SHAPE_CHROME_ATTR, "1");
                let _ = chrome.set_attribute("aria-hidden", "true");
                let _ = path.set_attribute("fill", "none");
                let _ = path.set_attribute("stroke-linejoin", "round");
                let _ = chrome.append_child(&path);
                let _ = entry.el.append_child(&chrome);
                entry.chrome_el = Some(chrome.clone());
                entry.path_el = Some(path.clone());
                (chrome, path)
            }
        };
        if chrome.parent_element().as_ref() != Some(&entry.el) { let _ = entry.el.append_child(&chrome); }
        style_scratch.clear();
        style_scratch.push_str("position:absolute;left:-");
        write_f32(style_scratch, entry.border_width);
        style_scratch.push_str("px;top:-");
        write_f32(style_scratch, entry.border_width);
        style_scratch.push_str("px;width:");
        write_f32(style_scratch, w);
        style_scratch.push_str("px;height:");
        write_f32(style_scratch, h);
        style_scratch.push_str("px;pointer-events:none;overflow:visible");
        let _ = chrome.set_attribute("style", style_scratch);

        style_scratch.clear();
        style_scratch.push_str("0 0 ");
        write_f32(style_scratch, w);
        style_scratch.push(' ');
        write_f32(style_scratch, h);
        let _ = chrome.set_attribute("viewBox", style_scratch);
        let _ = path.set_attribute("d", path_scratch);
        let _ = path.set_attribute("stroke", &entry.border_stroke);
        style_scratch.clear();
        write_f32(style_scratch, entry.border_width * 2.0);
        let _ = path.set_attribute("stroke-width", style_scratch);
    } else if let Some(chrome) = entry.chrome_el.take() {
        chrome.remove();
        entry.path_el = None;
    }
}
