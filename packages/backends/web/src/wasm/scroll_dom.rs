//! `wasm32` 120 Hz compositor-only CSSOM fast lane (`apply_compositor_properties_live`),
//! exact controlled scroll sync (`sync_requested_scroll`), and thin browser DOM adapter for
//! cross-browser `maintainVisibleContentPosition` scroll anchor compensation.

use nativeview_abi::hash::HashMap;
use nativeview_abi::table::effect;
use nativeview_abi::ScrollEvent;
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    AxisAnchorTarget, MaintainAnchorParams, NoResponsivePatches, ScrollAnchorBox, StyleCascade,
    axis_anchor_is_partial, compute_axis_anchor_target, store_find_maintain_anchor,
    store_maintain_container_affected, store_resolve_maintain_list_parent,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    Display, Isolation, OverflowAnchor, Position, Scroll, Transform, Visual, is_translucent_opacity,
};
use wasm_bindgen::{JsCast, JsValue};

use super::dom::check_visibility;
use super::hooks::MaintainScrollHook;
use crate::WebBackend;

const WEB_ANCHOR_AXIS_X: u8 = 1 << 0;
const WEB_ANCHOR_AXIS_Y: u8 = 1 << 1;
const WEB_ANCHOR_PARTIAL_X: u8 = 1 << 2;
const WEB_ANCHOR_PARTIAL_Y: u8 = 1 << 3;
const WEB_ANCHOR_RTL_X: u8 = 1 << 4;

/// Pre-mutation DOM scroll anchor snapshot for `maintainVisibleContentPosition` (`Copy`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct WebCapturedScrollAnchor {
    container: NodeId,
    anchor: NodeId,
    pre_visual_x: f64,
    pre_visual_y: f64,
    prev_scroll_x: f64,
    prev_scroll_y: f64,
    autoscroll_threshold: f32,
    flags: u8,
}

#[inline]
pub(crate) fn read_scroll_f64(
    el: &web_sys::Element,
    prop: &str,
    fallback: impl FnOnce() -> i32,
) -> f64 {
    js_sys::Reflect::get(el, &JsValue::from_str(prop))
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .unwrap_or_else(|| fallback() as f64)
}

#[inline]
pub(crate) fn read_scroll_xy_f64(el: &web_sys::Element) -> (f64, f64) {
    (
        read_scroll_f64(el, "scrollLeft", || el.scroll_left()),
        read_scroll_f64(el, "scrollTop", || el.scroll_top()),
    )
}

#[inline]
fn dom_rect_as_layout(el: &web_sys::Element) -> Option<LayoutRect> {
    let r = el.get_bounding_client_rect();
    let (x, y, w, h) = (r.left() as f32, r.top() as f32, r.width() as f32, r.height() as f32);
    (x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0)
        .then_some(LayoutRect { x, y, width: w, height: h })
}

pub(crate) fn computed_style(el: &web_sys::Element) -> Option<web_sys::CssStyleDeclaration> {
    el.owner_document()?.default_view()?.get_computed_style(el).ok()?
}

// Compare CSSOM keywords on the JS side, avoiding temporary Rust strings during traversal.
pub(crate) fn css_keyword(style: &web_sys::CssStyleDeclaration, property: &str) -> JsValue {
    js_sys::Reflect::get(style, &JsValue::from_str(property)).unwrap_or(JsValue::UNDEFINED)
}

fn dom_anchor_display(style: &web_sys::CssStyleDeclaration) -> Display {
    match css_keyword(style, "display") {
        value if value == "none" => Display::None,
        value if value == "contents" => Display::Contents,
        _ => Display::Block,
    }
}

fn dom_anchor_box(style: &web_sys::CssStyleDeclaration) -> ScrollAnchorBox {
    let overflow_clips = |axis| {
        let value = css_keyword(style, axis);
        value.is_string() && value != "" && value != "visible"
    };
    ScrollAnchorBox {
        display: dom_anchor_display(style),
        position: match css_keyword(style, "position") {
            value if value == "absolute" => Position::Absolute,
            value if value == "fixed" => Position::Fixed,
            value if value == "sticky" => Position::Sticky,
            _ => Position::Static,
        },
        clips_overflow: overflow_clips("overflowX") || overflow_clips("overflowY"),
    }
}

