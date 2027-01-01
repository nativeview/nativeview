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
    AnchorFallbackKind, AnchorFlags, AnchorPlacement, AnchorSizeMatch, Display, Layout, Overlay, OverlayFlags,
    OverlayPlacement, Position, Responsive,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::caps::WebCap;
use crate::css::write_px;
use crate::document_host::MOUNT_ROOT_SELECTOR;
use crate::events::DomListenerGuard;
use crate::overlay_anchor::{
    FALLBACK_STYLE_PROPS, FallbackInlineCache, FallbackSyncState, SurfaceBox, clamp_overlay_max_height,
    fallback_kind_attr_value, layout_on_surface, needs_js_anchor_fallback, needs_js_anchored_fallback_state,
    place_on_surface, side_css_keyword, surface_box,
};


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

fn apply_fallback_inline_cache(
    style: &web_sys::CssStyleDeclaration,
    cache: &FallbackInlineCache,
    buf: &mut String,
) {
    let set_opt_px = |buf: &mut String, prop: &str, v: Option<f32>| {
        if let Some(px) = v {
            buf.clear();
            write_px(px, buf);
            let _ = style.set_property(prop, buf);
        } else {
            let _ = style.remove_property(prop);
        }
    };
    let _ = style.set_property("position-area", "none");
    let _ = style.set_property("margin", "0");
    let _ = style.set_property("right", "auto");
    let _ = style.set_property("bottom", "auto");
    let _ = style.set_property("position", if cache.is_fixed { "fixed" } else { "absolute" });
    set_opt_px(buf, "left", Some(cache.left));
    set_opt_px(buf, "top", Some(cache.top));
    if cache.width.is_some() {
        set_opt_px(buf, "width", cache.width);
    }
    if cache.height.is_some() {
        set_opt_px(buf, "height", cache.height);
    }
    set_opt_px(buf, "min-width", cache.min_width);
    set_opt_px(buf, "max-width", cache.max_width);
    set_opt_px(buf, "max-height", cache.max_height);
}

/// Where a node stands.
#[derive(Clone, Copy)]
enum Place {
    /// Next to its anchor.
    Beside,
    /// On top of it.
    Over,
    /// At the insets of its surface, which is the anchor then.
    OnSurface(SurfaceBox),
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
    place: Place,
    author_max_height: Length,
    last_written: Option<FallbackInlineCache>,
}

impl FallbackEntry {
    /// Whether it sets the width and the height itself.
    fn sets_size(&self) -> [bool; 2] {
        match self.place {
            Place::OnSurface(of) => {
                let (_, size) = place_on_surface(Rect::new(0.0, 0.0, 0.0, 0.0), Size::new(0.0, 0.0), of);
                size.map(|side| side.is_some())
            }
            Place::Beside | Place::Over => [self.size_match.matches_width(), self.size_match.matches_height()],
        }
    }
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
            supports_css_anchor: crate::web_caps().has(WebCap::AnchorPositioning),
            supports_css_anchored_queries: crate::web_caps().has(WebCap::AnchoredContainerQueries),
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

    /// Stops the JS fallback for `id`; returns [`FallbackSyncState::Exited`] when fallback
    /// positioning properties were removed (so the caller restores author `style`).
    pub(crate) fn remove(&mut self, id: NodeId) -> FallbackSyncState {
        let (removed, empty) = {
            let mut map = self.entries.borrow_mut();
            let removed = map.remove(&id);
            (removed, map.is_empty())
        };
        let state = if let Some(entry) = removed {
            clear_fallback_styles(&entry.el);
            FallbackSyncState::Exited
        } else {
            FallbackSyncState::Inactive
        };
        if empty {
            self.dirty = false;
            self.listeners = None;
        }
        state
    }

