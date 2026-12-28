//! Sparse zero-idle-cost `wasm32` `ResizeObserver` upgrade for [`CornerRadiusMode::Concentric`].
//!
//! Computes exact 4-corner geometric insets from each live concentric node to its nearest rounded
//! ancestor (or viewport [`DisplayCornerRadii`] when no rounded ancestor exists), honoring
//! `min_r = Visual::border_radius()`, propagating `CornerCurve::Continuous` from continuous
//! ancestors, and writing exact per-corner `border-radius` (and `corner-shape: squircle` on
//! browsers with `WebCap::CornerShapeSquircle`, or feeding exact squircle geometry into
//! [`ConcentricShapeSink`] on Safari/Firefox).
//!
//! Batches all `.get_bounding_client_rect()` reads in a pure read phase before any DOM writes so
//! commits, resize callbacks, and display-corner updates trigger at most one layout flush.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_abi::DisplayCornerRadii;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    BorderStyle, BoxShadow, BoxShadows, CornerCurve, CornerRadiusMode, CornerShapeKind,
    DashPattern, Layout, Visual,
};
use nativeview_tables::{BoxShape, BoxShapeView, CornerKind, CornerSpec, DimCoord};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::css::borders::load_box_borders;
use crate::css::box_shape::{
    active_box_shape, apple_continuous_css_corner, write_clip_path_path, write_css_corner_kind,
    write_path_data,
};
use crate::css::canonical_f32;
use crate::table_system::shadow::DomShadow;
use crate::wasm::box_shape::ConcentricShapeSink;

#[derive(Clone, Copy)]
struct RectBox { left: f64, top: f64, right: f64, bottom: f64, width: f64, height: f64 }

impl RectBox {
    #[inline]
    fn from_dom(r: web_sys::DomRect) -> Self {
        Self { left: r.left(), top: r.top(), right: r.right(), bottom: r.bottom(), width: r.width(), height: r.height() }
    }
}

#[derive(Clone)]
enum AncestorSource {
    /// Inherit dynamically computed radii from an enclosing tracked `Concentric` node.
    ConcentricNode(NodeId),
    /// Inherit explicit radii from a rounded ancestor DOM element.
    ExplicitElement { el: web_sys::Element, radii: [DimCoord; 4], capsule: bool, continuous: bool },
    /// Explicit square ancestor (`CornerShapeKind::Square`): stops traversal with zero radii.
    Square,
    /// No rounded ancestor: use hardware viewport [`DisplayCornerRadii`].
    Viewport,
}

struct ConcentricEntry {
    el: web_sys::Element,
    depth: u16,
    min_radius: f32,
    corner_shape: CornerShapeKind,
    corner_curve: CornerCurve,
    ancestor: AncestorSource,
    border_width: f32,
    border_style: BorderStyle,
    dash_pattern: Option<DashPattern>,
    inset_shadows: Vec<BoxShadow>,
    last_radii: [f32; 4],
    last_continuous: bool,
    last_w: f32,
    last_h: f32,
    last_radius_css: String,
    last_corner_shape_css: String,
    last_clip_path_css: String,
    delegated_chrome: bool,
}

#[derive(Default)]
struct SharedConcentricState {
    entries: HashMap<NodeId, ConcentricEntry>,
    order: Vec<NodeId>,
    observed_ancestors: Vec<web_sys::Element>,
    display_corners: DisplayCornerRadii,
    shape_sink: Option<ConcentricShapeSink>,
    scratch: String,
    clip_scratch: String,
}

struct ActiveConcentricObserver {
    observer: web_sys::ResizeObserver,
    _cb: Closure<dyn Fn(js_sys::Array)>,
}

impl Drop for ActiveConcentricObserver {
    fn drop(&mut self) { self.observer.disconnect(); }
}

#[inline]
fn clear_delegated_chrome(sink: &Option<ConcentricShapeSink>, id: NodeId, el: &web_sys::Element) {
    if let Some(s) = sink
        && let Some(doc) = el.owner_document()
    {
        s(&doc, id, el, None, 0.0, 0.0, None);
    }
}