fn dom_uses_monotonic_flex(
    style: &web_sys::CssStyleDeclaration,
    ax: bool,
    ay: bool,
    rtl: bool,
) -> bool {
    let display = css_keyword(style, "display");
    ax != ay
        && (display == "flex" || display == "inline-flex")
        && css_keyword(style, "writingMode") == "horizontal-tb"
        && css_keyword(style, "flexWrap") == "nowrap"
        && css_keyword(style, "flexDirection") == if ax { "row" } else { "column" }
        && (!ax || css_keyword(style, "direction") == if rtl { "rtl" } else { "ltr" })
}

#[inline]
fn web_axis_target(post: f64, pre: f64, cur: f64, prev: f64, threshold: f32, rtl: bool) -> Option<f64> {
    let jump = post - pre;
    let content_delta = (cur - prev) + jump;
    match compute_axis_anchor_target(jump as f32, content_delta as f32, prev as f32, threshold, rtl) {
        Some(AxisAnchorTarget::SnapToStart) => Some(0.0),
        Some(AxisAnchorTarget::Delta(_)) => {
            let next = cur + jump;
            Some(if rtl { next.min(0.0) } else { next.max(0.0) })
        }
        None => None,
    }
}

/// Lazy state for `Scroll::maintain_visible_content_position` anchor capture and restoration.
#[derive(Default)]
pub(crate) struct MaintainScrollState {
    nodes: Vec<(NodeId, Option<NodeId>)>,
    captured: Vec<WebCapturedScrollAnchor>,
}

impl MaintainScrollHook for MaintainScrollState {
    fn clear(&mut self) {
        self.nodes.clear();
        self.captured.clear();
    }

    #[cfg(feature = "hydrate")]
    fn track_node(&mut self, node: NodeId) {
        if !self.nodes.iter().any(|&(n, _)| n == node) {
            self.nodes.push((node, None));
        }
    }

