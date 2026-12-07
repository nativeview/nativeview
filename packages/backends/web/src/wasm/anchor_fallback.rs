//! Live `wasm32` anchor positioning fallback (`OverlayAnchorFallbackManager`) for browsers
//! without native CSS Anchor Positioning or CSS `@container anchored(fallback: ...)` queries,
//! plus `OverlayFlags::AUTO_SIZE`, `Side*` queries, and `anchor-fill` size matching.
//!
//! Resolves anchor targets directly from `NodeStore` via [`nativeview_layout::AnchorIndex`] and
//! caches their live DOM elements (zero DOM readback `[INV:web-no-dom-readback]`, O(1) per scroll
//! tick).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_layout::overlay::{
    PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
};
use nativeview_layout::{
    AnchorIndex, is_ancestor_of, subtree_has_anchored_fallback_rules,
};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorFlags, AnchorSizeMatch, Display, Layout, Overlay, OverlayFlags,
    OverlayPlacement, Position, Responsive,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::css::write_px;
use crate::events::DomListenerGuard;
use crate::overlay_anchor::{
    FALLBACK_STYLE_PROPS, clamp_overlay_max_height, fallback_kind_attr_value,
    needs_js_anchor_fallback, needs_js_anchored_fallback_state, side_css_keyword,
};

#[wasm_bindgen(inline_js = "
export function nv_supports_css_anchor() {
  return typeof CSS !== 'undefined'
    && typeof CSS.supports === 'function'
    && CSS.supports('anchor-name', '--a')
    && CSS.supports('position-area', 'bottom center');
}
export function nv_supports_css_anchored_queries() {
  return typeof CSS !== 'undefined'
    && typeof CSS.supports === 'function'
    && CSS.supports('container-type', 'anchored');
}
")]
extern "C" {
    fn nv_supports_css_anchor() -> bool;
    fn nv_supports_css_anchored_queries() -> bool;
}

fn clear_fallback_styles(el: &web_sys::Element) {
    let _ = el.remove_attribute("data-nv-anchor-fallback");
    let _ = el.remove_attribute("data-nv-anchor-side");
    if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
        let style = html_el.style();
        for prop in FALLBACK_STYLE_PROPS {
            let _ = style.remove_property(prop);
        }
    }
}

#[derive(Clone)]
struct FallbackEntry {
    el: web_sys::Element,
    anchor_name: String,
    anchor_node: Option<NodeId>,
    anchor_el: Option<web_sys::Element>,
    is_fixed: bool,
    opts: PositionOptions,
    size_match: AnchorSizeMatch,
    inset_over: bool,
    author_max_height: Length,
}

/// Owns active `getBoundingClientRect()` fallback registrations and a single pair of shared
/// capture-scroll + resize listeners that detach automatically when empty or dropped.
pub(crate) struct OverlayAnchorFallbackManager {
    supports_css_anchor: bool,
    supports_css_anchored_queries: bool,
    entries: Rc<RefCell<HashMap<NodeId, FallbackEntry>>>,
    anchor_index: AnchorIndex,
    dfs_stack: Vec<NodeId>,
    dirty: bool,
    listeners: Option<[DomListenerGuard; 2]>,
}

impl Default for OverlayAnchorFallbackManager {
    fn default() -> Self {
        Self {
            supports_css_anchor: nv_supports_css_anchor(),
            supports_css_anchored_queries: nv_supports_css_anchored_queries(),
            entries: Rc::new(RefCell::new(HashMap::default())),
            anchor_index: AnchorIndex::new(),
            dfs_stack: Vec::new(),
            dirty: false,
            listeners: None,
        }
    }
}

impl OverlayAnchorFallbackManager {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    #[inline]
    pub(crate) fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    /// Stops the JS fallback for `id`; `true` when it cleared fallback positioning properties
    /// from the element's inline style (which the caller must then rewrite).
    pub(crate) fn remove(&mut self, id: NodeId) -> bool {
        let (removed, empty) = {
            let mut map = self.entries.borrow_mut();
            let removed = map.remove(&id);
            (removed, map.is_empty())
        };
        let cleared = removed.is_some();
        if let Some(entry) = removed {
            clear_fallback_styles(&entry.el);
        }
        if empty {
            self.dirty = false;
            self.listeners = None;
        }
        cleared
    }

