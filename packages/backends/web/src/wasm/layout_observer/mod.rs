//! Lazy single-instance `wasm32` [`web_sys::ResizeObserver`] delivering batched per-node
//! `LayoutEvent::Layout` and size-only `LayoutEvent::Resize` geometry through [`WebBackend`]'s
//! event sink, paired with lazy grouped `IntersectionObserver`s for `LayoutEvent::Visibility`.
//!
//! Strictly obeys `[INV:web-no-dom-readback]`: maps `ResizeObserverEntry.target` and
//! `IntersectionObserverEntry.target` back to their [`NodeId`] via Rust-owned `js_sys::WeakMap`s
//! (zero DOM attribute/dataset reads), extracts border-box `(width, height)` from
//! `entry.border_box_size()` with `entry.content_rect()` fallback, and reads
//! `getBoundingClientRect()` **only** for `LayoutEvent::Layout` subscribers (`LayoutEvent::Resize`
//! and `LayoutEvent::Visibility` perform zero `getBoundingClientRect` calls).

mod visibility;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{LayoutEvent, LayoutEventInput, NodeId, ScrollEvent, ScrollEventInput};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::{Layout, Scroll};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::events::layout_tracker::{
    sanitize_layout_origin, LayoutObservationMap, LayoutObserverOps,
};
use crate::events::{EventSinks, WebEventState};
use crate::wasm::scroll_dom::read_scroll_xy_f64;

use visibility::VisibilityDomObserver;

#[derive(Default)]
struct ResizeBatchScratch {
    resized: HashMap<NodeId, (f32, f32, bool, bool)>,
    scroll_metrics: Vec<(NodeId, f32, f32, f32, f32)>,
    positioned: Vec<(NodeId, web_sys::Element, (f32, f32))>,
    measured: Vec<(NodeId, (f32, f32), (f32, f32))>,
    batch: Vec<(NodeId, (f32, f32), (f32, f32))>,
}

impl ResizeBatchScratch {
    fn clear(&mut self) {
        self.resized.clear();
        self.scroll_metrics.clear();
        self.positioned.clear();
        self.measured.clear();
        self.batch.clear();
    }
}

struct SharedObserverState {
    map: LayoutObservationMap<web_sys::Element>,
    element_to_id: Option<js_sys::WeakMap>,
    scratch: ResizeBatchScratch,
}

impl Default for SharedObserverState {
    fn default() -> Self {
        Self {
            map: LayoutObservationMap::default(),
            element_to_id: None,
            scratch: ResizeBatchScratch::default(),
        }
    }
}

/// Atomically cancels any pending coalesced layout flush macrotask and resets `flush_scheduled`.
/// Because `flush_scheduled` is an independent `Cell<bool>`, this is infallible even if `shared`
/// is re-entrantly borrowed.
#[inline]
fn cancel_pending_flush(flush_scheduled: &Rc<Cell<bool>>) {
    crate::microtask::cancel_owner_microtasks(Rc::as_ptr(flush_scheduled) as usize);
    flush_scheduled.set(false);
}

struct ActiveResizeObserver {
    observer: web_sys::ResizeObserver,
    _cb: Closure<dyn Fn(js_sys::Array)>,
}

impl Drop for ActiveResizeObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// Owns a single lazy [`web_sys::ResizeObserver`] allocated strictly while at least one live
/// non-root DOM element subscribes to `LayoutEvent::Layout` or `LayoutEvent::Resize`, plus lazy
/// grouped `IntersectionObserver`s for `LayoutEvent::Visibility`.
#[derive(Default)]
pub(crate) struct LayoutObserver {
    mount_root: Option<web_sys::Element>,
    sinks: Option<EventSinks>,
    shared: Rc<RefCell<SharedObserverState>>,
    flush_scheduled: Rc<Cell<bool>>,
    active: Option<ActiveResizeObserver>,
    visibility: VisibilityDomObserver,
}

