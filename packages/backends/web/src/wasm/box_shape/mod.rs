//! Sparse zero-idle-cost `wasm32` `ResizeObserver` + `<svg data-nv-shape-chrome="1">` overlay
//! manager for custom [`BoxShape`] nodes, `overflow: visible` chrome fills, per-side border rings,
//! custom [`DashPattern`] strokes, Fast Path 2 `MaskImageView::Cutout` SVG masks, and
//! Safari/Firefox curved `BoxShadow::inset()` filters.
//!
//! Strictly obeys `[INV:web-no-dom-readback]` and `[INV:web-multi-surface-isolation]`.

mod chrome;
mod cutout;
mod entry;
mod render;
mod shadow;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::tables::{
    BorderStyle, BoxShadow, CornerRadiusMode, DashPattern, Layout, MaskImageRes, Position, Scroll,
    ScrollAxes, Scrollbars, Visual, is_node_rtl,
};
use nativeview_tables::BoxShape;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::css::borders::{effective_dash_border, load_box_borders};
use crate::css::box_shape::{
    BORDER_COLOR_VAR, active_box_shape, node_border_shape_for, resolved_border_widths,
    web_corner_curves,
};
use crate::css::values::mask_cutout::cutout_needs_wasm_mask;
use crate::table_system::shadow::DomShadow;
use crate::wasm::layout_observer::extract_entry_size;

use chrome::{apply_border_chrome_host_style, measure_padding_box, sync_host_inline_state};
use cutout::{CachedCutoutMask, apply_cutout_inline, clear_cutout_inline, track_cutout};
use entry::{
    ShapeEntry, dash_border_shape, has_overlay_row, overlay_shape, resolve_entry_flat_and_stripe,
    teardown_entry_dom, track_owned_shape, track_shape,
};
use render::{remove_chrome, render_entry_at_size};
use shadow::{ShadowChromeDom, collect_inset_shadows};

pub(super) const VECTOR_NS: &str = "http://www.w3.org/2000/svg";
pub(super) const STROKE_STYLE: &str = "stroke:var(--nv-bs-bc)";

const _: () = {
    assert!(STROKE_STYLE.len() == 11 + BORDER_COLOR_VAR.len() + 1);
    let (a, b) = (STROKE_STYLE.as_bytes(), BORDER_COLOR_VAR.as_bytes());
    let mut i = 0;
    while i < b.len() {
        assert!(a[11 + i] == b[i]);
        i += 1;
    }
};

/// Weak-backed callback letting `ConcentricManager` update dynamic squircle overlays inside
/// [`BoxShapeOverlayManager`] from `sync`, `ResizeObserver` callbacks, and `set_display_corners`.
pub(crate) type ConcentricShapeSink = Rc<
    dyn Fn(
        &web_sys::Document,
        NodeId,
        &web_sys::Element,
        Option<BoxShape>,
        f32,
        f32,
        Option<(f32, BorderStyle, Option<DashPattern>, Vec<BoxShadow>)>,
    ),
>;

#[derive(Default)]
struct SharedBoxShapeState {
    entries: HashMap<NodeId, ShapeEntry>,
    element_to_id: Option<js_sys::WeakMap>,
    id_scope: Option<String>,
    path_scratch: String,
    pad_path_scratch: String,
    ring_scratch: String,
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

#[derive(Default)]
struct BoxShapeCore {
    shared: Rc<RefCell<SharedBoxShapeState>>,
    observer: Option<ActiveShapeObserver>,
}

impl BoxShapeCore {
    #[inline]
    fn is_tracked(&self, id: NodeId) -> bool {
        self.shared.try_borrow().is_ok_and(|s| s.entries.contains_key(&id))
    }

