//! Sparse zero-idle-cost `wasm32` `ResizeObserver` + `<svg data-nv-shape-chrome="1">` inner
//! border overlay manager for custom [`BoxShape`] nodes: pixel-fitted `clip-path: path(...)` for
//! a `Visual::border_shape` or `Visual::clip_path` CSS cannot paint exactly, and the vector inner
//! border of a `Visual::border_shape`.
//!
//! Strictly obeys `[INV:web-no-dom-readback]`: tracks every overlay chrome element in Rust and
//! maps `ResizeObserverEntry.target` back to [`NodeId`] via a lazy `js_sys::WeakMap`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_tables::{BoxShape, BoxShapeRes, BoxShapeView};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};

use crate::css::box_shape::{
    BORDER_COLOR_VAR, SHAPE_CHROME_ATTR, active_box_shape, needs_wasm_box_shape_overlay,
    needs_wasm_clip_path_overlay, write_clip_path_path, write_path_data,
};
use crate::table_system::shadow::DomShadow;
use crate::wasm::layout_observer::extract_entry_size;

const VECTOR_NS: &str = "http://www.w3.org/2000/svg";

#[wasm_bindgen(inline_js = "
export function nv_css_supports(cond) {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports(cond);
}
")]
extern "C" {
    /// `CSS.supports(<supports-condition>)`.
    fn nv_css_supports(cond: &str) -> bool;
}

/// Path stroke reading the node's border color custom property, so state and conditional rules
/// recolor the overlay without a re-render.
const STROKE_STYLE: &str = "stroke:var(--nv-bs-bc)";

// `STROKE_STYLE` reads exactly `BORDER_COLOR_VAR`.
const _: () = {
    assert!(STROKE_STYLE.len() == 11 + BORDER_COLOR_VAR.len() + 1);
    let (a, b) = (STROKE_STYLE.as_bytes(), BORDER_COLOR_VAR.as_bytes());
    let mut i = 0;
    while i < b.len() {
        assert!(a[11 + i] == b[i]);
        i += 1;
    }
};

/// One overlay-rendered shape and the `nv.res.box_shape` resource it was materialized from.
struct TrackedShape {
    res: ResourceId,
    shape: BoxShape,
}

/// The `nv.res.box_shape` resource `res` when the overlay must render it: as the `clip_path`
/// (`clip`) or as the `border_shape`, given the cached `CSS.supports` answers.
fn overlay_shape<'s>(
    store: &'s NodeStore,
    res: ResourceId,
    clip: bool,
    supports: &mut Vec<(&'static str, bool)>,
) -> Option<BoxShapeView<'s>> {
    let view = active_box_shape(store, res)?;
    let sup = |cond| css_supports_cached(supports, cond);
    let needed = if clip { needs_wasm_clip_path_overlay(view, sup) } else { needs_wasm_box_shape_overlay(view, sup) };
    needed.then_some(view)
}

/// `view` of `res` as a [`TrackedShape`], reusing `prev` while the resource is unchanged.
/// `changed` is set when the result differs from `prev`.
fn track_shape(
    res: ResourceId,
    view: Option<BoxShapeView<'_>>,
    prev: Option<TrackedShape>,
    changed: &mut bool,
) -> Option<TrackedShape> {
    let next = match (view, prev) {
        (Some(_), Some(p)) if p.res == res => return Some(p),
        (Some(v), _) => Some(TrackedShape { res, shape: v.to_owned() }),
        (None, None) => return None,
        (None, Some(_)) => None,
    };
    *changed = true;
    next
}