    pub(crate) fn clear(&mut self) {
        let drained: Vec<FallbackEntry> = self
            .entries
            .borrow_mut()
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        for entry in drained {
            clear_fallback_styles(&entry.el);
        }
        self.anchor_index.clear();
        self.dfs_stack.clear();
        self.dirty = false;
        self.listeners = None;
    }

    /// Starts, updates or stops the JS fallback for `id`; `true` when the element's inline
    /// style holds (or just lost) fallback positioning properties.
    pub(crate) fn sync_node(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
    ) -> bool {
        let layout = store.try_row::<Layout>(id);
        let disp = layout.as_ref().map_or(Display::Flex, |l| l.display());
        let pos = layout.as_ref().map_or(Position::Static, |l| l.position());
        if matches!(disp, Display::None | Display::Contents) {
            return self.remove(id);
        }
        let spec = if let Some(ov) = store.try_row::<Overlay>(id) {
            let opts = ov.options();
            let anchor_id = ov.anchor_id();
            let active = opts.contains(OverlayFlags::OPEN) && !anchor_id.is_empty();
            let force_js = needs_js_anchor_fallback(self.supports_css_anchor, !anchor_id.is_empty(), opts);
            active.then(|| (
                anchor_id,
                force_js,
                true,
                ov.placement(),
                ov.offset_px(),
                ov.viewport_padding_px(),
                opts.contains(OverlayFlags::FLIP),
                opts.contains(OverlayFlags::SHIFT),
                opts.contains(OverlayFlags::AUTO_SIZE),
                ov.size_match(),
                false,
                layout.as_ref().map_or(Length::AUTO, |l| l.max_height()),
            ))
        } else if let Some(r) = store.try_row::<Responsive>(id)
            && r.has_anchor_target()
            && matches!(pos, Position::Absolute | Position::Fixed)
        {
            let flags = r.anchor_flags();
            let adj = r.anchor_placement().adjacent();
            Some((
                r.anchor_target(),
                !self.supports_css_anchor,
                pos == Position::Fixed,
                adj.unwrap_or(OverlayPlacement::Bottom),
                r.anchor_offset_px(),
                0.0,
                flags.contains(AnchorFlags::FLIP),
                flags.contains(AnchorFlags::SHIFT),
                false,
                r.anchor_size_match(),
                adj.is_none(),
                Length::AUTO,
            ))
        } else {
            None
        };
        let Some((anchor_name, force_js, is_fixed, placement, offset, viewport_padding, flip, shift, auto_size, size_match, inset_over, author_max_height)) = spec else {
            return self.remove(id);
        };
        let need_fb = force_js || needs_js_anchored_fallback_state(
            self.supports_css_anchored_queries,
            subtree_has_anchored_fallback_rules(store, id, &mut self.dfs_stack),
        );
        if !need_fb {
            return self.remove(id);
        }
        let (anchor_node, anchor_el) = self
            .entries
            .borrow()
            .get(&id)
            .filter(|e| e.anchor_name == anchor_name)
            .map_or((None, None), |e| (e.anchor_node, e.anchor_el.clone()));
        let entry = FallbackEntry {
            el: el.clone(),
            anchor_name: anchor_name.to_owned(),
            anchor_node,
            anchor_el,
            is_fixed,
            opts: PositionOptions { placement, offset, viewport_padding, flip, shift, auto_size, fallback_placements: Vec::new() },
            size_match,
            inset_over,
            author_max_height,
        };
        self.entries.borrow_mut().insert(id, entry);
        self.dirty = true;
        self.ensure_listeners();
        true
    }