    fn sync_nodes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let remove = |list: &mut Vec<(NodeId, Option<NodeId>)>, id: NodeId| {
            if let Some(i) = list.iter().position(|&(n, _)| n == id) {
                list.swap_remove(i);
            }
        };
        if !self.nodes.is_empty() { for &id in &changes.removed { remove(&mut self.nodes, id); } }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached { remove(&mut self.nodes, id); }
            for &id in &tc.nodes {
                let on = store.is_live(id) && store.try_row::<Scroll>(id).is_some_and(|s| s.maintain_visible_content_position());
                match (on, self.nodes.iter().position(|&(n, _)| n == id)) {
                    (true, None) => self.nodes.push((id, None)),
                    (false, Some(i)) => { self.nodes.swap_remove(i); }
                    _ => {}
                }
            }
        }
    }

    fn capture_anchors(&mut self, store: &NodeStore, changes: &ChangeSet, pending_css: bool, live_elements: &HashMap<NodeId, web_sys::Element>) {
        self.captured.clear();
        if self.nodes.is_empty() { return; }
        let has_layout_change = pending_css || !changes.created.is_empty() || !changes.removed.is_empty() || !changes.children.is_empty()
            || changes.effects.iter().any(|&fx| (fx & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0);
        if !has_layout_change { return; }

        for i in 0..self.nodes.len() {
            let (container, hint) = self.nodes[i];
            if !store.is_live(container) || !store_maintain_container_affected(store, changes, container, pending_css) { continue; }
            let Some(sc) = store.try_row::<Scroll>(container).filter(|s| s.maintain_visible_content_position()) else { continue; };
            let (ax, ay) = sc.axes().allow();
            if !ax && !ay { continue; }
            let Some(el) = live_elements.get(&container).filter(|e| e.is_connected()) else { continue; };
            let Some(vp) = dom_rect_as_layout(el) else { continue; };
            let fallback = StyleCascade { responsive: &NoResponsivePatches, interaction: None, inert: None };
            let connected_el = |id| live_elements.get(&id).filter(|e| e.is_connected());
            let style_of = |id| {
                connected_el(id)
                    .and_then(computed_style)
                    .map_or_else(
                        || ScrollAnchorBox::from_cascade(&fallback, store, id),
                        |style| dom_anchor_box(&style),
                    )
            };
            let is_contents = |id| {
                let el = connected_el(id);
                el.and_then(check_visibility) != Some(true)
                    && el.and_then(computed_style).map_or_else(
                        || fallback.display(store, id) == Display::Contents,
                        |style| dom_anchor_display(&style) == Display::Contents,
                    )
            };
            let is_rtl = computed_style(el).map_or_else(
                || fallback.is_rtl(store, container),
                |style| css_keyword(&style, "direction") == "rtl",
            );
            let is_connected = |id| connected_el(id).is_some();
            let list_parent =
                store_resolve_maintain_list_parent(store, container, &style_of, is_connected);
            let monotonic_1d = connected_el(list_parent)
                .and_then(computed_style)
                .is_some_and(|style| dom_uses_monotonic_flex(&style, ax, ay, is_rtl));
            let Some((anchor, r)) = store_find_maintain_anchor(
                store,
                list_parent,
                MaintainAnchorParams {
                    viewport: vp,
                    allow_x: ax,
                    allow_y: ay,
                    is_rtl,
                    min_index: sc.maintain_min_index(),
                    hint,
                    monotonic_1d,
                },
                &style_of,
                is_contents,
                is_connected,
                |id| connected_el(id).and_then(dom_rect_as_layout),
            ) else {
                continue;
            };
            self.nodes[i].1 = Some(anchor);
            let px = ax && axis_anchor_is_partial(r.x, r.x + r.width, vp.x, vp.x + vp.width, is_rtl);
            let py = ay && axis_anchor_is_partial(r.y, r.y + r.height, vp.y, vp.y + vp.height, false);
            let Some(ael) = live_elements.get(&anchor) else {
                continue;
            };
            let (vp_d, cr_d) = (el.get_bounding_client_rect(), ael.get_bounding_client_rect());
            let vp_ox = if is_rtl { vp_d.right() } else { vp_d.left() };
            let pre_visual_x = if px ^ is_rtl { cr_d.right() } else { cr_d.left() } - vp_ox;
            let pre_visual_y = if py { cr_d.bottom() } else { cr_d.top() } - vp_d.top();
            let flags = (if ax { WEB_ANCHOR_AXIS_X } else { 0 })
                | (if ay { WEB_ANCHOR_AXIS_Y } else { 0 })
                | (if px { WEB_ANCHOR_PARTIAL_X } else { 0 })
                | (if py { WEB_ANCHOR_PARTIAL_Y } else { 0 })
                | (if is_rtl { WEB_ANCHOR_RTL_X } else { 0 });
            let (cur_x, cur_y) = read_scroll_xy_f64(el);
            self.captured.push(WebCapturedScrollAnchor {
                container,
                anchor,
                pre_visual_x,
                pre_visual_y,
                prev_scroll_x: if is_rtl { cur_x.min(0.0) } else { cur_x.max(0.0) },
                prev_scroll_y: cur_y.max(0.0),
                autoscroll_threshold: sc
                    .autoscroll_to_top_threshold()
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .unwrap_or(f32::NAN),
                flags,
            });
        }
    }

    fn restore_anchors(
        &mut self,
        store: &NodeStore,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        last_requested_scroll_seq: &[(NodeId, u32)],
        apply_scroll: &mut dyn FnMut(NodeId, &web_sys::Element, f64, f64) -> bool,
    ) -> bool {
        if self.captured.is_empty() {
            return false;
        }
        let mut any_scrolled = false;
        for cap in self.captured.drain(..) {
            if !store.is_live(cap.container) || !store.is_live(cap.anchor) {
                continue;
            }
            let Some(sc) = store
                .try_row::<Scroll>(cap.container)
                .filter(|s| s.maintain_visible_content_position())
            else {
                continue;
            };
            let seq = sc.requested_scroll_seq();
            let prev_seq = last_requested_scroll_seq
                .get(cap.container.index())
                .copied()
                .filter(|&(nid, _)| nid == cap.container)
                .map_or(0, |(_, s)| s);
            if seq != 0 && seq != prev_seq {
                continue;
            }
            let (Some(cel), Some(ael)) = (
                live_elements.get(&cap.container),
                live_elements.get(&cap.anchor),
            ) else {
                continue;
            };
            if !cel.is_connected() || !ael.is_connected() {
                continue;
            }
            let (vp, cr) = (cel.get_bounding_client_rect(), ael.get_bounding_client_rect());
            if !vp.left().is_finite()
                || !vp.top().is_finite()
                || vp.width() <= 0.0
                || vp.height() <= 0.0
                || !cr.left().is_finite()
                || !cr.top().is_finite()
                || cr.width() <= 0.0
                || cr.height() <= 0.0
            {
                continue;
            }
            let (cur_x, cur_y) = read_scroll_xy_f64(cel);
            let is_rtl = (cap.flags & WEB_ANCHOR_RTL_X) != 0;
            let tx = if (cap.flags & WEB_ANCHOR_AXIS_X) != 0 {
                let vp_ox = if is_rtl { vp.right() } else { vp.left() };
                let post_x = if ((cap.flags & WEB_ANCHOR_PARTIAL_X) != 0) ^ is_rtl {
                    cr.right()
                } else {
                    cr.left()
                } - vp_ox;
                web_axis_target(post_x, cap.pre_visual_x, cur_x, cap.prev_scroll_x, cap.autoscroll_threshold, is_rtl)
            } else {
                None
            };
            let ty = if (cap.flags & WEB_ANCHOR_AXIS_Y) != 0 {
                let post_y = if (cap.flags & WEB_ANCHOR_PARTIAL_Y) != 0 {
                    cr.bottom()
                } else {
                    cr.top()
                } - vp.top();
                web_axis_target(post_y, cap.pre_visual_y, cur_y, cap.prev_scroll_y, cap.autoscroll_threshold, false)
            } else {
                None
            };
            if (tx.is_some() || ty.is_some())
                && apply_scroll(cap.container, cel, tx.unwrap_or(cur_x), ty.unwrap_or(cur_y))
            {
                any_scrolled = true;
            }
        }
        any_scrolled
    }
}