    /// Re-applies the last fallback-owned inline positioning properties onto `el` purely from Rust
    /// state after an author `style` attribute rewrite (zero DOM readback).
    pub(crate) fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        let Some(cache) = self.entries.borrow().get(&id).and_then(|e| e.last_written) else {
            return;
        };
        if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
            let mut buf = String::with_capacity(16);
            apply_fallback_inline_cache(&html_el.style(), &cache, &mut buf);
        }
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

    /// Starts, updates, or stops the JS fallback for `id`, preserving cached fallback inline props
    /// across active retargets so `left`/`top`/`width`/`height` are not wiped before Phase 1.
    pub(crate) fn sync_node(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
    ) -> FallbackSyncState {
        let layout = store.try_row::<Layout>(id);
        let disp = layout.as_ref().map_or(Display::Flex, |l| l.display());
        let pos = layout.as_ref().map_or(Position::Static, |l| l.position());
        if matches!(disp, Display::None | Display::Contents) {
            return self.remove(id);
        }
        let spec = if let Some(ov) = store.try_row::<Overlay>(id) {
            let opts = ov.options();
            let anchor_id = ov.anchor_id();
            let on_surface = layout_on_surface(store, id).map(|layout| surface_box(&layout));
            let active = opts.contains(OverlayFlags::OPEN) && (!anchor_id.is_empty() || on_surface.is_some());
            let force_js = needs_js_anchor_fallback(self.supports_css_anchor, !anchor_id.is_empty(), opts)
                || (on_surface.is_some() && !self.supports_css_anchor);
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
                on_surface.map_or(Place::Beside, Place::OnSurface),
                layout.as_ref().map_or(Length::AUTO, |l| l.max_height()),
            ))
        } else if let Some(r) = store.try_row::<Responsive>(id)
            && r.has_anchor_target()
            // Without anchor positioning these are a list.
            && r.anchor_placement() != AnchorPlacement::Stack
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
                if adj.is_none() { Place::Over } else { Place::Beside },
                Length::AUTO,
            ))
        } else {
            None
        };
        let Some((anchor_name, force_js, is_fixed, placement, offset, viewport_padding, flip, shift, auto_size, size_match, place, author_max_height)) = spec else {
            return self.remove(id);
        };
        let need_fb = force_js
            || !matches!(place, Place::OnSurface(_))
                && needs_js_anchored_fallback_state(
                    self.supports_css_anchored_queries,
                    subtree_has_anchored_fallback_rules(store, id, &mut self.dfs_stack),
                );
        if !need_fb {
            return self.remove(id);
        }
        let (was_active, anchor_node, anchor_el, last_written) = self
            .entries
            .borrow()
            .get(&id)
            .map_or((false, None, None, None), |e| {
                let (an, ael) = if e.anchor_name == anchor_name {
                    (e.anchor_node, e.anchor_el.clone())
                } else {
                    (None, None)
                };
                (true, an, ael, e.last_written)
            });
        let mut entry = FallbackEntry {
            el: el.clone(),
            anchor_name: anchor_name.to_owned(),
            anchor_node,
            anchor_el,
            is_fixed,
            opts: PositionOptions { placement, offset, viewport_padding, flip, shift, auto_size, fallback_placements: Vec::new() },
            size_match,
            place,
            author_max_height,
            last_written,
        };
        // A size that it set before and does not set any more gives way to that of the author.
        let is_freed = last_written.is_some_and(|last: FallbackInlineCache| {
            let set = [last.width.is_some(), last.height.is_some()];
            set.iter().zip(entry.sets_size()).any(|(was_set, is_set)| *was_set && !is_set)
        });
        if is_freed {
            clear_fallback_styles(el);
            entry.last_written = None;
        }
        self.entries.borrow_mut().insert(id, entry);
        self.dirty = true;
        self.ensure_listeners();
        if is_freed { FallbackSyncState::Exited } else { FallbackSyncState::Active { was_active } }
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
            if let Place::OnSurface(_) = entry.place {
                entry.anchor_el = entry.el.closest(MOUNT_ROOT_SELECTOR).ok().flatten();
                continue;
            }
            let aid = self
                .anchor_index
                .lookup_scoped(store, id, &entry.anchor_name, true)
                .filter(|&a| a != id && !is_ancestor_of(store, id, a));
            entry.anchor_node = aid;
            entry.anchor_el = aid.and_then(|a| live_elements.get(&a).cloned());
        }
    }

    pub(crate) fn reposition_all(&self) {
        let mut entries = self.entries.borrow_mut();
        reposition_entries(&mut entries, None);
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
                if let Ok(mut map) = entries.try_borrow_mut() {
                    let scroll_el = filter_scroll
                        .then(|| ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()))
                        .flatten();
                    reposition_entries(&mut map, scroll_el.as_ref());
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
    entries: &mut HashMap<NodeId, FallbackEntry>,
    scroll_target: Option<&web_sys::Element>,
) {
    let Some(win) = (!entries.is_empty()).then(web_sys::window).flatten() else {
        return;
    };
    let active: Vec<_> = entries
        .iter()
        .filter_map(|(&id, entry)| {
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
            Some((id, entry, anchor_el.clone(), html_el, scroll_pos))
        })
        .collect();
    if active.is_empty() {
        return;
    }

    // Phase 0: disable CSS `position-area` and clear `AUTO_SIZE` bounds. Preserve `left`/`top` for
    // non-`AUTO_SIZE` anchored nodes (both `Inset` and adjacent placements) so CSS `transition: inset`
    // glides smoothly from the previous coordinates instead of snapping `auto -> <length>`.
    for (_, entry, _, html_el, _) in &active {
        let style = html_el.style();
        let _ = style.set_property("position-area", "none");
        let _ = style.set_property("margin", "0");
        if entry.opts.auto_size {
            for prop in ["left", "top", "min-width", "max-width", "max-height"] {
                let _ = style.remove_property(prop);
            }
        }
    }

    // Phase 1: read-all viewport, rects, and `offsetParent` padding-box origins (zero DOM writes).
    let vp_w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let vp_h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let viewport = OverlayViewport::new(vp_w, vp_h);
    let mut updates = Vec::with_capacity(active.len());
    for &(id, entry, ref anchor_el, ref html_el, scroll_pos) in &active {
        let ar = anchor_el.get_bounding_client_rect();
        let or = entry.el.get_bounding_client_rect();
        let (op_rect_left, op_rect_top, op_client_left, op_client_top, op_scroll_left, op_scroll_top) =
            if !entry.is_fixed
                && let Some(op) = html_el.offset_parent()
            {
                let opr = op.get_bounding_client_rect();
                (
                    opr.left() as f32,
                    opr.top() as f32,
                    op.client_left() as f32,
                    op.client_top() as f32,
                    op.scroll_left() as f32,
                    op.scroll_top() as f32,
                )
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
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
        let anchor = Rect::new(ar.left() as f32, ar.top() as f32, anchor_w, anchor_h);
        let own = [entry.size_match.matches_width().then_some(eff_w), entry.size_match.matches_height().then_some(eff_h)];
        let unmoved = fallback_kind_attr_value(AnchorFallbackKind::None);
        let ((x, y), [width, height], max_w, max_h, fb_attr, side_attr) = match entry.place {
            Place::Over => ((anchor.x, anchor.y), own, None, None, unmoved, None),
            Place::OnSurface(of) => {
                let (at, size) = place_on_surface(anchor, Size::new(eff_w, eff_h), of);
                (at, size, None, None, unmoved, None)
            }
            Place::Beside => {
                let pos = compute_overlay_position(anchor, Size::new(eff_w, eff_h), viewport, &entry.opts);
                let max_h = clamp_overlay_max_height(pos.max_height, entry.author_max_height, vp_h);
                (
                    (pos.x, pos.y),
                    own,
                    pos.max_width,
                    max_h,
                    fallback_kind_attr_value(pos.fallback.kind),
                    pos.fallback.side.map(side_css_keyword),
                )
            }
        };
        let min_w = (entry.opts.auto_size && anchor_w > 0.0)
            .then(|| max_w.map_or(anchor_w, |mw| anchor_w.min(mw)));
        let (left, top) = crate::overlay_anchor::offset_parent_local_pos(
            x,
            y,
            op_rect_left,
            op_rect_top,
            op_client_left,
            op_client_top,
            op_scroll_left,
            op_scroll_top,
        );
        let cache = FallbackInlineCache {
            is_fixed: entry.is_fixed,
            left,
            top,
            width,
            height,
            min_width: min_w,
            max_width: max_w,
            max_height: max_h,
        };
        updates.push((id, html_el.clone(), cache, fb_attr, side_attr, scroll_pos));
    }

    // Phase 2: write-all inline positioning styles and fallback attributes in one batch.
    // On scroll-only updates, suppress CSS transitions while applying the new coordinates and
    // flush layout once before restoring transitions so anchors track scroll without rubber-banding.
    let suppress_transition = scroll_target.is_some();
    let mut buf = String::with_capacity(16);
    for (id, html_el, cache, fb_attr, side_attr, _) in &updates {
        let style = html_el.style();
        if suppress_transition {
            let _ = style.set_property_with_priority("transition", "none", "important");
        }
        apply_fallback_inline_cache(&style, cache, &mut buf);
        let _ = html_el.set_attribute("data-nv-anchor-fallback", fb_attr);
        if let Some(side) = side_attr {
            let _ = html_el.set_attribute("data-nv-anchor-side", side);
        } else {
            let _ = html_el.remove_attribute("data-nv-anchor-side");
        }
        if let Some(entry) = entries.get_mut(id) {
            entry.last_written = Some(*cache);
        }
    }
    if suppress_transition {
        for (_, html_el, _, _, _, _) in &updates {
            let _ = html_el.get_bounding_client_rect();
        }
        for (_, html_el, _, _, _, _) in &updates {
            let _ = html_el.style().remove_property("transition");
        }
    }

    // Phase 3: restore snapshotted `AUTO_SIZE` scroll offsets after all style writes complete.
    for (_, html_el, _, _, _, (st, sl)) in updates {
        if st != 0 {
            html_el.set_scroll_top(st);
        }
        if sl != 0 {
            html_el.set_scroll_left(sl);
        }
    }
}
