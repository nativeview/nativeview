//! Live `wasm32` anchor positioning fallback (`OverlayAnchorFallbackManager`) for browsers
//! without native CSS Anchor Positioning or CSS `@container anchored(fallback: ...)` queries,
//! plus `OverlayFlags::AUTO_SIZE` and `anchor-fill` size matching.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_layout::overlay::{
    PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorFlags, AnchorSizeMatch, Layout, Overlay, OverlayFlags,
    OverlayPlacement, Responsive, Side,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::css::write_px;
use crate::events::DomListenerGuard;
use crate::overlay_anchor::{
    FALLBACK_STYLE_PROPS, clamp_overlay_max_height, needs_js_anchor_fallback,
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
    scoped_id: String,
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
    dirty: bool,
    listeners: Option<[DomListenerGuard; 2]>,
}

impl Default for OverlayAnchorFallbackManager {
    fn default() -> Self {
        Self {
            supports_css_anchor: nv_supports_css_anchor(),
            supports_css_anchored_queries: nv_supports_css_anchored_queries(),
            entries: Rc::new(RefCell::new(HashMap::default())),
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
        id_scope: Option<&str>,
    ) -> bool {
        let entry = if let Some(ov) = store.try_row::<Overlay>(id) {
            let opts = ov.options();
            let anchor_id = ov.anchor_id();
            let need_fb = needs_js_anchor_fallback(
                self.supports_css_anchor,
                !anchor_id.is_empty(),
                opts,
            ) || (!anchor_id.is_empty()
                && opts.contains(OverlayFlags::OPEN)
                && opts.contains(OverlayFlags::FLIP)
                && !self.supports_css_anchored_queries);
            if !need_fb {
                return self.remove(id);
            }
            FallbackEntry {
                el: el.clone(),
                anchor_name: anchor_id.to_owned(),
                scoped_id: crate::document_host::scope::scope_dom_id(id_scope, anchor_id)
                    .to_string(),
                opts: PositionOptions {
                    placement: ov.placement(),
                    offset: ov.offset_px(),
                    viewport_padding: ov.viewport_padding_px(),
                    flip: opts.contains(OverlayFlags::FLIP),
                    shift: opts.contains(OverlayFlags::SHIFT),
                    auto_size: opts.contains(OverlayFlags::AUTO_SIZE),
                    fallback_placements: Vec::new(),
                },
                size_match: ov.size_match(),
                inset_over: false,
                author_max_height: store
                    .try_row::<Layout>(id)
                    .map_or(Length::AUTO, |l| l.max_height()),
            }
        } else if let Some(r) = store.try_row::<Responsive>(id)
            && r.has_anchor_target()
        {
            let flags = r.anchor_flags();
            let need_fb = !self.supports_css_anchor
                || (flags.contains(AnchorFlags::FLIP) && !self.supports_css_anchored_queries);
            if !need_fb {
                return self.remove(id);
            }
            let target = r.anchor_target();
            FallbackEntry {
                el: el.clone(),
                anchor_name: target.to_owned(),
                scoped_id: crate::document_host::scope::scope_dom_id(id_scope, target).to_string(),
                opts: PositionOptions {
                    placement: r
                        .anchor_placement()
                        .to_overlay_placement()
                        .unwrap_or(OverlayPlacement::Bottom),
                    offset: r.anchor_offset_px(),
                    viewport_padding: 0.0,
                    flip: flags.contains(AnchorFlags::FLIP),
                    shift: flags.contains(AnchorFlags::SHIFT),
                    auto_size: false,
                    fallback_placements: Vec::new(),
                },
                size_match: r.anchor_size_match(),
                inset_over: r.anchor_placement().to_overlay_placement().is_none(),
                author_max_height: Length::AUTO,
            }
        } else {
            return self.remove(id);
        };
        self.entries.borrow_mut().insert(id, entry);
        self.dirty = true;
        self.ensure_listeners();
        true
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

/// Resolves the anchor inside `overlay`'s enclosing `[data-nv-anchor-scope]` chain (matching
/// `data-nv-anchor-name`), falling back to surface-scoped `id` within the mount root.
fn scoped_anchor(
    overlay: &web_sys::Element,
    anchor_name: &str,
    scoped_id: &str,
) -> Option<web_sys::Element> {
    let root = overlay
        .closest(crate::document_host::MOUNT_ROOT_SELECTOR)
        .ok()??;
    let mut scope = overlay.parent_element();
    while let Some(cur) = scope {
        let is_boundary = cur.has_attribute("data-nv-anchor-scope") || cur.is_same_node(Some(&root));
        if is_boundary && let Ok(list) = cur.query_selector_all("[data-nv-anchor-name]") {
            for i in 0..list.length() {
                if let Some(cand) = list
                    .item(i)
                    .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                    && !cand.is_same_node(Some(overlay))
                    && cand.get_attribute("data-nv-anchor-name").as_deref() == Some(anchor_name)
                {
                    let cand_scope = cand
                        .parent_element()
                        .and_then(|p| p.closest("[data-nv-anchor-scope]").ok().flatten());
                    let owned = cand_scope.as_ref().map_or(cur.is_same_node(Some(&root)), |cs| {
                        cs.is_same_node(Some(&cur))
                    });
                    if owned {
                        return Some(cand);
                    }
                }
            }
        }
        if cur.is_same_node(Some(&root)) {
            break;
        }
        scope = cur.parent_element();
    }
    crate::events::find_owned_by_id(&root, scoped_id)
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
            let anchor_el = entry
                .el
                .is_connected()
                .then(|| scoped_anchor(&entry.el, &entry.anchor_name, &entry.scoped_id))??;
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
            Some((entry, anchor_el, html_el, scroll_pos))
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
        for prop in ["left", "top"] {
            let _ = style.remove_property(prop);
        }
        if entry.opts.auto_size {
            for prop in ["min-width", "max-width", "max-height"] {
                let _ = style.remove_property(prop);
            }
        }
    }

    // Phase 1: read-all viewport and rects (zero DOM writes).
    let vp_w = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let vp_h = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let viewport = OverlayViewport::new(vp_w, vp_h);
    let mut updates = Vec::with_capacity(active.len());
    for &(entry, ref anchor_el, ref html_el, scroll_pos) in &active {
        let ar = anchor_el.get_bounding_client_rect();
        let or = entry.el.get_bounding_client_rect();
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
                AnchorFallbackKind::None.attr_value(),
                Side::Bottom.css_keyword(),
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
                pos.fallback.kind.attr_value(),
                pos.fallback.side.css_keyword(),
            )
        };
        let min_w = (entry.opts.auto_size && anchor_w > 0.0)
            .then(|| max_w.map_or(anchor_w, |mw| anchor_w.min(mw)));
        let match_w = entry.size_match.matches_width().then_some(eff_w);
        let match_h = entry.size_match.matches_height().then_some(eff_h);
        updates.push((
            html_el.clone(),
            x,
            y,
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
    for (html_el, x, y, match_w, match_h, min_w, max_w, max_h, fb_attr, side_attr, _) in &updates {
        let style = html_el.style();
        let _ = style.set_property("position", "fixed");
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
        let _ = html_el.set_attribute("data-nv-anchor-side", side_attr);
    }

    // Phase 3: restore snapshotted `AUTO_SIZE` scroll offsets after all style writes complete.
    for (html_el, _, _, _, _, _, _, _, _, _, (st, sl)) in updates {
        if st != 0 {
            html_el.set_scroll_top(st);
        }
        if sl != 0 {
            html_el.set_scroll_left(sl);
        }
    }
}