impl WebBackend {
    #[inline]
    pub(crate) fn clear_scroll_seq(&mut self, id: NodeId) {
        if !nativeview_tables::usage::scroll_used() {
            return;
        }
        let idx = id.index();
        if self.last_requested_scroll_seq.get(idx).is_some_and(|&(nid, _)| nid == id) {
            self.last_requested_scroll_seq[idx] = (NodeId::NULL, 0);
        }
        self.held_scrolls.release(id);
        self.programmatic_scroll_guard.borrow_mut().remove(id);
        self.programmatic_snap_guard.borrow_mut().remove(id);
    }

    pub(crate) fn apply_scroll_f64_after(
        &self,
        id: NodeId,
        el: &web_sys::Element,
        nx: f64,
        ny: f64,
    ) -> (bool, f64, f64) {
        let before = read_scroll_xy_f64(el);
        if (nx - before.0).abs() <= 1e-4 && (ny - before.1).abs() <= 1e-4 {
            return (false, before.0, before.1);
        }
        el.scroll_to_with_x_and_y(nx, ny);
        let after = read_scroll_xy_f64(el);
        if (after.0 - before.0).abs() > 1e-4 || (after.1 - before.1).abs() > 1e-4 {
            let st = self.event_state.borrow();
            if st.listens::<Scroll>(id, ScrollEvent::Scroll) {
                self.programmatic_scroll_guard.borrow_mut().record(id, after.0, after.1);
            }
            if st.listens::<Scroll>(id, ScrollEvent::Snap) {
                self.programmatic_snap_guard.borrow_mut().record(id, after.0, after.1);
            }
            return (true, after.0, after.1);
        }
        (false, after.0, after.1)
    }