    #[allow(clippy::too_many_arguments)]
    fn set_concentric_shape(
        &mut self,
        doc: &web_sys::Document,
        id: NodeId,
        el: &web_sys::Element,
        shape: Option<BoxShape>,
        w: f32,
        h: f32,
        store_vis: Option<(f32, BorderStyle, Option<DashPattern>, Vec<BoxShadow>)>,
    ) {
        let Some(shape) = shape else {
            let empty = if let Ok(mut shared) = self.shared.try_borrow_mut() {
                if shared.entries.get(&id).is_some_and(|e| {
                    e.concentric_owned && e.clip.is_none() && e.cutout.is_none()
                }) && let Some(mut e) = shared.entries.remove(&id)
                {
                    unobserve_entry(&self.observer, &shared.element_to_id, &e);
                    teardown_entry_dom(&mut e);
                }
                shared.entries.is_empty()
            } else {
                false
            };
            if empty { self.disconnect_observer(); }
            return;
        };
        if !self.ensure_observer() { return; }
        let Ok(mut shared) = self.shared.try_borrow_mut() else { return };
        let SharedBoxShapeState {
            entries, element_to_id, id_scope, path_scratch, pad_path_scratch, ring_scratch,
            clip_scratch, style_scratch,
        } = &mut *shared;
        let web_shape = web_corner_curves(shape);
        let (bw, bs, dp, shadows) = store_vis.unwrap_or((0.0, BorderStyle::Solid, None, Vec::new()));
        let bws = if bs == BorderStyle::None || bw <= 0.0 { [0.0; 4] } else { [bw; 4] };
        let entry = entries.entry(id).or_insert_with(|| {
            observe_element(&self.observer, element_to_id, id, el);
            ShapeEntry {
                el: el.clone(), border: None, clip: None, cutout: None,
                border_width: bw, border_widths: bws, flat_clip_mask: 0,
                flat_clip_slots: [0, 1, 2, 3], edge_stripe: None,
                box_borders_res: ResourceId::NONE,
                is_rtl: false, border_style: bs, dash_pattern: dp,
                border_needs_clip: true, concentric_owned: true, explicit_clip: false,
                is_static_pos: true, host_chrome_active: false, set_relative_pos: false,
                suppress_host_bc: false,
                inset_shadows: shadows.clone(), chrome_el: None, chrome_bg_fo: None,
                stripe_defs_el: None, stripe_group_el: None,
                path_el: None, path_el_2: None, pad_path_el: None,
                flat_rect_els: [None, None], flat_pad_rect_els: [None, None],
                shadow_dom: ShadowChromeDom::default(), last_w: 0.0, last_h: 0.0,
                last_pad: (0.0, 0.0, 0.0, 0.0), last_shape_path: String::new(),
                last_clip_path: String::new(), scroll_fade: None,
                cached_cutout: CachedCutoutMask::default(),
            }
        });
        let mut changed = false;
        entry.border = track_owned_shape(Some(web_shape), entry.border.take(), &mut changed);
        entry.border_needs_clip = true;
        entry.concentric_owned = true;
        entry.border_width = bw;
        entry.border_widths = bws;
        entry.border_style = bs;
        entry.dash_pattern = dp;
        entry.inset_shadows = shadows;
        if w > 0.0 && h > 0.0 {
            entry.last_w = w;
            entry.last_h = h;
            render_entry_at_size(
                doc, id, id_scope.as_deref(), entry, w, h,
                path_scratch, pad_path_scratch, ring_scratch, clip_scratch, style_scratch,
            );
        }
    }

    fn remove(&mut self, id: NodeId) -> bool {
        let (had_inline, empty) = {
            let Ok(mut shared) = self.shared.try_borrow_mut() else { return false };
            let mut entry = shared.entries.remove(&id);
            let mut inline = false;
            if let Some(ref mut e) = entry {
                inline = e.host_chrome_active || !e.last_clip_path.is_empty() || e.cached_cutout.is_active();
                unobserve_entry(&self.observer, &shared.element_to_id, e);
                teardown_entry_dom(e);
            }
            (inline, shared.entries.is_empty())
        };
        if empty { self.disconnect_observer(); }
        had_inline
    }

