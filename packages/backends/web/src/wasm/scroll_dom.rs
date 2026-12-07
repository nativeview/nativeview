//! `wasm32` 120 Hz compositor-only CSSOM fast lane (`apply_compositor_properties_live`),
//! exact controlled scroll sync (`sync_requested_scroll`), and cross-browser
//! `maintainVisibleContentPosition` pre/post-commit DOM scroll anchor compensation.

use nativeview_abi::ScrollEvent;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    is_translucent_opacity, Display, Isolation, Layout, Overflow, OverflowAnchor, Overlay,
    Position, Scroll, Transform, Visual,
};
use wasm_bindgen::JsCast;

use crate::WebBackend;

const WEB_ANCHOR_AXIS_X: u8 = 1 << 0;
const WEB_ANCHOR_AXIS_Y: u8 = 1 << 1;
const WEB_ANCHOR_PARTIAL_X: u8 = 1 << 2;
const WEB_ANCHOR_PARTIAL_Y: u8 = 1 << 3;
const WEB_ANCHOR_MAX_DEPTH: usize = 64;

/// Pre-mutation DOM scroll anchor snapshot for `maintainVisibleContentPosition` (`Copy`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct WebCapturedScrollAnchor {
    container: NodeId,
    anchor: NodeId,
    pre_visual_x: f32,
    pre_visual_y: f32,
    prev_scroll_x: f32,
    prev_scroll_y: f32,
    autoscroll_threshold: f32,
    flags: u8,
}

#[inline]
fn web_dom_rect_valid(r: &web_sys::DomRect) -> bool {
    r.left().is_finite()
        && r.top().is_finite()
        && r.width().is_finite()
        && r.height().is_finite()
}

#[inline]
fn web_is_clip_node(store: &NodeStore, id: NodeId) -> bool {
    store.has::<Scroll>(id)
        || store.try_row::<Visual>(id).is_some_and(|v| {
            v.overflow_x() != Overflow::Visible || v.overflow_y() != Overflow::Visible
        })
}

fn web_resolve_maintain_list_parent(
    store: &NodeStore,
    live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    container: NodeId,
) -> NodeId {
    let mut single: Option<NodeId> = None;
    for &cid in store.children(container) {
        if !store.is_live(cid)
            || store.is_inline(cid)
            || store.has::<Overlay>(cid)
            || !live.get(&cid).is_some_and(|e| e.is_connected())
        {
            continue;
        }
        if single.is_some() {
            return container;
        }
        single = Some(cid);
    }
    let Some(only) = single else {
        return container;
    };
    let layout = store.try_row::<Layout>(only);
    let display = layout.as_ref().map_or(Display::Flex, |l| l.display());
    let position = layout.as_ref().map_or(Position::Relative, |l| l.position());
    if !matches!(display, Display::None | Display::Contents)
        && !matches!(position, Position::Absolute | Position::Fixed | Position::Sticky)
        && !web_is_clip_node(store, only)
        && !store.children(only).is_empty()
    {
        only
    } else {
        container
    }
}