    /// Per-document probe populating `:root` `--nv-sb-inline` / `--nv-sb-block` and
    /// `data-nv-overlay-scrollbars` once per `(Document, viewport, scale, coarse_pointer)` state,
    /// reusing the cached `MediaQueryList` handle (zero repeated `match_media` calls, zero
    /// per-frame layout reads; respects explicit host-set `data-nv-sb-custom`).
    fn ensure_overlay_scrollbar_css_vars(&mut self, el: &web_sys::Element) {
        let Some(doc) = self.doc.clone().or_else(|| el.owner_document()) else { return; };
        let (vw, vh, scale) = (self.viewport.width, self.viewport.height, self.viewport.scale_factor);
        let mut cached_mql: Option<web_sys::MediaQueryList> = None;
        if let Some((ref prev_doc, pw, ph, pscale, pcoarse, ref prev_mql)) = self.scrollbar_vars_init
            && prev_doc == &doc
        {
            let coarse = prev_mql.as_ref().is_some_and(|mql| mql.matches());
            if (pw - vw).abs() <= 0.5 && (ph - vh).abs() <= 0.5 && (pscale - scale).abs() <= 1e-3 && pcoarse == coarse {
                return;
            }
            cached_mql = prev_mql.clone();
        }
        let mql = cached_mql.or_else(|| {
            doc.default_view().and_then(|w| w.match_media("(pointer: coarse)").ok().flatten())
        });
        let coarse = mql.as_ref().is_some_and(|q| q.matches());
        let Some(root_el) = doc.document_element() else { return; };
        let Some(body) = doc.body() else { return; };
        let Ok(probe) = doc.create_element("div") else { return; };
        let _ = probe.set_attribute(
            "style",
            "position:fixed;top:-999px;left:-999px;width:100px;height:100px;overflow:scroll;scrollbar-width:thin;visibility:hidden;pointer-events:none",
        );
        if body.append_child(&probe).is_err() { return; }
        let classic_px = probe
            .dyn_ref::<web_sys::HtmlElement>()
            .map_or(0, |h| h.offset_width().saturating_sub(probe.client_width()));
        let _ = body.remove_child(&probe);
        if classic_px <= 0 {
            let _ = root_el.set_attribute("data-nv-overlay-scrollbars", "true");
        } else {
            let _ = root_el.remove_attribute("data-nv-overlay-scrollbars");
        }
        if root_el.get_attribute("data-nv-sb-custom").is_none()
            && let Some(style) = crate::events::wasm_helpers::inline_style(&root_el)
        {
            let val = crate::css::overlay_scrollbar_exemption_css(classic_px);
            let _ = style.set_property("--nv-sb-inline", val);
            let _ = style.set_property("--nv-sb-block", val);
        }
        self.scrollbar_vars_init = Some((doc, vw, vh, scale, coarse, mql));
    }

    /// Reconciles declarative `Scroll::requested_scroll_{x,y,seq}` to live DOM scroll offsets
    /// without clobbering user scroll or echoing feedback loops.
    pub(crate) fn sync_requested_scroll(&mut self, store: &NodeStore, id: NodeId, el: &web_sys::Element, defer_to_step6: bool) {
        if !nativeview_tables::usage::scroll_used() {
            return;
        }
        let Some(sc) = store.try_row::<Scroll>(id) else { self.clear_scroll_seq(id); return; };
        if sc.fading_edge_length() > 0.0
            && sc.scrollbars() != nativeview_tables::tables::Scrollbars::Never
        {
            self.ensure_overlay_scrollbar_css_vars(el);
        }
        let seq = sc.requested_scroll_seq();
        let idx = id.index();
        if seq == 0 {
            if self.last_requested_scroll_seq.get(idx).is_some_and(|&(nid, _)| nid == id) {
                self.last_requested_scroll_seq[idx] = (NodeId::NULL, 0);
            }
            return;
        }
        let prev = self.last_requested_scroll_seq.get(idx).copied().filter(|&(nid, _)| nid == id).map_or(0, |(_, s)| s);
        if seq == prev { return; }
        if defer_to_step6 || !el.is_connected() {
            if !self.pending_scroll_sync.contains(&id) { self.pending_scroll_sync.push(id); }
            return;
        }
        if idx >= self.last_requested_scroll_seq.len() {
            self.last_requested_scroll_seq.resize(idx + 1, (NodeId::NULL, 0));
        }
        self.last_requested_scroll_seq[idx] = (id, seq);

        let (cur_x, cur_y) = read_scroll_xy_f64(el);
        let is_rtl = computed_style(el).is_some_and(|style| css_keyword(&style, "direction") == "rtl");
        let nx = sc.requested_scroll_x().filter(|v| v.is_finite()).map_or(cur_x, |rx| {
            if is_rtl { (rx as f64).min(0.0) } else { (rx as f64).max(0.0) }
        });
        let ny = sc.requested_scroll_y().filter(|v| v.is_finite()).map_or(cur_y, |ry| (ry as f64).max(0.0));
        let (changed, after_x, after_y) = self.apply_scroll_f64_after(id, el, nx, ny);
        let sinks = self.event_sinks();
        if changed || (after_x - nx).abs() > 1e-4 || (after_y - ny).abs() > 1e-4 {
            self.held_scrolls.queue_committed_scroll(id, el, &self.event_state.borrow(), &sinks);
        }
        if sc.requested_scroll_held_seq() == seq {
            self.held_scrolls.hold(id, el, (nx, ny), &self.programmatic_scroll_guard, &sinks);
        } else {
            self.held_scrolls.release(id);
        }
    }
}

