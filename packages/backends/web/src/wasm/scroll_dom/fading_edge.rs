//! Live `wasm32` fading-edge runtime manager:
//! - **Non-`scroll()` timeline fallback (Firefox stable / Safari < 26)**: gated on
//!   `!web_caps().has(WebCap::ScrollTimeline)` (zero cost on Chrome/Edge/Safari 26+), driving
//!   `--nv-ft`/`--nv-fb`/`--nv-fl`/`--nv-fr` on mount, `scroll`, `ResizeObserver`, ancestor RTL
//!   flips, child content mutations (`post_commit_refresh`), and viewport breakpoint resizes.
//! - **Dynamic overlay-scrollbar exemption (macOS/iOS `Scrollbars::Auto`)**: keeps
//!   `--nv-sb-inline`/`--nv-sb-block` at `0px` when idle (zero unfaded notch cutting across
//!   content), activating `12px` only while scrolling or hovering near the scrollbar edge and
//!   clearing back to `0px` after an 800 ms idle timeout matching OS overlay scrollbar fade-out.
//! - **Zero hot-path `getComputedStyle`**: caches `is_rtl` (from `NodeStore::is_node_rtl`) and
//!   `effective_fade_px`, and restores active inline vars via `reapply_cached_inline` whenever
//!   `element.rs` rewrites the `style` attribute.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::table::effect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Scroll, is_node_rtl};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::WebBackend;
use crate::caps::WebCap;
use crate::css::paint::fading_edge::{
    NodeFadingEdgePlan, compute_fading_edge_alphas, pointer_near_scrollbar_edge,
};
use crate::events::DomListenerGuard;

use super::{computed_style, read_scroll_xy_f64};

const OVERLAY_SB_IDLE_MS: i32 = 800;
const OVERLAY_SB_ACTIVE_PX: &str = crate::css::overlay_scrollbar_exemption_css(0);

/// Cached per-document overlay-scrollbar probe state.
pub(crate) struct ScrollbarProbeCache {
    doc: web_sys::Document,
    vw: f32,
    vh: f32,
    scale: f32,
    coarse: bool,
    mql: Option<web_sys::MediaQueryList>,
    is_overlay: bool,
    host_custom_sb: bool,
}

impl WebBackend {
    /// Per-document probe detecting overlay scrollbars (`offsetWidth - clientWidth == 0`) once
    /// per `(Document, viewport, scale, coarse_pointer)` state. Sets `data-nv-overlay-scrollbars`
    /// on `:root` without imposing an idle `--nv-sb-inline`/`--nv-sb-block` notch on `Scrollbars::Auto`.
    fn probe_overlay_scrollbars(&mut self, el: &web_sys::Element) -> (bool, bool) {
        let Some(doc) = self.doc.clone().or_else(|| el.owner_document()) else {
            return (false, false);
        };
        let (vw, vh, scale) = (self.viewport.width, self.viewport.height, self.viewport.scale_factor);
        let mut cached_mql: Option<web_sys::MediaQueryList> = None;
        if let Some(ref prev) = self.scrollbar_vars_init
            && prev.doc == doc
        {
            let coarse = prev.mql.as_ref().is_some_and(|mql| mql.matches());
            if (prev.vw - vw).abs() <= 0.5
                && (prev.vh - vh).abs() <= 0.5
                && (prev.scale - scale).abs() <= 1e-3
                && prev.coarse == coarse
            {
                return (prev.is_overlay, prev.host_custom_sb);
            }
            cached_mql = prev.mql.clone();
        }
        let mql = cached_mql.or_else(|| {
            doc.default_view().and_then(|w| w.match_media("(pointer: coarse)").ok().flatten())
        });
        let coarse = mql.as_ref().is_some_and(|q| q.matches());
        let Some(root_el) = doc.document_element() else { return (false, false); };
        let Some(body) = doc.body() else { return (false, false); };
        let Ok(probe) = doc.create_element("div") else { return (false, false); };
        let _ = probe.set_attribute(
            "style",
            "position:fixed;top:-999px;left:-999px;width:100px;height:100px;overflow:scroll;scrollbar-width:thin;visibility:hidden;pointer-events:none",
        );
        if body.append_child(&probe).is_err() { return (false, false); }
        let classic_px = probe
            .dyn_ref::<web_sys::HtmlElement>()
            .map_or(0, |h| h.offset_width().saturating_sub(probe.client_width()));
        let _ = body.remove_child(&probe);
        let is_overlay = classic_px <= 0;
        if is_overlay {
            let _ = root_el.set_attribute("data-nv-overlay-scrollbars", "true");
        } else {
            let _ = root_el.remove_attribute("data-nv-overlay-scrollbars");
        }
        let host_custom_sb = root_el.get_attribute("data-nv-sb-custom").is_some();
        self.scrollbar_vars_init = Some(ScrollbarProbeCache {
            doc, vw, vh, scale, coarse, mql, is_overlay, host_custom_sb,
        });
        (is_overlay, host_custom_sb)
    }