/// Manages exact 4-corner geometric concentric radius resolution for live `wasm32` DOM nodes.
#[derive(Default)]
pub(crate) struct ConcentricManager {
    shared: Rc<RefCell<SharedConcentricState>>,
    observer: Option<ActiveConcentricObserver>,
}

impl ConcentricManager {
    #[inline]
    pub(crate) fn is_tracked(&self, id: NodeId) -> bool {
        self.shared.try_borrow().is_ok_and(|s| s.entries.contains_key(&id))
    }

    pub(crate) fn set_display_corners(&mut self, corners: DisplayCornerRadii) {
        let corners = corners.sanitized();
        let Ok(mut shared) = self.shared.try_borrow_mut() else { return };
        if shared.display_corners == corners { return; }
        shared.display_corners = corners;
        if !shared.entries.is_empty() { recompute_all(&mut shared); }
    }

    pub(crate) fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        let Ok(shared) = self.shared.try_borrow() else { return };
        if let Some(entry) = shared.entries.get(&id).filter(|e| e.el.is_same_node(Some(el))) {
            apply_entry_inline(entry, false, false);
        }
    }

    pub(crate) fn remove(&mut self, id: NodeId) -> bool {
        let (removed, empty) = {
            let Ok(mut shared) = self.shared.try_borrow_mut() else { return false };
            let sink = shared.shape_sink.clone();
            let entry = shared.entries.remove(&id);
            if let Some(ref e) = entry {
                if let Some(obs) = self.observer.as_ref() { obs.observer.unobserve(&e.el); }
                if e.delegated_chrome { clear_delegated_chrome(&sink, id, &e.el); }
                teardown_entry_inline(e);
                shared.order.retain(|&nid| nid != id);
            }
            (entry.is_some(), shared.entries.is_empty())
        };
        if empty { self.disconnect_observer(); }
        removed
    }

    pub(crate) fn clear(&mut self) {
        if let Ok(mut shared) = self.shared.try_borrow_mut() {
            let sink = shared.shape_sink.clone();
            for (id, entry) in shared.entries.drain() {
                if entry.delegated_chrome { clear_delegated_chrome(&sink, id, &entry.el); }
                teardown_entry_inline(&entry);
            }
            shared.order.clear();
            shared.observed_ancestors.clear();
        }
        self.observer = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        shape_sink: Option<ConcentricShapeSink>,
        resync: &mut Vec<NodeId>,
    ) {
        if let Some(sink) = shape_sink
            && let Ok(mut shared) = self.shared.try_borrow_mut()
        {
            shared.shape_sink = Some(sink);
        }
        let vis_tc = changes.table(Visual::slot());
        let has_entries = self.shared.try_borrow().is_ok_and(|s| !s.entries.is_empty());
        if !has_entries && vis_tc.is_none() && changes.created.is_empty() && retagged.is_empty() && changes.children.is_empty() {
            return;
        }

        let mut candidates: Vec<NodeId> = Vec::new();
        for &id in &changes.created { if is_concentric_node(store, id) { candidates.push(id); } }
        if let Some(tc) = vis_tc {
            for &id in &tc.nodes { if is_concentric_node(store, id) || self.is_tracked(id) { candidates.push(id); } }
            for &id in &tc.detached { if self.is_tracked(id) { candidates.push(id); } }
        }
        if has_entries {
            if let Ok(shared) = self.shared.try_borrow()
                && (changes.table(Layout::slot()).is_some()
                    || vis_tc.is_some()
                    || !changes.children.is_empty()
                    || !retagged.is_empty())
            {
                candidates.extend(shared.entries.keys().copied());
            }
            for &id in retagged { if is_concentric_node(store, id) { candidates.push(id); } }
        }
        if candidates.is_empty() { return; }
        candidates.sort_unstable();
        candidates.dedup();

        let mut any_live = false;
        let supports_corner_shape = crate::web_caps().has(crate::WebCap::CornerShape);
        let supports_squircle = crate::web_caps().has(crate::WebCap::CornerShapeSquircle);
        for id in candidates {
            let live_el = live_elements.get(&id).filter(|_| store.is_live(id));
            let Some(el) = live_el.filter(|_| is_concentric_node(store, id)) else {
                if self.remove(id) {
                    dom_shadow.invalidate_attr(id, "style");
                    if store.is_live(id) { resync.push(id); }
                }
                continue;
            };
            any_live = true;
            if !self.ensure_observer() { return; }
            let Some(vis) = store.try_row::<Visual>(id) else { continue };
            let min_radius = if vis.border_radius().is_finite() && vis.border_radius() > 0.0 { vis.border_radius() } else { 0.0 };
            let bb = nativeview_tables::usage::box_borders_used()
                .then(|| load_box_borders(store, vis.box_borders()))
                .flatten();
            let native_cs = if vis.corner_shape() == CornerShapeKind::Squircle { supports_squircle } else { supports_corner_shape };
            let inset_shadows: Vec<BoxShadow> = if !vis.box_shadows().is_none() && !native_cs {
                store.resource::<BoxShadows>(vis.box_shadows())
                    .map(|sh| sh.iter().filter(|s| s.inset && s.color.a() > 0).collect()).unwrap_or_default()
            } else { Vec::new() };
            let (ancestor, depth) = resolve_ancestor_source(store, id, live_elements);
            let Ok(mut shared) = self.shared.try_borrow_mut() else { return };
            let bw = if vis.border_width().is_finite() && vis.border_width() > 0.0 { vis.border_width() } else { 0.0 };
            let dash = bb.and_then(|b| b.dash);
            if let Some(entry) = shared.entries.get_mut(&id) {
                if !entry.el.is_same_node(Some(el)) {
                    if let Some(obs) = self.observer.as_ref() {
                        obs.observer.unobserve(&entry.el);
                        observe_border_box(&obs.observer, el);
                    }
                    entry.el = el.clone();
                }
                if (entry.border_width - bw).abs() > 1e-3
                    || entry.border_style != vis.border_style()
                    || entry.corner_shape != vis.corner_shape()
                    || entry.corner_curve != vis.corner_curve()
                    || entry.dash_pattern != dash
                    || entry.inset_shadows != inset_shadows
                {
                    entry.last_w = -1.0;
                }
                entry.depth = depth;
                entry.min_radius = min_radius;
                entry.corner_shape = vis.corner_shape();
                entry.corner_curve = vis.corner_curve();
                entry.ancestor = ancestor;
                entry.border_width = bw;
                entry.border_style = vis.border_style();
                entry.dash_pattern = dash;
                entry.inset_shadows = inset_shadows;
            } else {
                if let Some(obs) = self.observer.as_ref() { observe_border_box(&obs.observer, el); }
                shared.entries.insert(id, ConcentricEntry {
                    el: el.clone(), depth, min_radius, corner_shape: vis.corner_shape(),
                    corner_curve: vis.corner_curve(), ancestor, border_width: bw,
                    border_style: vis.border_style(), dash_pattern: dash, inset_shadows,
                    last_radii: [0.0; 4], last_continuous: false, last_w: 0.0, last_h: 0.0,
                    last_radius_css: String::new(), last_corner_shape_css: String::new(),
                    last_clip_path_css: String::new(), delegated_chrome: false,
                });
            }
        }

        if !any_live && self.shared.try_borrow().is_ok_and(|s| s.entries.is_empty()) {
            self.disconnect_observer();
            return;
        }
        let Ok(mut shared) = self.shared.try_borrow_mut() else { return };
        if shared.entries.is_empty() {
            drop(shared);
            self.disconnect_observer();
            return;
        }
        let SharedConcentricState { entries, order, .. } = &mut *shared;
        order.clear();
        order.extend(entries.keys().copied());
        order.sort_unstable_by_key(|id| entries.get(id).map_or(0, |entry| entry.depth));
        if let Some(obs) = self.observer.as_ref() { sync_ancestor_observations(&obs.observer, &mut shared); }
        recompute_all(&mut shared);
    }

    fn ensure_observer(&mut self) -> bool {
        if self.observer.is_some() { return true; }
        let shared = Rc::clone(&self.shared);
        let cb = Closure::<dyn Fn(js_sys::Array)>::new(move |_entries: js_sys::Array| {
            if let Ok(mut guard) = shared.try_borrow_mut() {
                recompute_all(&mut guard);
            }
        });
        match web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
            Ok(observer) => {
                self.observer = Some(ActiveConcentricObserver { observer, _cb: cb });
                true
            }
            Err(_) => false,
        }
    }

    fn disconnect_observer(&mut self) {
        self.observer = None;
        if let Ok(mut guard) = self.shared.try_borrow_mut() {
            guard.observed_ancestors.clear();
        }
    }
}