/// Allocation-free stack formatter for positive `u16` pixel lengths (e.g. `16 -> "16px"`).
#[inline]
fn fmt_u16_px(mut px: u16, buf: &mut [u8; 8]) -> &str {
    buf[7] = b'x';
    buf[6] = b'p';
    let mut i = 6usize;
    loop {
        i -= 1;
        buf[i] = b'0' + (px % 10) as u8;
        px /= 10;
        if px == 0 { break; }
    }
    std::str::from_utf8(&buf[i..8]).unwrap_or("0px")
}

/// Applies `effect::COMPOSITE` properties (`opacity`, `z-index`, `transform`, `transform-origin`,
/// and `Scroll` `overflow-anchor`) directly via CSSOM `style.setProperty`/`removeProperty`.
pub(crate) fn apply_compositor_properties_live(store: &NodeStore, id: NodeId, el: &web_sys::Element) {
    let Some(style) = crate::events::wasm_helpers::inline_style(el) else { return };
    if nativeview_tables::usage::scroll_used() {
        if let Some(sc) = store.try_row::<Scroll>(id) {
            if sc.maintain_visible_content_position() { let _ = style.set_property("overflow-anchor", "auto"); }
            else if sc.overflow_anchor() == OverflowAnchor::None { let _ = style.set_property("overflow-anchor", "none"); }
            else { let _ = style.remove_property("overflow-anchor"); }
            let snap_type = match sc.scroll_snap_axis() {
                nativeview_tables::tables::ScrollSnapAxis::X => match sc.scroll_snap_strictness() {
                    nativeview_tables::tables::ScrollSnapStrictness::Mandatory => Some("x mandatory"),
                    nativeview_tables::tables::ScrollSnapStrictness::Proximity => Some("x proximity"),
                },
                nativeview_tables::tables::ScrollSnapAxis::Y => match sc.scroll_snap_strictness() {
                    nativeview_tables::tables::ScrollSnapStrictness::Mandatory => Some("y mandatory"),
                    nativeview_tables::tables::ScrollSnapStrictness::Proximity => Some("y proximity"),
                },
                nativeview_tables::tables::ScrollSnapAxis::Both => match sc.scroll_snap_strictness() {
                    nativeview_tables::tables::ScrollSnapStrictness::Mandatory => Some("both mandatory"),
                    nativeview_tables::tables::ScrollSnapStrictness::Proximity => Some("both proximity"),
                },
                nativeview_tables::tables::ScrollSnapAxis::None if sc.paging() => match sc.axes() {
                    nativeview_tables::tables::ScrollAxes::Horizontal => Some("x mandatory"),
                    nativeview_tables::tables::ScrollAxes::Vertical => Some("y mandatory"),
                    nativeview_tables::tables::ScrollAxes::Both => Some("both mandatory"),
                    nativeview_tables::tables::ScrollAxes::None => None,
                },
                nativeview_tables::tables::ScrollSnapAxis::None => None,
            };
            if let Some(val) = snap_type { let _ = style.set_property("scroll-snap-type", val); }
            else { let _ = style.remove_property("scroll-snap-type"); }
            let mut px_buf = [0u8; 8];
            for (prop, px) in [
                ("scroll-padding-top", sc.scroll_padding_top()), ("scroll-padding-right", sc.scroll_padding_right()),
                ("scroll-padding-bottom", sc.scroll_padding_bottom()), ("scroll-padding-left", sc.scroll_padding_left()),
            ] {
                if px > 0 { let _ = style.set_property(prop, fmt_u16_px(px, &mut px_buf)); }
                else { let _ = style.remove_property(prop); }
            }
        } else {
            for p in ["overflow-anchor", "scroll-snap-type", "scroll-padding-top", "scroll-padding-right", "scroll-padding-bottom", "scroll-padding-left"] {
                let _ = style.remove_property(p);
            }
        }
    }
    if crate::css::layout_ext::node_uses_stylesheet_compositor(store, id) {
        for p in ["opacity", "z-index", "isolation", "mix-blend-mode", "transform", "transform-origin", "perspective", "perspective-origin", "transform-style", "backface-visibility"] {
            let _ = style.remove_property(p);
        }
        return;
    }
    if let Some(v) = store.try_row::<Visual>(id) {
        if is_translucent_opacity(v.opacity()) {
            let mut buf = String::with_capacity(8);
            crate::css::write_compact_num(v.opacity().clamp(0.0, 1.0), &mut buf);
            let _ = style.set_property("opacity", &buf);
        } else { let _ = style.remove_property("opacity"); }
        if let Some(z) = v.z_index() { let _ = style.set_property("z-index", &z.to_string()); }
        else { let _ = style.remove_property("z-index"); }
        if v.isolation() == Isolation::Isolate { let _ = style.set_property("isolation", "isolate"); }
        else { let _ = style.remove_property("isolation"); }
        if !v.mix_blend_mode().is_normal() { let _ = style.set_property("mix-blend-mode", crate::css::paint::blend_mode_css(v.mix_blend_mode())); }
        else { let _ = style.remove_property("mix-blend-mode"); }
    } else {
        for p in ["opacity", "z-index", "isolation", "mix-blend-mode"] { let _ = style.remove_property(p); }
    }
    if let Some(tf_row) = store.try_row::<Transform>(id) {
        use nativeview_tables::tables::{BackfaceVisibility, TransformStyle};
        use nativeview_tables::transform::Transform2D;
        let tf = Transform2D::from_ref(tf_row);
        let mut val = String::with_capacity(64);
        let wrote_ops = crate::css::write_transform_value(&tf, &mut val);
        if wrote_ops { let _ = style.set_property("transform", &val); } else { let _ = style.remove_property("transform"); }
        if !wrote_ops && tf.has_perspective() {
            val.clear();
            crate::css::write_px(tf.perspective, &mut val);
            let _ = style.set_property("perspective", &val);
            if tf.has_custom_perspective_origin() {
                val.clear();
                crate::css::write_compact_num(tf.perspective_origin_x.clamp(0.0, 1.0) * 100.0, &mut val);
                val.push_str("% ");
                crate::css::write_compact_num(tf.perspective_origin_y.clamp(0.0, 1.0) * 100.0, &mut val);
                val.push('%');
                let _ = style.set_property("perspective-origin", &val);
            } else { let _ = style.remove_property("perspective-origin"); }
        } else {
            let _ = style.remove_property("perspective");
            let _ = style.remove_property("perspective-origin");
        }
        if tf.has_custom_origin() {
            val.clear();
            crate::css::write_compact_num(tf.origin_x.clamp(0.0, 1.0) * 100.0, &mut val);
            val.push_str("% ");
            crate::css::write_compact_num(tf.origin_y.clamp(0.0, 1.0) * 100.0, &mut val);
            val.push('%');
            let _ = style.set_property("transform-origin", &val);
        } else { let _ = style.remove_property("transform-origin"); }
        if tf.transform_style == TransformStyle::Preserve3d { let _ = style.set_property("transform-style", "preserve-3d"); }
        else { let _ = style.remove_property("transform-style"); }
        if tf.backface_visibility == BackfaceVisibility::Hidden { let _ = style.set_property("backface-visibility", "hidden"); }
        else { let _ = style.remove_property("backface-visibility"); }
    } else {
        for p in ["transform", "transform-origin", "perspective", "perspective-origin", "transform-style", "backface-visibility"] {
            let _ = style.remove_property(p);
        }
    }
}