    pub(crate) fn sync_fading_edge_node(&mut self, store: &NodeStore, id: NodeId, el: &web_sys::Element) {
        let plan = crate::css::paint::fading_edge::node_fading_edge_plan(store, id);
        if !plan.any_fade() {
            self.fading_edges.remove(id);
            return;
        }
        let (is_overlay, host_custom_sb) = if plan.always_scrollbars || plan.auto_scrollbars {
            self.probe_overlay_scrollbars(el)
        } else {
            (false, false)
        };
        let is_rtl = is_node_rtl(store, id);
        let base_fade_px = nativeview_tables::usage::scroll_used()
            .then(|| store.try_row::<Scroll>(id).map(|s| s.fading_edge_length()))
            .flatten()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.0);
        self.fading_edges
            .sync_node(id, el, plan, is_rtl, base_fade_px, is_overlay, host_custom_sb);
    }
}

struct EntryState {
    el: web_sys::Element,
    fex: bool,
    fey: bool,
    is_rtl: bool,
    base_fade_px: f32,
    has_conditional_fade: bool,
    effective_fade_px: f32,
    needs_js_timeline: bool,
    needs_overlay_sb: bool,
    idle_timer: Option<i32>,
    sb_inline_active: bool,
    sb_block_active: bool,
    cached_ft_fb: Option<(f32, f32)>,
    cached_fl_fr: Option<(f32, f32)>,
}

impl EntryState {
    fn cancel_timer(&mut self) {
        if let Some(handle) = self.idle_timer.take()
            && let Some(win) = web_sys::window()
        {
            win.clear_timeout_with_handle(handle);
        }
    }

    fn clear_overlay_sb_vars(&mut self) {
        self.cancel_timer();
        if (self.sb_inline_active || self.sb_block_active)
            && let Some(style) = crate::events::wasm_helpers::inline_style(&self.el)
        {
            if self.sb_inline_active {
                let _ = style.remove_property("--nv-sb-inline");
            }
            if self.sb_block_active {
                let _ = style.remove_property("--nv-sb-block");
            }
        }
        self.sb_inline_active = false;
        self.sb_block_active = false;
    }

    fn clear_js_timeline_vars(&mut self) {
        self.cached_ft_fb = None;
        self.cached_fl_fr = None;
        if let Some(style) = crate::events::wasm_helpers::inline_style(&self.el) {
            for prop in ["--nv-ft", "--nv-fb", "--nv-fl", "--nv-fr"] {
                let _ = style.remove_property(prop);
            }
        }
    }

    fn refresh_effective_fade_px(&mut self) {
        self.effective_fade_px = if self.has_conditional_fade {
            computed_style(&self.el).map_or(self.base_fade_px, |cs| parse_computed_fe_px(&cs))
        } else {
            self.base_fade_px
        };
    }