#[allow(clippy::too_many_arguments)]
fn web_find_maintain_anchor(
    store: &NodeStore,
    live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    parent: NodeId,
    vp: &web_sys::DomRect,
    allow_x: bool,
    allow_y: bool,
    min_index: usize,
    child_index: &mut usize,
    depth: usize,
) -> Option<(NodeId, web_sys::DomRect)> {
    if depth > WEB_ANCHOR_MAX_DEPTH {
        return None;
    }
    for &cid in store.children(parent) {
        if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
            continue;
        }
        let layout = store.try_row::<Layout>(cid);
        let display = layout.as_ref().map_or(Display::Flex, |l| l.display());
        if display == Display::Contents {
            if let Some(found) = web_find_maintain_anchor(
                store,
                live,
                cid,
                vp,
                allow_x,
                allow_y,
                min_index,
                child_index,
                depth + 1,
            ) {
                return Some(found);
            }
            continue;
        }
        let Some(el) = live.get(&cid) else {
            // Newly inserted nodes were absent on the previous frame and must not shift `min_index`.
            continue;
        };
        if !el.is_connected() {
            continue;
        }
        let idx = *child_index;
        *child_index += 1;
        if idx < min_index {
            continue;
        }
        let position = layout.as_ref().map_or(Position::Relative, |l| l.position());
        if display == Display::None
            || matches!(position, Position::Absolute | Position::Fixed | Position::Sticky)
        {
            continue;
        }
        let r = el.get_bounding_client_rect();
        if !web_dom_rect_valid(&r) {
            continue;
        }
        let (w, h) = (r.width(), r.height());
        if (w <= 0.0 && h <= 0.0)
            || (allow_y && !allow_x && h <= 0.0)
            || (allow_x && !allow_y && w <= 0.0)
        {
            continue;
        }
        let vis_y = !allow_y || (r.bottom() > vp.top() + 0.5 && r.top() < vp.bottom() - 0.5);
        let vis_x = !allow_x || (r.right() > vp.left() + 0.5 && r.left() < vp.right() - 0.5);
        if vis_x && vis_y {
            return Some((cid, r));
        }
    }
    None
}

impl WebBackend {
    #[inline]
    pub(crate) fn clear_scroll_seq(&mut self, id: NodeId) {
        let idx = id.index();
        if self
            .last_requested_scroll_seq
            .get(idx)
            .is_some_and(|&(nid, _)| nid == id)
        {
            self.last_requested_scroll_seq[idx] = (NodeId::NULL, 0);
        }
        self.programmatic_scroll_guard.borrow_mut().remove(&id);
    }