    /// Resolves and caches every active fallback entry's target anchor `NodeId` and live DOM
    /// `Element` directly from `NodeStore` via [`AnchorIndex`] (zero DOM queries or readback).
    pub(crate) fn resolve_anchor_elements(
        &mut self,
        store: &NodeStore,
        live_elements: &HashMap<NodeId, web_sys::Element>,
    ) {
        let mut entries = self.entries.borrow_mut();
        if entries.is_empty() {
            return;
        }
        self.anchor_index.rebuild_named(store);
        for (&id, entry) in entries.iter_mut() {
            let aid = self
                .anchor_index
                .lookup_scoped(store, id, &entry.anchor_name, true)
                .filter(|&a| a != id && !is_ancestor_of(store, id, a));
            entry.anchor_node = aid;
            entry.anchor_el = aid.and_then(|a| live_elements.get(&a).cloned());
        }
    }

    pub(crate) fn reposition_all(&self) {
        let entries = self.entries.borrow();
        reposition_entries(&entries, None);
    }

    fn ensure_listeners(&mut self) {
        if self.listeners.is_some() {
            return;
        }
        let Some(win) = web_sys::window() else {
            return;
        };
        let target: web_sys::EventTarget = win.into();
        let make = |name: &'static str, capture: bool, filter_scroll: bool| {
            let entries = Rc::clone(&self.entries);
            let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
                if let Ok(map) = entries.try_borrow() {
                    let scroll_el = filter_scroll
                        .then(|| ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()))
                        .flatten();
                    reposition_entries(&map, scroll_el.as_ref());
                }
            });
            DomListenerGuard::attach(target.clone(), name, capture, cb)
        };
        self.listeners = Some([make("scroll", true, true), make("resize", false, false)]);
    }
}

fn is_composed_ancestor(ancestor: &web_sys::Node, descendant: &web_sys::Node) -> bool {
    let mut cur = descendant.parent_node();
    while let Some(node) = cur {
        if node.is_same_node(Some(ancestor)) {
            return true;
        }
        cur = node
            .parent_node()
            .or_else(|| node.dyn_ref::<web_sys::ShadowRoot>().map(|sr| sr.host().into()));
    }
    false
}