    fn update_js_alphas(&mut self) {
        if !self.needs_js_timeline || !self.el.is_connected() {
            return;
        }
        let Some(inline) = crate::events::wasm_helpers::inline_style(&self.el) else { return };
        let (scroll_x, scroll_y) = read_scroll_xy_f64(&self.el);
        if self.fey {
            let next = compute_fading_edge_alphas(
                scroll_y as f32,
                self.el.scroll_height() as f32,
                self.el.client_height() as f32,
                self.effective_fade_px,
                false,
            );
            if self.cached_ft_fb != Some(next) {
                write_alpha_prop(&inline, "--nv-ft", next.0);
                write_alpha_prop(&inline, "--nv-fb", next.1);
                self.cached_ft_fb = Some(next);
            }
        }
        if self.fex {
            let next = compute_fading_edge_alphas(
                scroll_x as f32,
                self.el.scroll_width() as f32,
                self.el.client_width() as f32,
                self.effective_fade_px,
                self.is_rtl,
            );
            if self.cached_fl_fr != Some(next) {
                write_alpha_prop(&inline, "--nv-fl", next.0);
                write_alpha_prop(&inline, "--nv-fr", next.1);
                self.cached_fl_fr = Some(next);
            }
        }
    }

    fn reapply_inline(&self, el: &web_sys::Element) {
        if !self.el.is_same_node(Some(el)) {
            return;
        }
        let Some(style) = crate::events::wasm_helpers::inline_style(el) else { return };
        if self.sb_inline_active {
            let _ = style.set_property("--nv-sb-inline", OVERLAY_SB_ACTIVE_PX);
        }
        if self.sb_block_active {
            let _ = style.set_property("--nv-sb-block", OVERLAY_SB_ACTIVE_PX);
        }
        if self.needs_js_timeline {
            if let Some((ft, fb)) = self.cached_ft_fb {
                write_alpha_prop(&style, "--nv-ft", ft);
                write_alpha_prop(&style, "--nv-fb", fb);
            }
            if let Some((fl, fr)) = self.cached_fl_fr {
                write_alpha_prop(&style, "--nv-fl", fl);
                write_alpha_prop(&style, "--nv-fr", fr);
            }
        }
    }

    fn activate_overlay_sb(&mut self, inline_v: bool, block_h: bool, timer_cb: &Closure<dyn Fn()>) {
        if !inline_v && !block_h {
            return;
        }
        if let Some(style) = crate::events::wasm_helpers::inline_style(&self.el) {
            if inline_v && !self.sb_inline_active {
                let _ = style.set_property("--nv-sb-inline", OVERLAY_SB_ACTIVE_PX);
                self.sb_inline_active = true;
            }
            if block_h && !self.sb_block_active {
                let _ = style.set_property("--nv-sb-block", OVERLAY_SB_ACTIVE_PX);
                self.sb_block_active = true;
            }
        }
        self.cancel_timer();
        if let Some(win) = web_sys::window()
            && let Ok(handle) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                timer_cb.as_ref().unchecked_ref(),
                OVERLAY_SB_IDLE_MS,
            )
        {
            self.idle_timer = Some(handle);
        }
    }
}

struct FadingEdgeEntry {
    state: Rc<RefCell<EntryState>>,
    _scroll_guard: Option<DomListenerGuard>,
    _move_guard: Option<DomListenerGuard>,
    _clear_timer_cb: Option<Rc<Closure<dyn Fn()>>>,
}

impl Drop for FadingEdgeEntry {
    fn drop(&mut self) {
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.clear_overlay_sb_vars();
            if st.needs_js_timeline {
                st.clear_js_timeline_vars();
            }
        }
    }
}

struct SharedResizeState {
    elements: HashMap<NodeId, Rc<RefCell<EntryState>>>,
    element_to_id: Option<js_sys::WeakMap>,
}

impl Default for SharedResizeState {
    fn default() -> Self {
        Self {
            elements: HashMap::default(),
            element_to_id: None,
        }
    }
}