#[inline]
fn is_concentric_node(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store
            .try_row::<Visual>(id)
            .is_some_and(|v| v.corner_radius_mode() == CornerRadiusMode::Concentric)
}

fn observe_border_box(observer: &web_sys::ResizeObserver, el: &web_sys::Element) {
    let opts = web_sys::ResizeObserverOptions::new();
    opts.set_box(web_sys::ResizeObserverBoxOptions::BorderBox);
    observer.observe_with_options(el, &opts);
}

fn sync_ancestor_observations(
    observer: &web_sys::ResizeObserver,
    shared: &mut SharedConcentricState,
) {
    let mut next_ancestors: Vec<web_sys::Element> = Vec::new();
    for entry in shared.entries.values() {
        if let AncestorSource::ExplicitElement { el, .. } = &entry.ancestor
            && !next_ancestors.iter().any(|a| a.is_same_node(Some(el)))
        {
            next_ancestors.push(el.clone());
        }
    }
    for old in &shared.observed_ancestors {
        if !next_ancestors.iter().any(|a| a.is_same_node(Some(old))) {
            observer.unobserve(old);
        }
    }
    for anc in &next_ancestors {
        if !shared.observed_ancestors.iter().any(|a| a.is_same_node(Some(anc))) {
            observe_border_box(observer, anc);
        }
    }
    shared.observed_ancestors = next_ancestors;
}