fn reposition_entries(
    entries: &HashMap<NodeId, FallbackEntry>,
    scroll_target: Option<&web_sys::Element>,
) {
    let Some(win) = (!entries.is_empty()).then(web_sys::window).flatten() else {
        return;
    };
    let active: Vec<_> = entries
        .values()
        .filter_map(|entry| {
            let anchor_el = entry.anchor_el.as_ref()?;
            if !entry.el.is_connected() || !anchor_el.is_connected() {
                return None;
            }
            if let Some(st) = scroll_target
                && !is_composed_ancestor(st.as_ref(), anchor_el.as_ref())
            {
                return None;
            }
            let html_el = entry.el.dyn_ref::<web_sys::HtmlElement>()?.clone();
            let scroll_pos = if entry.opts.auto_size {
                (entry.el.scroll_top(), entry.el.scroll_left())
            } else {
                (0, 0)
            };
            Some((entry, anchor_el.clone(), html_el, scroll_pos))
        })
        .collect();
    if active.is_empty() {
        return;
    }

    // Phase 0: disable CSS `position-area` and clear stale inline coords/`AUTO_SIZE` bounds.
    for (entry, _, html_el, _) in &active {
        let style = html_el.style();
        let _ = style.set_property("position-area", "none");
        let _ = style.set_property("margin", "0");
        for prop in ["left", "top"].into_iter().filter(|_| !entry.inset_over) {
            let _ = style.remove_property(prop);
        }
        if entry.opts.auto_size {
            for prop in ["min-width", "max-width", "max-height"] {
                let _ = style.remove_property(prop);
            }
        }
    }

    // Phase 1: read-all viewport, rects, and `offsetParent` padding-box origins (zero DOM writes).
    let vp_w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let vp_h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let viewport = OverlayViewport::new(vp_w, vp_h);
    let mut updates = Vec::with_capacity(active.len());
    for &(entry, ref anchor_el, ref html_el, scroll_pos) in &active {
        let ar = anchor_el.get_bounding_client_rect();
        let or = entry.el.get_bounding_client_rect();
        let (op_x, op_y) = if !entry.is_fixed
            && let Some(op) = html_el.offset_parent()
        {
            let opr = op.get_bounding_client_rect();
            (
                opr.left() as f32 + op.client_left() as f32,
                opr.top() as f32 + op.client_top() as f32,
            )
        } else {
            (0.0, 0.0)
        };
        let anchor_w = (ar.width() as f32).max(0.0);
        let anchor_h = (ar.height() as f32).max(0.0);
        let eff_w = if entry.size_match.matches_width() {
            anchor_w
        } else if entry.opts.auto_size {
            (or.width() as f32).max(anchor_w)
        } else {
            or.width() as f32
        };
        let eff_h = if entry.size_match.matches_height() {
            anchor_h
        } else {
            or.height() as f32
        };
        let (x, y, max_w, max_h, fb_attr, side_attr) = if entry.inset_over {
            (
                ar.left() as f32,
                ar.top() as f32,
                None,
                None,
                fallback_kind_attr_value(AnchorFallbackKind::None),
                None,
            )
        } else {
            let pos = compute_overlay_position(
                Rect::new(ar.left() as f32, ar.top() as f32, anchor_w, anchor_h),
                Size::new(eff_w, eff_h),
                viewport,
                &entry.opts,
            );
            let max_h = clamp_overlay_max_height(pos.max_height, entry.author_max_height, vp_h);
            (
                pos.x,
                pos.y,
                pos.max_width,
                max_h,
                fallback_kind_attr_value(pos.fallback.kind),
                pos.fallback.side.map(side_css_keyword),
            )
        };
        let min_w = (entry.opts.auto_size && anchor_w > 0.0)
            .then(|| max_w.map_or(anchor_w, |mw| anchor_w.min(mw)));
        let match_w = entry.size_match.matches_width().then_some(eff_w);
        let match_h = entry.size_match.matches_height().then_some(eff_h);
        updates.push((
            html_el.clone(),
            entry.is_fixed,
            x - op_x,
            y - op_y,
            match_w,
            match_h,
            min_w,
            max_w,
            max_h,
            fb_attr,
            side_attr,
            scroll_pos,
        ));
    }

    // Phase 2: write-all inline positioning styles and fallback attributes in one batch.
    let mut buf = String::with_capacity(16);
    let set_opt_px = |style: &web_sys::CssStyleDeclaration, buf: &mut String, prop: &str, v: Option<f32>| {
        if let Some(px) = v {
            buf.clear();
            write_px(px, buf);
            let _ = style.set_property(prop, buf);
        } else {
            let _ = style.remove_property(prop);
        }
    };
    for (html_el, is_fixed, x, y, match_w, match_h, min_w, max_w, max_h, fb_attr, side_attr, _) in
        &updates
    {
        let style = html_el.style();
        let _ = style.set_property("position", if *is_fixed { "fixed" } else { "absolute" });
        set_opt_px(&style, &mut buf, "left", Some(*x));
        set_opt_px(&style, &mut buf, "top", Some(*y));
        if match_w.is_some() {
            set_opt_px(&style, &mut buf, "width", *match_w);
        }
        if match_h.is_some() {
            set_opt_px(&style, &mut buf, "height", *match_h);
        }
        set_opt_px(&style, &mut buf, "min-width", *min_w);
        set_opt_px(&style, &mut buf, "max-width", *max_w);
        set_opt_px(&style, &mut buf, "max-height", *max_h);
        let _ = html_el.set_attribute("data-nv-anchor-fallback", fb_attr);
        if let Some(side) = side_attr {
            let _ = html_el.set_attribute("data-nv-anchor-side", side);
        } else {
            let _ = html_el.remove_attribute("data-nv-anchor-side");
        }
    }

    // Phase 3: restore snapshotted `AUTO_SIZE` scroll offsets after all style writes complete.
    for (html_el, _, _, _, _, _, _, _, _, _, _, (st, sl)) in updates {
        if st != 0 {
            html_el.set_scroll_top(st);
        }
        if sl != 0 {
            html_el.set_scroll_left(sl);
        }
    }
}