impl Drop for LayoutObserver {
    fn drop(&mut self) {
        cancel_pending_flush(&self.flush_scheduled);
    }
}

impl LayoutObserver {
    /// Binds the live mount container and event sink (allocates zero browser observers).
    pub(crate) fn attach(&mut self, mount_root: web_sys::Element, sinks: EventSinks) {
        self.mount_root = Some(mount_root);
        self.visibility.attach(sinks.clone());
        self.sinks = Some(sinks);
    }

    /// Returns `true` when the lazy `ResizeObserver` is currently allocated and active.
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// Returns the number of live non-root DOM elements currently observed by `ResizeObserver`.
    #[inline]
    pub(crate) fn observed_count(&self) -> usize {
        self.shared.borrow().map.len()
    }

    /// Reconciles observed elements against `store`, `changes`, `state`, `retagged`, `media`, and `interaction`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &WebEventState,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        media: &nativeview_tables::media::MediaEnv,
        interaction: Option<&nativeview_engine::InteractionTracker>,
    ) {
        self.visibility.sync(store, changes, state, live_elements, retagged, media, interaction);
        if !state.want_layout_observer() && self.active.is_none() {
            return;
        }
        let Ok(mut shared) = self.shared.try_borrow_mut() else {
            return;
        };
        let SharedObserverState { map, element_to_id, .. } = &mut *shared;
        let mut ops = DomResizeOps {
            mount_root: self.mount_root.as_ref(),
            sinks: self.sinks.as_ref(),
            shared: &self.shared,
            flush_scheduled: &self.flush_scheduled,
            active: &mut self.active,
            element_to_id,
        };
        map.sync(&mut ops, store, changes, state, retagged, live_elements);
    }

    /// Re-evaluates style-driven visibility transitions when viewport/media/interaction changed
    /// without any store mutation (e.g. empty commit or `resize_viewport` returning `Clean`).
    pub(crate) fn refresh_style_visibility(
        &mut self,
        store: &NodeStore,
        state: &WebEventState,
        media: &nativeview_tables::media::MediaEnv,
        interaction: Option<&nativeview_engine::InteractionTracker>,
    ) {
        self.visibility.refresh_style_visibility(store, state, media, interaction);
    }

    /// Emits queued style-driven visibility transitions once all caller `RefCell` borrows drop.
    pub(crate) fn flush_visibility_transitions(&mut self) {
        self.visibility.flush_style_transitions();
    }

    /// Immediately disconnects and drops all active observers and clears all tracked entries.
    pub(crate) fn clear(&mut self) {
        cancel_pending_flush(&self.flush_scheduled);
        self.visibility.clear();
        if let Ok(mut shared) = self.shared.try_borrow_mut() {
            let SharedObserverState { map, element_to_id, .. } = &mut *shared;
            let mut ops = DomResizeOps {
                mount_root: self.mount_root.as_ref(),
                sinks: self.sinks.as_ref(),
                shared: &self.shared,
                flush_scheduled: &self.flush_scheduled,
                active: &mut self.active,
                element_to_id,
            };
            map.clear(&mut ops);
        } else {
            self.active = None;
        }
    }

    /// Clears all tracked observations and drops the bound mount container on surface unmount.
    pub(crate) fn detach(&mut self) {
        self.clear();
        self.visibility.detach();
        self.mount_root = None;
        self.sinks = None;
    }
}

struct DomResizeOps<'a> {
    mount_root: Option<&'a web_sys::Element>,
    sinks: Option<&'a EventSinks>,
    shared: &'a Rc<RefCell<SharedObserverState>>,
    flush_scheduled: &'a Rc<Cell<bool>>,
    active: &'a mut Option<ActiveResizeObserver>,
    element_to_id: &'a mut Option<js_sys::WeakMap>,
}