/// Walks ancestors in `store` to find the nearest enclosing rounded or concentric container.
fn resolve_ancestor_source(
    store: &NodeStore,
    id: NodeId,
    live_elements: &HashMap<NodeId, web_sys::Element>,
) -> (AncestorSource, u16) {
    let mut depth = 0u16;
    let mut cur = store.parent(id).filter(|&p| p != id);
    let mut found: Option<AncestorSource> = None;
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(anc) = cur else { break };
        depth = depth.saturating_add(1);
        if found.is_none()
            && store.is_live(anc)
            && let Some(v) = store.try_row::<Visual>(anc)
        {
            if v.corner_radius_mode() == CornerRadiusMode::Concentric {
                found = Some(AncestorSource::ConcentricNode(anc));
            } else if v.corner_shape() == CornerShapeKind::Square {
                found = Some(AncestorSource::Square);
            } else if let Some(anc_el) = live_elements.get(&anc)
                && let Some((radii, capsule, continuous)) = explicit_ancestor_radii(store, v)
            {
                found = Some(AncestorSource::ExplicitElement {
                    el: anc_el.clone(),
                    radii,
                    capsule,
                    continuous,
                });
            }
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    (found.unwrap_or(AncestorSource::Viewport), depth)
}

fn explicit_ancestor_radii(
    store: &NodeStore,
    v: nativeview_tables::tables::VisualRef<'_>,
) -> Option<([DimCoord; 4], bool, bool)> {
    let continuous_scalar =
        v.corner_shape() == CornerShapeKind::Squircle || v.corner_curve() == CornerCurve::Continuous;
    if let Some(shape) = active_box_shape(store, v.border_shape()) {
        return match shape {
            BoxShapeView::Capsule => Some(([DimCoord::ZERO; 4], true, continuous_scalar)),
            BoxShapeView::Rect { corners } | BoxShapeView::Inset { corners, .. } => {
                if corners.iter().all(|c| c.radius.is_zero()) {
                    return None;
                }
                let cont = continuous_scalar
                    || corners.iter().any(|c| c.kind.canonical() == CornerKind::Squircle);
                Some((corners.map(|c| c.radius), false, cont))
            }
            _ => None,
        };
    }
    let r = v.border_radius();
    if r.is_finite() && r > 0.0 {
        Some(([DimCoord::px(r); 4], false, continuous_scalar))
    } else {
        None
    }
}

fn recompute_all(shared: &mut SharedConcentricState) {
    let supports_corner_shape = crate::web_caps().has(crate::WebCap::CornerShape);
    let supports_squircle = crate::web_caps().has(crate::WebCap::CornerShapeSquircle);
    let viewport_size = web_sys::window().map_or((0.0f64, 0.0f64), |w| {
        (
            w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
            w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
        )
    });
    let display_corners = shared.display_corners;
    let order = shared.order.clone();
    let shape_sink = shared.shape_sink.clone();

    // Phase 1 (Pure Read Phase — zero DOM writes): batch every `get_bounding_client_rect()` so
    // the browser executes at most one layout pass regardless of concentric node count.
    let mut entry_rects: HashMap<NodeId, RectBox> = HashMap::default();
    for &id in &order {
        if let Some(e) = shared.entries.get(&id) && e.el.is_connected() {
            entry_rects.insert(id, RectBox::from_dom(e.el.get_bounding_client_rect()));
        }
    }
    let mut anc_rects: Vec<(web_sys::Element, RectBox)> = Vec::with_capacity(shared.observed_ancestors.len());
    for anc in &shared.observed_ancestors {
        if anc.is_connected() { anc_rects.push((anc.clone(), RectBox::from_dom(anc.get_bounding_client_rect()))); }
    }
    for &id in &order {
        if let Some(e) = shared.entries.get(&id)
            && let AncestorSource::ExplicitElement { el, .. } = &e.ancestor
            && el.is_connected()
            && !anc_rects.iter().any(|(a, _)| a.is_same_node(Some(el)))
        {
            anc_rects.push((el.clone(), RectBox::from_dom(el.get_bounding_client_rect())));
        }
    }

    // Phase 2 (Pure Compute & Write Phase — zero layout reads): walk top-down in tree depth order.
    for id in order {
        let Some(&cr) = entry_rects.get(&id) else { continue };
        let Some(anc_info) = shared.entries.get(&id).map(|e| e.ancestor.clone()) else { continue };
        let (ax, ay, aw, ah, outer_radii, outer_continuous, is_viewport) = match anc_info {
            AncestorSource::ConcentricNode(anc_id) => {
                let (Some(&ar), Some(anc)) = (entry_rects.get(&anc_id), shared.entries.get(&anc_id)) else { continue };
                (ar.left, ar.top, ar.width, ar.height, anc.last_radii, anc.last_continuous, false)
            }
            AncestorSource::ExplicitElement { el, radii, capsule, continuous } => {
                let Some(&(_, ar)) = anc_rects.iter().find(|(a, _)| a.is_same_node(Some(&el))) else { continue };
                let (aw, ah) = (ar.width.max(0.0) as f32, ar.height.max(0.0) as f32);
                let min_dim = aw.min(ah);
                let max_ar = 0.5 * min_dim;
                let resolved = if capsule { [max_ar; 4] } else { radii.map(|c| c.resolve(min_dim).clamp(0.0, max_ar)) };
                (ar.left, ar.top, ar.width, ar.height, resolved, continuous, false)
            }
            AncestorSource::Square => (0.0, 0.0, 0.0, 0.0, [0.0; 4], false, false),
            AncestorSource::Viewport => (
                0.0, 0.0, viewport_size.0, viewport_size.1,
                display_corners.as_array(), display_corners.is_continuous(), true,
            ),
        };

        let Some(entry) = shared.entries.get_mut(&id) else { continue };
        let (w, h) = (cr.width.max(0.0) as f32, cr.height.max(0.0) as f32);
        if w <= 0.0 || h <= 0.0 { continue; }
        let max_r = 0.5 * w.min(h);
        let floor_r = entry.min_radius.min(max_r);
        let (dl, dt) = (((cr.left - ax) as f32).max(0.0), ((cr.top - ay) as f32).max(0.0));
        let (dr, db) = ((((ax + aw) - cr.right) as f32).max(0.0), (((ay + ah) - cr.bottom) as f32).max(0.0));

        let (radii, continuous, collapsed_pill) = if entry.corner_shape == CornerShapeKind::Square {
            ([0.0; 4], false, false)
        } else {
            let insets = [dl.max(dt), dr.max(dt), dr.max(db), dl.max(db)];
            let r: [f32; 4] = core::array::from_fn(|i| {
                let outer = outer_radii[i];
                if is_viewport { (outer - insets[i]).max(floor_r).min(max_r) }
                else if outer <= 0.0 { 0.0 }
                else { (outer - insets[i]).max(floor_r.min(outer)).min(max_r) }
            });
            let is_full_pill = max_r > 1.5 && r.iter().all(|&cr| cr >= max_r - 1.5);
            if entry.corner_shape != CornerShapeKind::Round {
                (r, entry.corner_shape == CornerShapeKind::Squircle, false)
            } else {
                let wants_cont = entry.corner_curve == CornerCurve::Continuous || outer_continuous;
                if is_full_pill { (r, false, wants_cont) } else { (r, wants_cont, false) }
            }
        };

        let is_explicit_squircle = entry.corner_shape == CornerShapeKind::Squircle;
        let native_cs = if is_explicit_squircle { supports_squircle } else { supports_corner_shape };
        let needs_chrome = !native_cs
            && continuous
            && radii.iter().any(|&r| r > 0.0)
            && (entry.border_width > 0.0 || !entry.inset_shadows.is_empty());
        let changed = (0..4).any(|i| (radii[i] - entry.last_radii[i]).abs() > 0.05)
            || continuous != entry.last_continuous
            || needs_chrome != entry.delegated_chrome
            || (w - entry.last_w).abs() > 0.05
            || (h - entry.last_h).abs() > 0.05;
        entry.last_radii = radii;
        entry.last_continuous = continuous;
        entry.last_w = w;
        entry.last_h = h;
        if !changed && !entry.last_radius_css.is_empty() { continue; }

        let prev_corner_shape = !entry.last_corner_shape_css.is_empty();
        let prev_clip_path = !entry.last_clip_path_css.is_empty();
        let was_delegated = entry.delegated_chrome;
        entry.delegated_chrome = false;

        if continuous && radii.iter().any(|&r| r > 0.0) {
            let corners = continuous_corners(radii, w, h, is_explicit_squircle);
            if native_cs {
                entry.last_clip_path_css.clear();
                let css_r = corners.map(|c| c.radius.px);
                shared.scratch.clear();
                format_border_radius_px(css_r, &mut shared.scratch);
                entry.last_radius_css.clear();
                entry.last_radius_css.push_str(&shared.scratch);
                shared.scratch.clear();
                format_corner_kinds(corners.map(|c| c.kind), &mut shared.scratch);
                entry.last_corner_shape_css.clear();
                entry.last_corner_shape_css.push_str(&shared.scratch);
            } else {
                entry.last_radius_css.clear();
                entry.last_radius_css.push_str("0px");
                entry.last_corner_shape_css.clear();
                let squircle_shape = BoxShape::Rect { corners };
                if needs_chrome
                    && let Some(ref sink) = shape_sink
                    && let Some(doc) = entry.el.owner_document()
                {
                    entry.last_clip_path_css.clear();
                    entry.delegated_chrome = true;
                    sink(&doc, id, &entry.el, Some(squircle_shape), w, h,
                        Some((entry.border_width, entry.border_style, entry.dash_pattern, entry.inset_shadows.clone())));
                } else {
                    if was_delegated { clear_delegated_chrome(&shape_sink, id, &entry.el); }
                    shared.scratch.clear();
                    write_path_data(&squircle_shape, 0.0, 0.0, w, h, 0.0, &mut shared.scratch);
                    shared.clip_scratch.clear();
                    write_clip_path_path(&shared.scratch, &mut shared.clip_scratch);
                    entry.last_clip_path_css.clear();
                    entry.last_clip_path_css.push_str(&shared.clip_scratch);
                }
            }
        } else {
            shared.scratch.clear();
            format_border_radius_px(radii, &mut shared.scratch);
            entry.last_radius_css.clear();
            entry.last_radius_css.push_str(&shared.scratch);
            entry.last_corner_shape_css.clear();
            if entry.corner_shape == CornerShapeKind::Round && collapsed_pill && entry.corner_curve == CornerCurve::Continuous {
                entry.last_corner_shape_css.push_str("round");
            }
            entry.last_clip_path_css.clear();
            if was_delegated { clear_delegated_chrome(&shape_sink, id, &entry.el); }
        }

        let clear_corner_shape = prev_corner_shape && entry.last_corner_shape_css.is_empty();
        let clear_clip_path = prev_clip_path && entry.last_clip_path_css.is_empty() && !entry.delegated_chrome;
        apply_entry_inline(entry, clear_corner_shape, clear_clip_path);
    }
}

fn continuous_corners(radii: [f32; 4], w: f32, h: f32, explicit_squircle: bool) -> [CornerSpec; 4] {
    if explicit_squircle {
        return radii.map(CornerSpec::squircle);
    }
    core::array::from_fn(|i| match apple_continuous_css_corner(radii[i], Some(w), Some(h)) {
        Some((cr, ck)) => CornerSpec::new(cr, CornerKind::Superellipse(ck)),
        None => CornerSpec::round(radii[i]),
    })
}

fn format_corner_kinds(kinds: [CornerKind; 4], out: &mut String) {
    if kinds.iter().all(|&k| k == kinds[0]) {
        write_css_corner_kind(kinds[0], out);
    } else {
        for (i, &k) in kinds.iter().enumerate() {
            if i > 0 { out.push(' '); }
            write_css_corner_kind(k, out);
        }
    }
}

fn format_border_radius_px(radii: [f32; 4], out: &mut String) {
    let clean = radii.map(|r| (canonical_f32(r) * 100.0).round() / 100.0);
    if clean.iter().all(|&r| (r - clean[0]).abs() < 1e-3) {
        write_f32(out, clean[0]); out.push_str("px");
    } else {
        for (i, r) in clean.iter().enumerate() {
            if i > 0 { out.push(' '); }
            write_f32(out, *r); out.push_str("px");
        }
    }
}

fn apply_entry_inline(entry: &ConcentricEntry, remove_corner_shape: bool, remove_clip_path: bool) {
    let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let style = html_el.style();
    if !entry.last_radius_css.is_empty() { let _ = style.set_property("border-radius", &entry.last_radius_css); }
    if !entry.last_corner_shape_css.is_empty() { let _ = style.set_property("corner-shape", &entry.last_corner_shape_css); }
    else if remove_corner_shape { let _ = style.remove_property("corner-shape"); }
    if !entry.last_clip_path_css.is_empty() { let _ = style.set_property("clip-path", &entry.last_clip_path_css); }
    else if remove_clip_path { let _ = style.remove_property("clip-path"); }
}

fn teardown_entry_inline(entry: &ConcentricEntry) {
    let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let style = html_el.style();
    if !entry.last_radius_css.is_empty() { let _ = style.remove_property("border-radius"); }
    if !entry.last_corner_shape_css.is_empty() { let _ = style.remove_property("corner-shape"); }
    if !entry.last_clip_path_css.is_empty() { let _ = style.remove_property("clip-path"); }
}