    fn clear(&mut self) {
        if let Ok(mut shared) = self.shared.try_borrow_mut() {
            for (_, mut entry) in shared.entries.drain() { teardown_entry_dom(&mut entry); }
            shared.element_to_id = None;
        }
        self.observer = None;
    }

    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        doc: &web_sys::Document,
        id_scope: Option<&str>,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        resync: &mut Vec<NodeId>,
    ) {
        if let Ok(mut shared) = self.shared.try_borrow_mut() {
            let next_scope = id_scope.map(str::to_owned);
            if shared.id_scope != next_scope { shared.id_scope = next_scope; }
        }
        let vis_tc = changes.table(Visual::slot());
        let has_entries = self.shared.try_borrow().is_ok_and(|s| !s.entries.is_empty());
        if !has_entries && vis_tc.is_none() && changes.created.is_empty() && retagged.is_empty() { return; }

        let mut candidates: Vec<NodeId> = Vec::new();
        for &id in &changes.created { if has_overlay_row(store, id) { candidates.push(id); } }
        if let Some(tc) = vis_tc {
            for &id in &tc.nodes { if has_overlay_row(store, id) || self.is_tracked(id) { candidates.push(id); } }
            for &id in &tc.detached { if self.is_tracked(id) { candidates.push(id); } }
        }
        if has_entries {
            let mut check_rtl = !changes.children.is_empty();
            if let Some(tc) = changes.table(Layout::slot()) {
                let dir_mask = Layout::DIRECTION.word_mask();
                let size_mask = Layout::WIDTH.word_mask() | Layout::HEIGHT.word_mask();
                check_rtl |= !tc.detached.is_empty();
                for (&id, &mask) in tc.nodes.iter().zip(&tc.masks) {
                    if self.is_tracked(id) || ((mask & size_mask) != 0 && has_overlay_row(store, id)) {
                        candidates.push(id);
                    }
                    if (mask & dir_mask) != 0 { check_rtl = true; }
                }
                for &id in &tc.detached { if self.is_tracked(id) { candidates.push(id); } }
            }
            if check_rtl && let Ok(shared) = self.shared.try_borrow() {
                for (&id, entry) in &shared.entries {
                    if store.is_live(id) && entry.is_rtl != is_node_rtl(store, id) {
                        candidates.push(id);
                    }
                }
            }
            if nativeview_tables::usage::scroll_used()
                && let Some(tc) = changes.table(Scroll::slot())
            {
                for &id in &tc.nodes { if self.is_tracked(id) { candidates.push(id); } }
                for &id in &tc.detached { if self.is_tracked(id) { candidates.push(id); } }
            }
            for &id in retagged { if self.is_tracked(id) || has_overlay_row(store, id) { candidates.push(id); } }
        }
        if candidates.is_empty() { return; }
        candidates.sort_unstable();
        candidates.dedup();
        for id in candidates { self.sync_one(doc, store, id, live_elements.get(&id), dom_shadow, resync); }
        if self.shared.try_borrow().is_ok_and(|s| s.entries.is_empty()) { self.disconnect_observer(); }
    }