impl LayoutObserverOps for DomResizeOps<'_> {
    type Element = web_sys::Element;

    #[inline]
    fn same_element(&self, a: &web_sys::Element, b: &web_sys::Element) -> bool {
        a.is_same_node(Some(b))
    }

    fn ensure_observer(&mut self) -> bool {
        if self.active.is_some() {
            return true;
        }
        let (Some(root), Some(sinks)) = (self.mount_root, self.sinks) else {
            return false;
        };
        let root_el = root.clone();
        let sinks = sinks.clone();
        let shared = Rc::clone(self.shared);
        let flush_scheduled = Rc::clone(self.flush_scheduled);
        let cb = Closure::<dyn Fn(js_sys::Array)>::new(move |entries: js_sys::Array| {
            handle_resize_entries(&root_el, &sinks, &shared, &flush_scheduled, &entries);
        });
        match web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
            Ok(observer) => {
                if self.element_to_id.is_none() {
                    *self.element_to_id = Some(js_sys::WeakMap::new());
                }
                *self.active = Some(ActiveResizeObserver { observer, _cb: cb });
                true
            }
            Err(_) => false,
        }
    }

    fn disconnect_observer(&mut self) {
        cancel_pending_flush(self.flush_scheduled);
        *self.active = None;
        *self.element_to_id = None;
    }

    fn observe(&mut self, id: NodeId, el: &web_sys::Element) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if let Some(map) = self.element_to_id.as_ref() {
            let _ = map.set(el.as_ref(), &JsValue::from_f64(id.raw() as f64));
        }
        let opts = web_sys::ResizeObserverOptions::new();
        opts.set_box(web_sys::ResizeObserverBoxOptions::BorderBox);
        active.observer.observe_with_options(el, &opts);
    }

    fn unobserve(&mut self, _id: NodeId, el: &web_sys::Element) {
        if let Some(map) = self.element_to_id.as_ref() {
            let _ = map.delete(el.as_ref());
        }
        if let Some(active) = self.active.as_ref() {
            active.observer.unobserve(el);
        }
    }
}

/// Extracts border-box `(width, height)` from `entry.border_box_size()` (`inlineSize`/`blockSize`
/// with horizontal default), falling back to `entry.content_rect()` when `borderBoxSize` is absent.
pub(crate) fn extract_entry_size(entry: &web_sys::ResizeObserverEntry) -> (f32, f32) {
    let raw_boxes = entry.border_box_size();
    let raw_val: &JsValue = raw_boxes.as_ref();
    if !raw_val.is_undefined() && !raw_val.is_null() {
        if js_sys::Array::is_array(raw_val) {
            if raw_boxes.length() > 0
                && let Ok(sz) = raw_boxes.get(0).dyn_into::<web_sys::ResizeObserverSize>()
            {
                return (sz.inline_size() as f32, sz.block_size() as f32);
            }
        } else if let Some(sz) = raw_val.dyn_ref::<web_sys::ResizeObserverSize>() {
            return (sz.inline_size() as f32, sz.block_size() as f32);
        }
    }
    let cr = entry.content_rect();
    (cr.width() as f32, cr.height() as f32)
}