    pub(crate) fn sync_maintain_scroll_nodes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        if !self.maintain_scroll_nodes.is_empty() && !changes.removed.is_empty() {
            for &id in &changes.removed {
                if let Some(i) = self.maintain_scroll_nodes.iter().position(|&n| n == id) {
                    self.maintain_scroll_nodes.swap_remove(i);
                }
            }
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                if let Some(i) = self.maintain_scroll_nodes.iter().position(|&n| n == id) {
                    self.maintain_scroll_nodes.swap_remove(i);
                }
            }
            for &id in &tc.nodes {
                let enabled = store.is_live(id)
                    && store
                        .try_row::<Scroll>(id)
                        .is_some_and(|s| s.maintain_visible_content_position());
                let pos = self.maintain_scroll_nodes.iter().position(|&n| n == id);
                match (enabled, pos) {
                    (true, None) => self.maintain_scroll_nodes.push(id),
                    (false, Some(i)) => {
                        self.maintain_scroll_nodes.swap_remove(i);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Captures pre-mutation live DOM anchor positions for `maintainVisibleContentPosition`
    /// containers (O(1) no-op when none are registered).
    pub(crate) fn capture_maintain_scroll_anchors(&mut self, store: &NodeStore) {
        self.captured_maintain_anchors.clear();
        if self.maintain_scroll_nodes.is_empty() {
            return;
        }
        for &container in &self.maintain_scroll_nodes {
            if !store.is_live(container) {
                continue;
            }
            let Some(sc) = store.try_row::<Scroll>(container) else {
                continue;
            };
            if !sc.maintain_visible_content_position() {
                continue;
            }
            let (allow_x, allow_y) = sc.axes().allow();
            if !allow_x && !allow_y {
                continue;
            }
            let Some(el) = self.live_elements.get(&container) else {
                continue;
            };
            if !el.is_connected() {
                continue;
            }
            let vp = el.get_bounding_client_rect();
            if !web_dom_rect_valid(&vp) || vp.width() <= 0.0 || vp.height() <= 0.0 {
                continue;
            }
            let list_parent = web_resolve_maintain_list_parent(store, &self.live_elements, container);
            let mut idx = 0usize;
            let Some((anchor, r)) = web_find_maintain_anchor(
                store,
                &self.live_elements,
                list_parent,
                &vp,
                allow_x,
                allow_y,
                sc.maintain_min_index() as usize,
                &mut idx,
                0,
            ) else {
                continue;
            };
            let partial_x = allow_x && r.left() < vp.left() - 0.5 && r.right() <= vp.right() + 0.5;
            let partial_y = allow_y && r.top() < vp.top() - 0.5 && r.bottom() <= vp.bottom() + 0.5;
            let pre_visual_x = (if partial_x { r.right() } else { r.left() } - vp.left()) as f32;
            let pre_visual_y = (if partial_y { r.bottom() } else { r.top() } - vp.top()) as f32;
            let flags = (if allow_x { WEB_ANCHOR_AXIS_X } else { 0 })
                | (if allow_y { WEB_ANCHOR_AXIS_Y } else { 0 })
                | (if partial_x { WEB_ANCHOR_PARTIAL_X } else { 0 })
                | (if partial_y { WEB_ANCHOR_PARTIAL_Y } else { 0 });
            let autoscroll_threshold = sc
                .autoscroll_to_top_threshold()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(f32::NAN);
            self.captured_maintain_anchors.push(WebCapturedScrollAnchor {
                container,
                anchor,
                pre_visual_x,
                pre_visual_y,
                prev_scroll_x: (el.scroll_left() as f32).max(0.0),
                prev_scroll_y: (el.scroll_top() as f32).max(0.0),
                autoscroll_threshold,
                flags,
            });
        }
    }

    /// Reconciles post-mutation scroll offsets for `maintainVisibleContentPosition` containers
    /// across all browsers (including Safari/Firefox and `scrollTop == 0`), avoiding double
    /// adjustment when browser-native CSS `overflow-anchor` already compensated.
    pub(crate) fn restore_maintain_scroll_anchors(&mut self, store: &NodeStore) -> bool {
        if self.captured_maintain_anchors.is_empty() {
            return false;
        }
        let mut captured = std::mem::take(&mut self.captured_maintain_anchors);
        let mut any_scrolled = false;
        for cap in captured.drain(..) {
            if !store.is_live(cap.container) || !store.is_live(cap.anchor) {
                continue;
            }
            let Some(sc) = store.try_row::<Scroll>(cap.container) else {
                continue;
            };
            if !sc.maintain_visible_content_position() {
                continue;
            }
            // Explicit programmatic `requested_scroll_seq` seek takes precedence.
            let seq = sc.requested_scroll_seq();
            let prev_seq = self
                .last_requested_scroll_seq
                .get(cap.container.index())
                .copied()
                .filter(|&(nid, _)| nid == cap.container)
                .map_or(0, |(_, s)| s);
            if seq != 0 && seq != prev_seq {
                continue;
            }
            let (Some(container_el), Some(anchor_el)) = (
                self.live_elements.get(&cap.container),
                self.live_elements.get(&cap.anchor),
            ) else {
                continue;
            };
            if !container_el.is_connected() || !anchor_el.is_connected() {
                continue;
            }
            let vp = container_el.get_bounding_client_rect();
            let cr = anchor_el.get_bounding_client_rect();
            if !web_dom_rect_valid(&vp)
                || !web_dom_rect_valid(&cr)
                || vp.width() <= 0.0
                || vp.height() <= 0.0
                || (cr.width() <= 0.0 && cr.height() <= 0.0)
            {
                continue;
            }
            let cur_x = container_el.scroll_left();
            let cur_y = container_el.scroll_top();
            let has_threshold =
                cap.autoscroll_threshold.is_finite() && cap.autoscroll_threshold >= 0.0;
            let mut wrote = false;
            if (cap.flags & WEB_ANCHOR_AXIS_X) != 0 {
                let post_x = (if (cap.flags & WEB_ANCHOR_PARTIAL_X) != 0 {
                    cr.right()
                } else {
                    cr.left()
                } - vp.left()) as f32;
                let jump_x = post_x - cap.pre_visual_x;
                let content_dx = (cur_x as f32 - cap.prev_scroll_x) + jump_x;
                let target_x = if has_threshold
                    && cap.prev_scroll_x <= cap.autoscroll_threshold
                    && content_dx > 0.5
                {
                    Some(0i32)
                } else if jump_x.is_finite() && jump_x.abs() > 0.5 {
                    Some((cur_x as f32 + jump_x).max(0.0).round() as i32)
                } else {
                    None
                };
                if let Some(wx) = target_x
                    && wx != cur_x
                {
                    container_el.set_scroll_left(wx);
                    wrote = true;
                }
            }
            if (cap.flags & WEB_ANCHOR_AXIS_Y) != 0 {
                let post_y = (if (cap.flags & WEB_ANCHOR_PARTIAL_Y) != 0 {
                    cr.bottom()
                } else {
                    cr.top()
                } - vp.top()) as f32;
                let jump_y = post_y - cap.pre_visual_y;
                let content_dy = (cur_y as f32 - cap.prev_scroll_y) + jump_y;
                let target_y = if has_threshold
                    && cap.prev_scroll_y <= cap.autoscroll_threshold
                    && content_dy > 0.5
                {
                    Some(0i32)
                } else if jump_y.is_finite() && jump_y.abs() > 0.5 {
                    Some((cur_y as f32 + jump_y).max(0.0).round() as i32)
                } else {
                    None
                };
                if let Some(wy) = target_y
                    && wy != cur_y
                {
                    container_el.set_scroll_top(wy);
                    wrote = true;
                }
            }
            if wrote {
                any_scrolled = true;
                let after = (container_el.scroll_left(), container_el.scroll_top());
                if after != (cur_x, cur_y)
                    && self
                        .event_state
                        .borrow()
                        .listens::<Scroll>(cap.container, ScrollEvent::Scroll)
                {
                    self.programmatic_scroll_guard
                        .borrow_mut()
                        .insert(cap.container, after);
                }
            }
        }
        self.captured_maintain_anchors = captured;
        any_scrolled
    }

    /// Reconciles declarative `Scroll::requested_scroll_{x,y,seq}` to live DOM `scrollLeft` /
    /// `scrollTop` without clobbering user scroll or echoing feedback loops.
    pub(crate) fn sync_requested_scroll(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
        defer_to_step6: bool,
    ) {
        let Some(sc) = store.try_row::<Scroll>(id) else {
            self.clear_scroll_seq(id);
            return;
        };
        let seq = sc.requested_scroll_seq();
        let idx = id.index();
        if seq == 0 {
            if self
                .last_requested_scroll_seq
                .get(idx)
                .is_some_and(|&(nid, _)| nid == id)
            {
                self.last_requested_scroll_seq[idx] = (NodeId::NULL, 0);
            }
            return;
        }
        let prev = self
            .last_requested_scroll_seq
            .get(idx)
            .copied()
            .filter(|&(nid, _)| nid == id)
            .map_or(0, |(_, s)| s);
        if seq == prev {
            return;
        }
        if defer_to_step6 || !el.is_connected() {
            if !self.pending_scroll_sync.contains(&id) {
                self.pending_scroll_sync.push(id);
            }
            return;
        }
        if idx >= self.last_requested_scroll_seq.len() {
            self.last_requested_scroll_seq
                .resize(idx + 1, (NodeId::NULL, 0));
        }
        self.last_requested_scroll_seq[idx] = (id, seq);

        let cur_x = el.scroll_left();
        let cur_y = el.scroll_top();
        let mut wrote = false;
        if let Some(rx) = sc.requested_scroll_x().filter(|v| v.is_finite()) {
            let wx = rx.max(0.0).round() as i32;
            if wx != cur_x {
                el.set_scroll_left(wx);
                wrote = true;
            }
        }
        if let Some(ry) = sc.requested_scroll_y().filter(|v| v.is_finite()) {
            let wy = ry.max(0.0).round() as i32;
            if wy != cur_y {
                el.set_scroll_top(wy);
                wrote = true;
            }
        }
        if wrote {
            let after = (el.scroll_left(), el.scroll_top());
            if after != (cur_x, cur_y)
                && self
                    .event_state
                    .borrow()
                    .listens::<Scroll>(id, ScrollEvent::Scroll)
            {
                self.programmatic_scroll_guard.borrow_mut().insert(id, after);
            }
        }
    }
}

/// Applies `effect::COMPOSITE` properties (`opacity`, `z-index`, `transform`, `transform-origin`,
/// and `Scroll` `overflow-anchor`) directly via CSSOM `style.setProperty`/`removeProperty` so
/// `inline_fallback`, plugin inline CSS (e.g. `backdrop-filter`), and `patch_css` are never
/// clobbered on the 120 Hz fast lane.
pub(crate) fn apply_compositor_properties_live(
    store: &NodeStore,
    id: NodeId,
    el: &web_sys::Element,
) {
    let style = if let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
        html_el.style()
    } else if let Some(svg_el) = el.dyn_ref::<web_sys::SvgElement>() {
        svg_el.style()
    } else {
        return;
    };
    if let Some(sc) = store.try_row::<Scroll>(id) {
        if sc.maintain_visible_content_position() {
            let _ = style.set_property("overflow-anchor", "auto");
        } else if sc.overflow_anchor() == OverflowAnchor::None {
            let _ = style.set_property("overflow-anchor", "none");
        } else {
            let _ = style.remove_property("overflow-anchor");
        }
    }
    if let Some(v) = store.try_row::<Visual>(id) {
        if is_translucent_opacity(v.opacity()) {
            let mut buf = String::with_capacity(8);
            crate::css::write_compact_num(v.opacity().clamp(0.0, 1.0), &mut buf);
            let _ = style.set_property("opacity", &buf);
        } else {
            let _ = style.remove_property("opacity");
        }
        if let Some(z) = v.z_index() {
            let _ = style.set_property("z-index", &z.to_string());
        } else {
            let _ = style.remove_property("z-index");
        }
        if v.isolation() == Isolation::Isolate {
            let _ = style.set_property("isolation", "isolate");
        } else {
            let _ = style.remove_property("isolation");
        }
    } else {
        let _ = style.remove_property("opacity");
        let _ = style.remove_property("z-index");
        let _ = style.remove_property("isolation");
    }

    if let Some(tf) = store.try_row::<Transform>(id) {
        let (tx, ty) = (tf.translate_x(), tf.translate_y());
        let (sx, sy) = (tf.scale_x(), tf.scale_y());
        let rot = tf.rotate_deg();
        if tx != 0.0
            || ty != 0.0
            || (sx - 1.0).abs() > 1e-4
            || (sy - 1.0).abs() > 1e-4
            || rot != 0.0
        {
            let mut val = String::with_capacity(48);
            let mut first = true;
            if tx != 0.0 || ty != 0.0 {
                val.push_str("translate(");
                crate::css::write_px(tx, &mut val);
                val.push(',');
                crate::css::write_px(ty, &mut val);
                val.push(')');
                first = false;
            }
            if (sx - 1.0).abs() > 1e-4 || (sy - 1.0).abs() > 1e-4 {
                if !first {
                    val.push(' ');
                }
                val.push_str("scale(");
                crate::css::write_compact_num(sx, &mut val);
                val.push(',');
                crate::css::write_compact_num(sy, &mut val);
                val.push(')');
                first = false;
            }
            if rot != 0.0 {
                if !first {
                    val.push(' ');
                }
                val.push_str("rotate(");
                crate::css::write_compact_num(rot, &mut val);
                val.push_str("deg)");
            }
            let _ = style.set_property("transform", &val);
        } else {
            let _ = style.remove_property("transform");
        }
        if (tf.origin_x() - 0.5).abs() > 1e-4 || (tf.origin_y() - 0.5).abs() > 1e-4 {
            let mut orig = String::with_capacity(20);
            crate::css::write_compact_num(tf.origin_x() * 100.0, &mut orig);
            orig.push_str("% ");
            crate::css::write_compact_num(tf.origin_y() * 100.0, &mut orig);
            orig.push('%');
            let _ = style.set_property("transform-origin", &orig);
        } else {
            let _ = style.remove_property("transform-origin");
        }
    } else {
        let _ = style.remove_property("transform");
        let _ = style.remove_property("transform-origin");
    }
}