    fn sync_one(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        id: NodeId,
        el_opt: Option<&web_sys::Element>,
        dom_shadow: &mut DomShadow,
        resync: &mut Vec<NodeId>,
    ) {
        let Some(el) = el_opt.filter(|_| store.is_live(id)) else {
            if self.remove(id) { dom_shadow.invalidate_attr(id, "style"); }
            return;
        };
        let Some(vis) = store.try_row::<Visual>(id) else {
            if self.remove(id) {
                dom_shadow.invalidate_attr(id, "style");
                resync.push(id);
            }
            return;
        };
        let bb = nativeview_tables::usage::box_borders_used().then(|| load_box_borders(store, vis.box_borders())).flatten();
        let dash_pattern = bb.as_ref().and_then(|b| b.dash);
        let dash_border = effective_dash_border(vis, bb.as_ref());
        let has_custom_dash = dash_border.is_some();
        let (border_res, clip_res, mask_res) = (vis.border_shape(), vis.clip_path(), vis.mask_image());
        let border_view = overlay_shape(node_border_shape_for(store, Some(id), vis), false);
        let clip_view = overlay_shape(active_box_shape(store, clip_res), true);
        let mask_view = (!mask_res.is_none()).then(|| store.resource::<MaskImageRes>(mask_res)).flatten();
        let needs_cutout = mask_view.as_ref().is_some_and(cutout_needs_wasm_mask);
        let border_needs_clip = border_view.is_some();

        if !border_needs_clip && !has_custom_dash && clip_view.is_none() && !needs_cutout {
            let keep_concentric = vis.corner_radius_mode() == CornerRadiusMode::Concentric
                && self.shared.try_borrow().is_ok_and(|s| s.entries.get(&id).is_some_and(|e| e.concentric_owned));
            if !keep_concentric && self.remove(id) {
                dom_shadow.invalidate_attr(id, "style");
                resync.push(id);
            }
            return;
        }

        let bws = resolved_border_widths(store, id, vis);
        let bb_res = vis.box_borders();
        let is_rtl = is_node_rtl(store, id);
        let (flat_clip_mask, flat_clip_slots, edge_stripe) =
            resolve_entry_flat_and_stripe(store, id, vis, bb.as_ref(), is_rtl, border_view);
        let is_static_pos = store.try_row::<Layout>(id).is_none_or(|l| l.position() == Position::Static);
        let scalar_bw = if vis.border_width().is_finite() && vis.border_width() > 0.0 { vis.border_width() } else { 0.0 };
        let (bw, border_style) = match dash_border {
            Some((dw, ds)) if scalar_bw <= 0.0 || !matches!(vis.border_style(), BorderStyle::Dashed | BorderStyle::Dotted) => (dw, ds),
            _ => (scalar_bw, vis.border_style()),
        };
        let explicit_clip = active_box_shape(store, clip_res).is_some();
        let scroll_fade = if needs_cutout && nativeview_tables::usage::scroll_used() {
            store.try_row::<Scroll>(id).and_then(|sc| {
                let len = sc.fading_edge_length();
                (sc.axes() != ScrollAxes::None && len.is_finite() && len > 0.0)
                    .then_some((sc.axes(), len, sc.scrollbars() != Scrollbars::Never))
            })
        } else {
            None
        };
        let inset_shadows = if border_needs_clip {
            collect_inset_shadows(store, vis.box_shadows())
        } else {
            Vec::new()
        };

        if !self.ensure_observer() { return; }
        let Ok(mut shared) = self.shared.try_borrow_mut() else { return };
        let SharedBoxShapeState {
            entries, element_to_id, id_scope, path_scratch, pad_path_scratch, ring_scratch,
            clip_scratch, style_scratch,
        } = &mut *shared;

        if let Some(entry) = entries.get_mut(&id) {
            if !entry.el.is_same_node(Some(el)) {
                unobserve_entry(&self.observer, element_to_id, entry);
                remove_chrome(entry);
                entry.el = el.clone();
                entry.host_chrome_active = false;
                entry.set_relative_pos = false;
                entry.last_w = 0.0;
                entry.last_h = 0.0;
                entry.last_pad = (0.0, 0.0, 0.0, 0.0);
                entry.last_shape_path.clear();
                entry.last_clip_path.clear();
                entry.cached_cutout = CachedCutoutMask::default();
                observe_element(&self.observer, element_to_id, id, el);
            }
            let mut changed = (entry.border_width - bw).abs() > 1e-4
                || entry.border_widths.iter().zip(bws).any(|(&a, b)| (a - b).abs() > 1e-4)
                || entry.flat_clip_mask != flat_clip_mask
                || entry.flat_clip_slots != flat_clip_slots
                || entry.edge_stripe != edge_stripe
                || entry.box_borders_res != bb_res
                || entry.is_rtl != is_rtl
                || entry.border_style != border_style
                || entry.dash_pattern != dash_pattern
                || entry.border_needs_clip != border_needs_clip
                || entry.explicit_clip != explicit_clip
                || entry.is_static_pos != is_static_pos
                || entry.scroll_fade != scroll_fade
                || entry.inset_shadows != inset_shadows;
            entry.border = if border_needs_clip {
                track_shape(border_res, border_view, entry.border.take(), &mut changed)
            } else if has_custom_dash {
                track_owned_shape(Some(dash_border_shape(store, id, vis)), entry.border.take(), &mut changed)
            } else {
                if entry.border.is_some() { changed = true; }
                None
            };
            entry.clip = track_shape(clip_res, clip_view, entry.clip.take(), &mut changed);
            entry.cutout = track_cutout(mask_res, mask_view, entry.cutout.take(), &mut changed);
            entry.border_width = bw;
            entry.border_widths = bws;
            entry.flat_clip_mask = flat_clip_mask;
            entry.flat_clip_slots = flat_clip_slots;
            entry.edge_stripe = edge_stripe;
            entry.box_borders_res = bb_res;
            entry.is_rtl = is_rtl;
            entry.border_style = border_style;
            entry.dash_pattern = dash_pattern;
            entry.border_needs_clip = border_needs_clip;
            entry.explicit_clip = explicit_clip;
            entry.is_static_pos = is_static_pos;
            entry.scroll_fade = scroll_fade;
            entry.inset_shadows = inset_shadows;
            let (mut dirty_style, mut cleared_inline) = sync_host_inline_state(entry);
            if entry.cutout.is_none() && entry.cached_cutout.is_active() {
                clear_cutout_inline(&entry.el, &mut entry.cached_cutout);
                dirty_style = true;
                cleared_inline = true;
            }
            if dirty_style { dom_shadow.invalidate_attr(id, "style"); }
            if cleared_inline { resync.push(id); }
            if changed && entry.last_w > 0.0 && entry.last_h > 0.0 {
                render_entry_at_size(
                    doc, id, id_scope.as_deref(), entry, entry.last_w, entry.last_h,
                    path_scratch, pad_path_scratch, ring_scratch, clip_scratch, style_scratch,
                );
            }
        } else {
            let mut changed = false;
            let border = if border_needs_clip {
                track_shape(border_res, border_view, None, &mut changed)
            } else if has_custom_dash {
                track_owned_shape(Some(dash_border_shape(store, id, vis)), None, &mut changed)
            } else { None };
            let clip = track_shape(clip_res, clip_view, None, &mut changed);
            let cutout = track_cutout(mask_res, mask_view, None, &mut changed);
            observe_element(&self.observer, element_to_id, id, el);
            let mut entry = ShapeEntry {
                el: el.clone(), border, clip, cutout,
                border_width: bw, border_widths: bws, flat_clip_mask,
                flat_clip_slots, edge_stripe, box_borders_res: bb_res,
                is_rtl, border_style, dash_pattern,
                border_needs_clip, concentric_owned: false, explicit_clip, is_static_pos,
                host_chrome_active: false, set_relative_pos: false, suppress_host_bc: false,
                inset_shadows,
                chrome_el: None, chrome_bg_fo: None, stripe_defs_el: None,
                stripe_group_el: None, path_el: None, path_el_2: None,
                pad_path_el: None, flat_rect_els: [None, None],
                flat_pad_rect_els: [None, None], shadow_dom: ShadowChromeDom::default(),
                last_w: 0.0, last_h: 0.0, last_pad: (0.0, 0.0, 0.0, 0.0),
                last_shape_path: String::new(), last_clip_path: String::new(),
                scroll_fade, cached_cutout: CachedCutoutMask::default(),
            };
            if sync_host_inline_state(&mut entry).0 {
                dom_shadow.invalidate_attr(id, "style");
            }
            entries.insert(id, entry);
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

/// Manages the lazy single-instance `ResizeObserver` and internal SVG overlays for custom shapes,
/// `overflow: visible` chrome fills, custom `DashPattern` borders, Fast Path 2 `Cutout` masks, and
/// Safari/Firefox inset shadows.
#[derive(Default)]
pub(crate) struct BoxShapeOverlayManager {
    core: Rc<RefCell<BoxShapeCore>>,
}

impl Drop for BoxShapeOverlayManager {
    fn drop(&mut self) {
        self.clear();
    }
}

impl BoxShapeOverlayManager {
    #[inline]
    pub(crate) fn is_tracked(&self, id: NodeId) -> bool {
        self.core.try_borrow().is_ok_and(|c| c.is_tracked(id))
    }

    #[inline]
    pub(crate) fn has_chrome_element(&self, parent: NodeId) -> bool {
        self.core.try_borrow().is_ok_and(|c| {
            c.shared.try_borrow().is_ok_and(|s| s.entries.get(&parent).is_some_and(|e| e.chrome_el.is_some()))
        })
    }

    #[inline]
    pub(crate) fn is_chrome_element(&self, parent: NodeId, el: &web_sys::Element) -> bool {
        self.core.try_borrow().is_ok_and(|c| {
            c.shared.try_borrow().is_ok_and(|s| {
                s.entries.get(&parent).and_then(|e| e.chrome_el.as_ref()).is_some_and(|ch| ch.is_same_node(Some(el)))
            })
        })
    }

    /// Re-applies cached CSSOM `clip-path`, border-chrome inline vars, and `mask-image` right
    /// after `sync_full_element` rewrites the element's `style` attribute.
    pub(crate) fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        let Ok(core) = self.core.try_borrow() else { return };
        let Ok(shared) = core.shared.try_borrow() else { return };
        let Some(entry) = shared.entries.get(&id).filter(|e| e.el.is_same_node(Some(el))) else { return };
        if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
            if entry.host_chrome_active {
                if !entry.last_shape_path.is_empty() {
                    let _ = html_el.style().set_property("--nv-bs-path", &entry.last_shape_path);
                }
                apply_border_chrome_host_style(html_el, entry.set_relative_pos, entry.suppress_host_bc);
            } else if !entry.last_clip_path.is_empty() {
                let _ = html_el.style().set_property("clip-path", &entry.last_clip_path);
            }
        }
        apply_cutout_inline(el, &entry.cached_cutout);
    }

    /// Returns a weak-backed callback allowing `ConcentricManager` to push dynamic squircle
    /// overlays into this manager without holding a cyclic reference.
    pub(crate) fn concentric_sink(&self) -> ConcentricShapeSink {
        let weak = Rc::downgrade(&self.core);
        Rc::new(move |doc, id, el, shape, w, h, vis| {
            if let Some(core) = weak.upgrade()
                && let Ok(mut mgr) = core.try_borrow_mut()
            {
                mgr.set_concentric_shape(doc, id, el, shape, w, h, vis);
            }
        })
    }

    pub(crate) fn remove(&mut self, id: NodeId) -> bool {
        self.core.try_borrow_mut().is_ok_and(|mut c| c.remove(id))
    }

    pub(crate) fn clear(&mut self) {
        if let Ok(mut c) = self.core.try_borrow_mut() { c.clear(); }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync(
        &mut self,
        doc: &web_sys::Document,
        id_scope: Option<&str>,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        resync: &mut Vec<NodeId>,
    ) {
        if let Ok(mut c) = self.core.try_borrow_mut() {
            c.sync(doc, id_scope, store, changes, live_elements, retagged, dom_shadow, resync);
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

fn handle_shape_resize_entries(shared: &Rc<RefCell<SharedBoxShapeState>>, entries: &js_sys::Array) {
    let len = entries.length();
    if len == 0 { return; }
    let Ok(mut guard) = shared.try_borrow_mut() else { return };
    let SharedBoxShapeState {
        entries: map, element_to_id, id_scope, path_scratch, pad_path_scratch, ring_scratch,
        clip_scratch, style_scratch,
    } = &mut *guard;
    let Some(id_map) = element_to_id.as_ref() else { return };
    for i in 0..len {
        let Ok(obs) = entries.get(i).dyn_into::<web_sys::ResizeObserverEntry>() else { continue };
        let target = obs.target();
        if !target.is_connected() { continue; }
        let Some(id) = id_map.get(target.as_ref()).as_f64().and_then(|r| NodeId::from_raw(r as u32)) else { continue };
        let Some(entry) = map.get_mut(&id).filter(|e| e.el.is_same_node(Some(&target))) else { continue };
        let (w, h) = extract_entry_size(&obs);
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 { continue; }
        let pad = measure_padding_box(&entry.el, w, h, entry.border_widths);
        let unchanged = (w - entry.last_w).abs() < 0.01
            && (h - entry.last_h).abs() < 0.01
            && (pad.0 - entry.last_pad.0).abs() < 0.01
            && (pad.1 - entry.last_pad.1).abs() < 0.01
            && (pad.2 - entry.last_pad.2).abs() < 0.01
            && (pad.3 - entry.last_pad.3).abs() < 0.01;
        if unchanged { continue; }
        entry.last_w = w;
        entry.last_h = h;
        if let Some(doc) = target.owner_document() {
            render_entry_at_size(
                &doc, id, id_scope.as_deref(), entry, w, h,
                path_scratch, pad_path_scratch, ring_scratch, clip_scratch, style_scratch,
            );
        }
    }
}