/// Processes a single browser `ResizeObserver` batch into one `EventBatchBuf` emission.
///
/// Drops the `SharedObserverState` borrow before calling `sinks.emit(...)` so synchronous
/// re-entrant commits triggered by `on_layout` / `use_node_rect` never conflict on `RefCell`.
fn handle_resize_entries(
    mount_root: &web_sys::Element,
    sinks: &EventSinks,
    shared: &Rc<RefCell<SharedObserverState>>,
    flush_scheduled: &Rc<Cell<bool>>,
    entries: &js_sys::Array,
) {
    let len = entries.length();
    if len == 0 {
        return;
    }

    // Reuse persistent scratch buffers across resize batches (zero warm allocations).
    let mut scratch = {
        let Ok(mut guard) = shared.try_borrow_mut() else { return; };
        let Ok(state) = sinks.state.try_borrow() else { return; };
        if !state.want_layout_observer() {
            return;
        }
        let mut s = std::mem::take(&mut guard.scratch);
        s.clear();
        let SharedObserverState { map, element_to_id, .. } = &mut *guard;
        let Some(id_map) = element_to_id.as_ref() else {
            guard.scratch = s;
            return;
        };
        for i in 0..len {
            let Ok(entry) = entries.get(i).dyn_into::<web_sys::ResizeObserverEntry>() else {
                continue;
            };
            let target = entry.target();
            if !target.is_connected() {
                continue;
            }
            let Some(id) = id_map
                .get(target.as_ref())
                .as_f64()
                .and_then(|raw| NodeId::from_raw(raw as u32))
            else {
                continue;
            };
            if id == NodeId::ROOT {
                continue;
            }
            let want_layout = state.listens::<Layout>(id, LayoutEvent::Layout);
            let want_resize = state.listens::<Layout>(id, LayoutEvent::Resize);
            if !want_layout && !want_resize {
                continue;
            }
            if !map.get(id).is_some_and(|obs| obs.el.is_same_node(Some(&target))) {
                continue;
            }
            let (raw_w, raw_h) = extract_entry_size(&entry);
            if let Some((w, h)) = map.record_measurement(id, raw_w, raw_h) {
                s.resized.insert(id, (w, h, want_layout, want_resize));
                if (want_layout || want_resize) && state.listens::<Scroll>(id, ScrollEvent::Scroll) {
                    let (lx, ly) = read_scroll_xy_f64(&target);
                    let sw = target.scroll_width() as f32;
                    let sh = target.scroll_height() as f32;
                    s.scroll_metrics.push((id, lx as f32, ly as f32, sw, sh));
                }
            }
        }
        if s.resized.is_empty() {
            guard.scratch = s;
            return;
        }
        // Whatever changed its size may have moved the others: a node keeps its size when the one
        // above it grows, so the browser reports nothing for it.
        s.positioned.extend(map.positioned().map(|(id, el, size)| (id, el.clone(), size)));
        s
    };

    // Read-only phase on the browser's freshly laid-out tree (zero DOM writes -> zero reflow):
    // geometry is read strictly for `LayoutEvent::Layout` subscribers. `LayoutEvent::Resize`-only
    // nodes read `(w, h)` directly from `borderBoxSize` with zero calls.
    scratch.positioned.retain(|(_, el, _)| el.is_connected());
    if !scratch.positioned.is_empty() {
        let mut origins = ContentOrigins::new(mount_root);
        for (id, el, size) in scratch.positioned.drain(..) {
            scratch.measured.push((id, origins.of(&el), size));
        }
    }
    if let Ok(mut guard) = shared.try_borrow_mut() {
        for &(id, (x, y), size) in &scratch.measured {
            let moved = guard.map.record_origin(id, x, y).is_some();
            if moved || scratch.resized.get(&id).is_some_and(|entry| entry.2) {
                scratch.batch.push((id, sanitize_layout_origin(x, y), size));
            }
        }
    }
    scratch.batch.sort_unstable_by_key(|(id, ..)| id.raw());

    sinks.queue(|q, surface, timestamp| {
        for &(node, (x, y), (width, height)) in &scratch.batch {
            q.push_layout(LayoutEventInput { surface, node, timestamp, x, y, width, height });
        }
        for (&node, &(width, height, _, want_resize)) in &scratch.resized {
            if want_resize {
                q.push_resize(surface, node, timestamp, width, height);
            }
        }
        for &(node, lx, ly, sw, sh) in &scratch.scroll_metrics {
            q.push_scroll(ScrollEventInput {
                surface,
                node,
                timestamp,
                x: lx,
                y: ly,
                content_width: sw,
                content_height: sh,
            });
        }
    });

    scratch.clear();
    if let Ok(mut guard) = shared.try_borrow_mut() {
        guard.scratch = scratch;
    }

    // Defer the host flush out of Blink's `ResizeObserver` delivery pass into a single coalesced
    // macrotask (`setTimeout(0)`). Synchronous DOM writes inside a `ResizeObserver` callback mutate
    // sibling observed cells at the same tree depth (e.g. the rows of a table) and trigger browser
    // `ResizeObserver loop completed with undelivered notifications` warnings; queueing the events
    // immediately ensures any intervening user/scroll event drains them together, and the coalesced
    // macrotask flushes before the next animation frame without losing anchor lock or frame latency.
    if !flush_scheduled.replace(true) {
        let owner_key = Rc::as_ptr(flush_scheduled) as usize;
        let flush_flag = Rc::clone(flush_scheduled);
        let on_event = Rc::clone(&sinks.on_event);
        crate::microtask::enqueue_macrotask(owner_key, move || {
            flush_flag.set(false);
            crate::events::notify_event(&on_event);
        });
    }
}