struct ActiveTimelineObserver {
    observer: web_sys::ResizeObserver,
    _cb: Closure<dyn Fn(js_sys::Array)>,
    _win_resize: Option<DomListenerGuard>,
}

impl Drop for ActiveTimelineObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// Sparse manager for non-`scroll()` timeline fallbacks and dynamic overlay-scrollbar exemptions.
#[derive(Default)]
pub(crate) struct FadingEdgeManager {
    entries: HashMap<NodeId, FadingEdgeEntry>,
    resize_shared: Rc<RefCell<SharedResizeState>>,
    resize_observer: Option<ActiveTimelineObserver>,
}

impl Drop for FadingEdgeManager {
    fn drop(&mut self) {
        self.clear();
    }
}

impl FadingEdgeManager {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        if let Ok(mut shared) = self.resize_shared.try_borrow_mut() {
            shared.elements.clear();
            shared.element_to_id = None;
        }
        self.resize_observer = None;
    }

    pub(crate) fn remove(&mut self, id: NodeId) {
        if let Some(entry) = self.entries.remove(&id)
            && let Ok(st) = entry.state.try_borrow()
        {
            self.unobserve_resize(id, &st.el);
        }
    }

    /// Re-applies active inline `--nv-sb-*` and cached JS-fallback `--nv-f*` variables after
    /// `element.rs` rewrites the element's `style` attribute.
    #[inline]
    pub(crate) fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        if let Some(entry) = self.entries.get(&id)
            && let Ok(st) = entry.state.try_borrow()
        {
            st.reapply_inline(el);
        }
    }

    /// Refreshes cached ancestor RTL polarity and (when JS fallback is active) child-content
    /// scroll bounds after a DOM commit. O(1) no-op when no fading-edge entries are tracked.
    pub(crate) fn post_commit_refresh(&mut self, store: &NodeStore, changes: &ChangeSet) {
        if self.entries.is_empty() {
            return;
        }
        let tree_or_layout_changed = !changes.created.is_empty()
            || !changes.removed.is_empty()
            || !changes.children.is_empty()
            || changes
                .effects
                .iter()
                .any(|&fx| (fx & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0);
        for (&id, entry) in &self.entries {
            if !store.is_live(id) {
                continue;
            }
            let Ok(mut st) = entry.state.try_borrow_mut() else { continue };
            let next_rtl = is_node_rtl(store, id);
            let rtl_changed = st.is_rtl != next_rtl;
            st.is_rtl = next_rtl;
            if st.needs_js_timeline && (rtl_changed || tree_or_layout_changed) {
                if st.has_conditional_fade && tree_or_layout_changed {
                    st.refresh_effective_fade_px();
                }
                st.update_js_alphas();
            }
        }
    }

    /// Synchronizes fading-edge runtime state for `id`. Performs zero allocations and attaches
    /// zero listeners when the browser supports `animation-timeline: scroll()` and does not need
    /// dynamic `Scrollbars::Auto` overlay-scrollbar exemption.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_node(
        &mut self,
        id: NodeId,
        el: &web_sys::Element,
        plan: NodeFadingEdgePlan,
        is_rtl: bool,
        base_fade_px: f32,
        is_overlay_host: bool,
        host_custom_sb: bool,
    ) {
        if !plan.any_fade() {
            self.remove(id);
            return;
        }
        let needs_js_timeline = !crate::web_caps().has(WebCap::ScrollTimeline);
        let needs_overlay_sb = is_overlay_host && plan.auto_scrollbars && !host_custom_sb;
        if !needs_js_timeline && !needs_overlay_sb {
            self.remove(id);
            return;
        }

        let reuse = self.entries.get(&id).is_some_and(|e| {
            e.state.try_borrow().is_ok_and(|st| {
                st.el.is_same_node(Some(el))
                    && st.needs_js_timeline == needs_js_timeline
                    && st.needs_overlay_sb == needs_overlay_sb
            })
        });
        if reuse {
            if let Some(entry) = self.entries.get(&id)
                && let Ok(mut st) = entry.state.try_borrow_mut()
            {
                st.fex = plan.fex;
                st.fey = plan.fey;
                st.is_rtl = is_rtl;
                st.base_fade_px = base_fade_px;
                st.has_conditional_fade = plan.has_fade_rule;
                if needs_js_timeline {
                    st.refresh_effective_fade_px();
                    st.update_js_alphas();
                }
            }
            return;
        }

        self.remove(id);
        let state = Rc::new(RefCell::new(EntryState {
            el: el.clone(),
            fex: plan.fex,
            fey: plan.fey,
            is_rtl,
            base_fade_px,
            has_conditional_fade: plan.has_fade_rule,
            effective_fade_px: base_fade_px,
            needs_js_timeline,
            needs_overlay_sb,
            idle_timer: None,
            sb_inline_active: false,
            sb_block_active: false,
            cached_ft_fb: None,
            cached_fl_fr: None,
        }));

        let clear_timer_cb = needs_overlay_sb.then(|| {
            let st_rc = Rc::clone(&state);
            Rc::new(Closure::<dyn Fn()>::new(move || {
                if let Ok(mut st) = st_rc.try_borrow_mut() {
                    st.clear_overlay_sb_vars();
                }
            }))
        });

        let scroll_guard = {
            let st_rc = Rc::clone(&state);
            let timer_opt = clear_timer_cb.clone();
            let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |_ev: web_sys::Event| {
                let Ok(mut st) = st_rc.try_borrow_mut() else { return };
                if st.needs_js_timeline {
                    st.update_js_alphas();
                }
                if st.needs_overlay_sb
                    && let Some(ref tcb) = timer_opt
                {
                    let ov_y = st.fey && st.el.scroll_height() > st.el.client_height();
                    let ov_x = st.fex && st.el.scroll_width() > st.el.client_width();
                    st.activate_overlay_sb(ov_y, ov_x, tcb);
                }
            });
            Some(DomListenerGuard::attach_with(
                el.clone().into(),
                "scroll",
                false,
                true,
                cb,
            ))
        };

        let move_guard = clear_timer_cb.as_ref().map(|tcb| {
            let st_rc = Rc::clone(&state);
            let tcb = Rc::clone(tcb);
            let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
                let Ok(pe) = ev.dyn_into::<web_sys::PointerEvent>() else { return };
                let Ok(mut st) = st_rc.try_borrow_mut() else { return };
                let ov_y = st.fey && st.el.scroll_height() > st.el.client_height();
                let ov_x = st.fex && st.el.scroll_width() > st.el.client_width();
                if !ov_y && !ov_x {
                    return;
                }
                let rect = st.el.get_bounding_client_rect();
                let local_x = pe.client_x() as f32 - rect.left() as f32 - st.el.client_left() as f32;
                let local_y = pe.client_y() as f32 - rect.top() as f32 - st.el.client_top() as f32;
                let (near_v, near_h) = pointer_near_scrollbar_edge(
                    local_x,
                    local_y,
                    st.el.client_width() as f32,
                    st.el.client_height() as f32,
                    ov_y,
                    ov_x,
                    st.is_rtl,
                );
                st.activate_overlay_sb(near_v, near_h, &tcb);
            });
            DomListenerGuard::attach_with(el.clone().into(), "pointermove", false, true, cb)
        });

        if needs_js_timeline {
            if let Ok(mut st) = state.try_borrow_mut() {
                st.refresh_effective_fade_px();
                st.update_js_alphas();
            }
            self.observe_resize(id, el, Rc::clone(&state));
        }

        self.entries.insert(
            id,
            FadingEdgeEntry {
                state,
                _scroll_guard: scroll_guard,
                _move_guard: move_guard,
                _clear_timer_cb: clear_timer_cb,
            },
        );
    }

    fn observe_resize(&mut self, id: NodeId, el: &web_sys::Element, state: Rc<RefCell<EntryState>>) {
        if self.resize_observer.is_none() {
            let shared = Rc::clone(&self.resize_shared);
            let cb = Closure::<dyn Fn(js_sys::Array)>::new(move |entries: js_sys::Array| {
                let len = entries.length();
                if len == 0 {
                    return;
                }
                let Ok(guard) = shared.try_borrow() else { return };
                let Some(id_map) = guard.element_to_id.as_ref() else { return };
                for i in 0..len {
                    let Ok(obs) = entries.get(i).dyn_into::<web_sys::ResizeObserverEntry>() else {
                        continue;
                    };
                    let target = obs.target();
                    if !target.is_connected() {
                        continue;
                    }
                    let Some(nid) = id_map
                        .get(target.as_ref())
                        .as_f64()
                        .and_then(|r| NodeId::from_raw(r as u32))
                    else {
                        continue;
                    };
                    if let Some(st_rc) = guard.elements.get(&nid)
                        && let Ok(mut st) = st_rc.try_borrow_mut()
                        && st.needs_js_timeline
                    {
                        if st.has_conditional_fade {
                            st.refresh_effective_fade_px();
                        }
                        st.update_js_alphas();
                    }
                }
            });
            if let Ok(observer) = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
                if let Ok(mut guard) = self.resize_shared.try_borrow_mut()
                    && guard.element_to_id.is_none()
                {
                    guard.element_to_id = Some(js_sys::WeakMap::new());
                }
                let win_resize = web_sys::window().map(|win| {
                    let shared_w = Rc::clone(&self.resize_shared);
                    let wcb = Closure::<dyn Fn(web_sys::Event)>::new(move |_ev: web_sys::Event| {
                        let Ok(guard) = shared_w.try_borrow() else { return };
                        for st_rc in guard.elements.values() {
                            if let Ok(mut st) = st_rc.try_borrow_mut()
                                && st.needs_js_timeline
                            {
                                if st.has_conditional_fade {
                                    st.refresh_effective_fade_px();
                                }
                                st.update_js_alphas();
                            }
                        }
                    });
                    DomListenerGuard::attach_with(win.into(), "resize", false, true, wcb)
                });
                self.resize_observer = Some(ActiveTimelineObserver {
                    observer,
                    _cb: cb,
                    _win_resize: win_resize,
                });
            }
        }
        if let Some(active) = self.resize_observer.as_ref()
            && let Ok(mut guard) = self.resize_shared.try_borrow_mut()
        {
            if let Some(map) = guard.element_to_id.as_ref() {
                let _ = map.set(el.as_ref(), &JsValue::from_f64(id.raw() as f64));
            }
            guard.elements.insert(id, state);
            active.observer.observe(el);
        }
    }

    fn unobserve_resize(&mut self, id: NodeId, el: &web_sys::Element) {
        let empty = if let Ok(mut guard) = self.resize_shared.try_borrow_mut() {
            guard.elements.remove(&id);
            if let Some(map) = guard.element_to_id.as_ref() {
                let _ = map.delete(el.as_ref());
            }
            if let Some(active) = self.resize_observer.as_ref() {
                active.observer.unobserve(el);
            }
            guard.elements.is_empty()
        } else {
            false
        };
        if empty {
            self.resize_observer = None;
            if let Ok(mut guard) = self.resize_shared.try_borrow_mut() {
                guard.element_to_id = None;
            }
        }
    }
}

fn parse_computed_fe_px(style: &web_sys::CssStyleDeclaration) -> f32 {
    let raw = style.get_property_value("--nv-fe").unwrap_or_default();
    let trimmed = raw.trim().strip_suffix("px").unwrap_or(raw.trim());
    trimmed.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0)
}

fn write_alpha_prop(style: &web_sys::CssStyleDeclaration, prop: &str, alpha: f32) {
    let mut buf = String::with_capacity(8);
    crate::css::write_compact_num(alpha, &mut buf);
    let _ = style.set_property(prop, &buf);
}