struct ShapeEntry {
    el: web_sys::Element,
    /// `Visual::border_shape` needing the overlay (clip when no `clip_path`, vector border).
    border: Option<TrackedShape>,
    /// `Visual::clip_path` needing a pixel-fitted `clip-path: path(...)`.
    clip: Option<TrackedShape>,
    border_width: f32,
    /// A `Visual::clip_path` exists: it owns `clip-path`, so the border shape never sets it.
    explicit_clip: bool,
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
    /// Cached `CSS.supports` answers per `@supports` condition.
    supports: Vec<(&'static str, bool)>,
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

    /// Re-applies the cached CSSOM `clip-path` right after `sync_full_element` rewrites the
    /// element's `style` attribute.
    pub(crate) fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        let Ok(shared) = self.shared.try_borrow() else { return };
        let Some(entry) = shared.entries.get(&id).filter(|e| e.el.is_same_node(Some(el))) else { return };
        if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>()
            && !entry.last_clip_path.is_empty()
        {
            let _ = html_el.style().set_property("clip-path", &entry.last_clip_path);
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
        for &id in &changes.created { if has_shape_row(store, id) { candidates.push(id); } }
        if let Some(tc) = vis_tc {
            for &id in &tc.nodes { if has_shape_row(store, id) || self.is_tracked(id) { candidates.push(id); } }
            for &id in &tc.detached { if self.is_tracked(id) { candidates.push(id); } }
        }
        if has_entries {
            if let Some(tc) = changes.table(Layout::slot()) {
                for &id in tc.nodes.iter().chain(&tc.detached) { if self.is_tracked(id) { candidates.push(id); } }
            }
            for &id in retagged { if self.is_tracked(id) || has_shape_row(store, id) { candidates.push(id); } }
        }
        if candidates.is_empty() { return; }
        candidates.sort_unstable();
        candidates.dedup();

        for id in candidates { self.sync_one(doc, store, id, live_elements.get(&id), dom_shadow); }
        if self.shared.try_borrow().is_ok_and(|s| s.entries.is_empty()) { self.disconnect_observer(); }
    }

    fn sync_one(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        id: NodeId,
        el_opt: Option<&web_sys::Element>,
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
        let (border_res, clip_res) = (vis.border_shape(), vis.clip_path());
        let border_view = overlay_shape(store, border_res, false, &mut self.supports);
        let clip_view = overlay_shape(store, clip_res, true, &mut self.supports);
        if border_view.is_none() && clip_view.is_none() {
            if self.remove(id) { dom_shadow.invalidate_attr(id, "style"); }
            return;
        }

        let bw = if vis.border_width().is_finite() && vis.border_width() > 0.0 { vis.border_width() } else { 0.0 };
        let explicit_clip = active_box_shape(store, clip_res).is_some();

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
            let mut changed = (entry.border_width - bw).abs() > 1e-4 || entry.explicit_clip != explicit_clip;
            entry.border = track_shape(border_res, border_view, entry.border.take(), &mut changed);
            entry.clip = track_shape(clip_res, clip_view, entry.clip.take(), &mut changed);
            entry.border_width = bw;
            entry.explicit_clip = explicit_clip;
            if entry.clip_source().is_none() && !entry.last_clip_path.is_empty() {
                // `sync_full_element` re-applied the stale overlay path inline; the CSS-native
                // `clip_path` (or none) lives in the stylesheet, so drop the inline override now.
                entry.last_clip_path.clear();
                if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                    let _ = html_el.style().remove_property("clip-path");
                }
                dom_shadow.invalidate_attr(id, "style");
            }
            if changed && entry.last_w > 0.0 && entry.last_h > 0.0 {
                render_entry_at_size(doc, entry, entry.last_w, entry.last_h, path_scratch, clip_scratch, style_scratch);
            }
        } else {
            let mut changed = false;
            let border = track_shape(border_res, border_view, None, &mut changed);
            let clip = track_shape(clip_res, clip_view, None, &mut changed);
            observe_element(&self.observer, element_to_id, id, el);
            entries.insert(id, ShapeEntry {
                el: el.clone(), border, clip, border_width: bw,
                explicit_clip, chrome_el: None, path_el: None,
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

/// `CSS.supports(cond)`, asked once per condition.
fn css_supports_cached(cache: &mut Vec<(&'static str, bool)>, cond: &'static str) -> bool {
    if let Some(&(_, ok)) = cache.iter().find(|(c, _)| *c == cond) { return ok; }
    let ok = nv_css_supports(cond);
    cache.push((cond, ok));
    ok
}

#[inline]
fn has_shape_row(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store.try_row::<Visual>(id).is_some_and(|v| !v.border_shape().is_none() || !v.clip_path().is_none())
}

impl ShapeEntry {
    /// The shape the overlay clips to: the pixel-fitted `clip_path`, else the border shape when
    /// no `clip_path` owns `clip-path`.
    fn clip_source(&self) -> Option<&BoxShape> {
        match (&self.clip, &self.border) {
            (Some(c), _) => Some(&c.shape),
            (None, Some(b)) if !self.explicit_clip => Some(&b.shape),
            _ => None,
        }
    }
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
    if !entry.last_clip_path.is_empty()
        && let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>()
    {
        let _ = html_el.style().remove_property("clip-path");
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
            render_entry_at_size(&doc, entry, w, h, path_scratch, clip_scratch, style_scratch);
        }
    }
}

fn render_entry_at_size(
    doc: &web_sys::Document,
    entry: &mut ShapeEntry,
    w: f32,
    h: f32,
    path_scratch: &mut String,
    clip_scratch: &mut String,
    style_scratch: &mut String,
) {
    if let Some(clip) = entry.clip_source() {
        path_scratch.clear();
        write_path_data(clip, 0.0, 0.0, w, h, 0.0, path_scratch);
        clip_scratch.clear();
        write_clip_path_path(path_scratch, clip_scratch);
        if !path_scratch.is_empty() && *clip_scratch != entry.last_clip_path {
            entry.last_clip_path.clear();
            entry.last_clip_path.push_str(clip_scratch);
            if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.style().set_property("clip-path", clip_scratch);
            }
        }
    }

    path_scratch.clear();
    if let Some(border) = &entry.border {
        write_path_data(&border.shape, 0.0, 0.0, w, h, 0.0, path_scratch);
    }
    if entry.border_width > 0.0 && !path_scratch.is_empty() {
        let (chrome, path) = match (&entry.chrome_el, &entry.path_el) {
            (Some(c), Some(p)) => (c.clone(), p.clone()),
            _ => {
                let (Ok(chrome), Ok(path)) = (doc.create_element_ns(Some(VECTOR_NS), "svg"), doc.create_element_ns(Some(VECTOR_NS), "path")) else { return };
                let _ = chrome.set_attribute(SHAPE_CHROME_ATTR, "1");
                let _ = chrome.set_attribute("aria-hidden", "true");
                let _ = path.set_attribute("fill", "none");
                let _ = path.set_attribute("style", STROKE_STYLE);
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
        style_scratch.clear();
        write_f32(style_scratch, entry.border_width * 2.0);
        let _ = path.set_attribute("stroke-width", style_scratch);
    } else if let Some(chrome) = entry.chrome_el.take() {
        chrome.remove();
        entry.path_el = None;
    }
}