/// Pre-transform, pre-scroll layout origins relative to the mount root, matching native
/// `LaidOutScene` (`LayoutEvent::Layout`) coordinates identically. Uses CSSOM `offsetLeft`/
/// `offsetTop` (which by spec ignore CSS `transform` and ancestor scroll), falling back to
/// `getBoundingClientRect` only for non-HTML or `position: fixed` elements.
struct ContentOrigins<'a> {
    mount_root: &'a web_sys::Element,
    doc_root: Option<(f32, f32)>,
    viewport_root: (f32, f32),
    /// The last parent and how far everything in it is scrolled (fallback path).
    last_parent: Option<(web_sys::Element, (f32, f32))>,
}

fn pre_transform_doc_origin(el: &web_sys::Element, is_mount_root: bool) -> Option<(f32, f32)> {
    let mut cur = el.dyn_ref::<web_sys::HtmlElement>()?.clone();
    if !is_mount_root && cur.offset_parent().is_none() {
        return None;
    }
    let (mut x, mut y) = (0.0f32, 0.0f32);
    for _ in 0..256 {
        x += cur.offset_left() as f32;
        y += cur.offset_top() as f32;
        let Some(parent) = cur.offset_parent() else { break; };
        x += parent.client_left() as f32;
        y += parent.client_top() as f32;
        let Ok(next) = parent.dyn_into::<web_sys::HtmlElement>() else { break; };
        cur = next;
    }
    Some((x, y))
}

impl<'a> ContentOrigins<'a> {
    fn new(mount_root: &'a web_sys::Element) -> Self {
        let rect = mount_root.get_bounding_client_rect();
        Self {
            mount_root,
            doc_root: pre_transform_doc_origin(mount_root, true),
            viewport_root: sanitize_layout_origin(rect.left() as f32, rect.top() as f32),
            last_parent: None,
        }
    }

    fn of(&mut self, el: &web_sys::Element) -> (f32, f32) {
        if let (Some((rx, ry)), Some((ex, ey))) = (
            self.doc_root,
            pre_transform_doc_origin(el, el.is_same_node(Some(self.mount_root))),
        ) {
            return (ex - rx, ey - ry);
        }
        let rect = el.get_bounding_client_rect();
        let (scroll_x, scroll_y) = el.parent_element().map_or((0.0, 0.0), |p| self.scrolled(p));
        (rect.left() as f32 - self.viewport_root.0 + scroll_x, rect.top() as f32 - self.viewport_root.1 + scroll_y)
    }

    fn scrolled(&mut self, parent: web_sys::Element) -> (f32, f32) {
        if let Some((last, offset)) = &self.last_parent
            && last.is_same_node(Some(&parent))
        {
            return *offset;
        }
        let mut offset = (0.0, 0.0);
        let mut next = Some(parent.clone());
        while let Some(el) = next {
            let (x, y) = read_scroll_xy_f64(&el);
            offset.0 += x as f32;
            offset.1 += y as f32;
            if el.is_same_node(Some(self.mount_root)) {
                break;
            }
            next = el.parent_element();
        }
        self.last_parent = Some((parent, offset));
        offset
    }
}
