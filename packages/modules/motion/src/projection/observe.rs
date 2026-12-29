//! Layout and scroll observation for [`super::ProjectionEngine`]: ancestor walks (depth, nearest
//! projecting ancestor, static transform chain, scroll sums), layout-change detection that
//! starts or retargets `layout` flights, and scroll offsets that carry flights.

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_physics::{FlipFlight4D, HeroRect};

use super::engine::{ProjectionEngine, ProjectionLayout, NO_SLOT};
use super::timing::{layout_box, Flight};
use super::scale_correct::{hero, IDENTITY};
use super::table::{LayoutAnimMode, SharedLayer};

const RECT_EPS: f32 = 0.01;
/// Deepest ancestor chain walked per node.
pub(super) const MAX_DEPTH: usize = 256;

impl Flight {
    pub(super) fn carry(&mut self, dx: f32, dy: f32) {
        if self.shared && self.fade.is_none() {
            // The other endpoint may live outside this scroller. Keep the live springs
            // and velocity in viewport space, moving only their landing point.
            let mut to = self.f.to_rect();
            to.x += dx;
            to.y += dy;
            self.f.retarget_to(to);
        } else {
            self.f.shift_by(dx, dy);
        }
    }
}

impl ProjectionEngine {
    /// Observes fresh layout. Must run before the frame is published / painted: newly mounted
    /// shared elements and moved `layout` nodes get their frame-0 inverted pose here.
    ///
    /// `scroll_only` marks a layout pass caused only by scrolling (`NV_LAYOUT_FLAG_SCROLL_ONLY`):
    /// moved boxes shift their flights instead of starting new ones.
    pub fn on_layout<L: ProjectionLayout>(&mut self, layout: &L, scroll_only: bool) {
        if self.tracked.is_empty() {
            return;
        }
        // Scroll offsets the layout pass reports carry running flights first (through the
        // previous ancestor lists), exactly like `set_scroll_offset`.
        let mut scrolled = false;
        for i in 0..self.tracked.len() {
            let Some(n) = self.node(self.tracked[i]) else {
                continue;
            };
            let (start, len) = (n.anc_start as usize, n.anc_len as usize);
            for k in start..(start + len).min(self.anc.len()) {
                let a = self.anc[k].0;
                if let Some(o) = layout.scroll_offset(a) {
                    scrolled |= self.record_offset(a, o);
                }
            }
        }
        if scrolled {
            self.apply_scroll();
        }
        self.anc.clear();
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            self.observe_tree(layout, slot);
        }
        self.sort_by_depth();
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            self.observe_layout(layout, slot, scroll_only);
        }
        self.resolve();
        self.match_pending();
        self.resolve();
    }

    /// Re-reads the laid-out boxes of visible nodes between commits (the page scrolled or
    /// resized) without walking the tree: parents, reparent detection, and ownership are left to
    /// the next [`Self::on_layout`], so a commit's structure is never observed against boxes of
    /// the previous frame. Moved boxes carry their flights (velocity untouched) like a
    /// scroll-only layout pass.
    pub fn refresh_rects(&mut self, rect: impl Fn(NodeId) -> Option<LayoutRect>) {
        let mut moved = false;
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let Some(n) = self.node(slot) else {
                continue;
            };
            let (Some(prev), Some(r)) = (n.layout, rect(n.id).filter(|r| r.is_finite())) else {
                continue;
            };
            let r = LayoutRect { width: r.width.max(0.0), height: r.height.max(0.0), ..r };
            let is_local_pos = n.spec.mode == LayoutAnimMode::LocalPosition;
            let parent_rect = (is_local_pos && !n.parent.is_null())
                .then(|| {
                    rect(n.parent).filter(|pr| pr.is_finite()).map(|pr| LayoutRect {
                        width: pr.width.max(0.0),
                        height: pr.height.max(0.0),
                        ..pr
                    })
                })
                .flatten();
            if !rect_differs(prev, r) {
                if parent_rect.is_some()
                    && let Some(n) = self.node_mut(slot)
                {
                    n.parent_layout = parent_rect;
                }
                continue;
            }
            moved = true;
            let rest_parent = self.parent_map(slot, false, false);
            let Some(n) = self.node_mut(slot) else { continue };
            n.layout = Some(r);
            if parent_rect.is_some() {
                n.parent_layout = parent_rect;
            }
            let own_d = n.overlay_delta.unwrap_or(n.own_sticky);
            let eff = LayoutRect { x: r.x + own_d[0], y: r.y + own_d[1], ..r };
            n.rest = super::scale_correct::then(&super::scale_correct::matrix_of(&n.base_tf, eff), &rest_parent);
            if let Some(f) = n.flight.as_mut() {
                let (dx, dy) = (r.x - prev.x, r.y - prev.y);
                let vdx = rest_parent[0] * dx + rest_parent[2] * dy;
                let vdy = rest_parent[1] * dx + rest_parent[3] * dy;
                f.carry(vdx, vdy);
            }
        }
        if moved {
            self.resolve();
        }
    }

    /// Walks `slot`'s ancestors: depth, nearest tracked ancestor, the static authored-transform
    /// chain below it, sticky / overlay-origin deltas, and the ancestor list used for scroll sums.
    fn observe_tree<L: ProjectionLayout>(&mut self, layout: &L, slot: u32) {
        let Some(id) = self.node(slot).map(|n| n.id) else {
            return;
        };
        let (raw_sticky, raw_ov) = layout.layout_offsets(id);
        let own_sticky = sanitize_xy(raw_sticky);
        let overlay_delta = raw_ov.map(sanitize_xy);
        let start = self.anc.len() as u32;
        let (mut chain, mut proj_parent, mut seg_len) = (IDENTITY, NO_SLOT, None);
        // An open top-layer overlay root escapes all ancestor scroll, sticky, and transforms.
        let mut cur = if overlay_delta.is_some() { None } else { layout.parent(id) };
        while let Some(a) = cur {
            if self.anc.len() - start as usize >= MAX_DEPTH {
                break;
            }
            let (a_sticky, a_ov) = layout.layout_offsets(a);
            let ov = a_ov.map(sanitize_xy);
            let delta = ov.unwrap_or_else(|| sanitize_xy(a_sticky));
            let tf = layout.transform(a).filter(|tf| !tf.is_identity());
            // Use `a`'s unshifted layout rect so `m(p) + delta == m_shifted(p + delta)` stays
            // exact across live sticky-offset updates without rebuilding `chain`.
            let m = tf
                .zip(layout.rect(a))
                .map_or(IDENTITY, |(tf, rect)| super::scale_correct::matrix_of(&tf, rect));
            self.anc.push((a, [m[0], m[1], m[2], m[3]], delta));
            if let Some(o) = layout.scroll_offset(a) {
                self.record_offset(a, o);
            }
            if seg_len.is_none() {
                if let Some(ps) = self.slot_of(a) {
                    proj_parent = ps;
                    seg_len = Some(self.anc.len() - start as usize);
                } else {
                    chain = super::scale_correct::then(&chain, &m);
                }
            }
            // Stop walking above a hoisted top-layer overlay ancestor.
            if ov.is_some() {
                break;
            }
            cur = layout.parent(a).filter(|&p| p != a);
        }
        let len = self.anc.len() - start as usize;
        let parent = self.anc.get(start as usize).map(|a| a.0).unwrap_or(NodeId::NULL);
        let Some(n) = self.node_mut(slot) else { return };
        n.anc_start = start;
        n.anc_len = len as u16;
        n.seg_len = seg_len.unwrap_or(len) as u16;
        n.depth = len as u16;
        n.proj_parent = proj_parent;
        n.chain = chain;
        n.own_sticky = own_sticky;
        n.overlay_delta = overlay_delta;
        let reparented = !n.parent.is_null() && n.parent != parent;
        n.parent = parent;
        // The same node moved to another container: it flies in the top layer (`LiveTransfer`).
        n.transfer |= reparented && n.spec.is_shared();
        self.refresh_scroll(slot);
    }

    /// Insertion sort of `tracked` by depth (parents first; allocation-free).
    fn sort_by_depth(&mut self) {
        for i in 1..self.tracked.len() {
            let mut j = i;
            while j > 0 {
                let (a, b) = (self.tracked[j - 1], self.tracked[j]);
                let (da, db) = (self.depth(a), self.depth(b));
                if da <= db {
                    break;
                }
                self.tracked.swap(j - 1, j);
                j -= 1;
            }
        }
    }

    #[inline]
    fn depth(&self, slot: u32) -> u16 {
        self.node(slot).map_or(0, |n| n.depth)
    }

    /// Viewport rect of `slot`'s laid-out box (before its own transform, after its own sticky or
    /// overlay-origin shift) through its ancestors' settled matrix.
    pub(crate) fn static_view(&self, slot: u32) -> Option<HeroRect> {
        let n = self.node(slot)?;
        let layout = self.effective_layout(n)?;
        let m = self.parent_map(slot, false, false);
        Some(super::scale_correct::map_rect(&m, hero(layout, n.radius)))
    }

    /// `n`'s laid-out box shifted by its own sticky clamp or top-layer overlay origin delta.
    #[inline]
    pub(crate) fn effective_layout(&self, n: &super::engine::PNode) -> Option<LayoutRect> {
        let r = n.layout?;
        let d = n.overlay_delta.unwrap_or(n.own_sticky);
        Some(LayoutRect {
            x: r.x + d[0],
            y: r.y + d[1],
            width: r.width,
            height: r.height,
        })
    }

    /// Matrix from `slot`'s layout space to the viewport: promoted nodes carry exact scaled
    /// scroll and ancestor sticky/overlay deltas; others go through the static chain, segment
    /// scroll + sticky/overlay shifts, and the projecting ancestor's live or rest matrix.
    pub(crate) fn parent_map(&self, slot: u32, promoted: bool, live: bool) -> [f32; 6] {
        use super::scale_correct::{then, translation};
        let Some(n) = self.node(slot) else {
            return IDENTITY;
        };
        if promoted {
            return translation(
                n.anc_sticky_raw[0] - n.scroll_all[0],
                n.anc_sticky_raw[1] - n.scroll_all[1],
            );
        }
        let local = then(
            &n.chain,
            &translation(
                n.anc_sticky_seg[0] - n.scroll_seg[0],
                n.anc_sticky_seg[1] - n.scroll_seg[1],
            ),
        );
        match self.node(n.proj_parent) {
            Some(p) => then(&local, if live { &p.live } else { &p.rest }),
            None => local,
        }
    }

    fn observe_layout<L: ProjectionLayout>(&mut self, layout: &L, slot: u32, scroll_only: bool) {
        let Some(id) = self.node(slot).map(|n| n.id) else {
            return;
        };
        let Some(n) = self.node_mut(slot) else { return };
        n.observed = true;
        let Some(rect) = layout.rect(id).filter(|r| r.is_finite()) else {
            self.release_hidden_owner(slot);
            let Some(n) = self.node_mut(slot) else { return };
            n.layout = None;
            n.parent_layout = None;
            n.view = None;
            self.end_flight(slot);
            return;
        };
        let rect = LayoutRect { width: rect.width.max(0.0), height: rect.height.max(0.0), ..rect };
        let (is_local_pos, parent_id) = self
            .node(slot)
            .map_or((false, NodeId::NULL), |n| (n.spec.mode == LayoutAnimMode::LocalPosition, n.parent));
        let parent_rect = (is_local_pos && !parent_id.is_null())
            .then(|| layout.rect(parent_id).filter(|r| r.is_finite()))
            .flatten()
            .map(|r| LayoutRect { width: r.width.max(0.0), height: r.height.max(0.0), ..r });
        let rest_parent = self.parent_map(slot, false, false);
        let Some(n) = self.node_mut(slot) else { return };
        let own_d = n.overlay_delta.unwrap_or(n.own_sticky);
        let eff_rect = LayoutRect {
            x: rect.x + own_d[0],
            y: rect.y + own_d[1],
            width: rect.width,
            height: rect.height,
        };
        n.rest = super::scale_correct::then(&super::scale_correct::matrix_of(&n.base_tf, eff_rect), &rest_parent);
        let prev = n.layout.replace(rect);
        let prev_parent = core::mem::replace(&mut n.parent_layout, parent_rect);
        let transfer = core::mem::take(&mut n.transfer);
        self.claim_owner(slot);
        let Some(n) = self.node_mut(slot) else { return };
        let Some(prev) = prev else {
            return;
        };
        if is_local_pos
            && !scroll_only
            && !transfer
            && let (Some(pp), Some(cp)) = (prev_parent, parent_rect)
            && let Some((cdx, cdy)) = parent_reflow_carry(pp, cp)
        {
            // Map layout-space parent delta through the ancestor linear 2x2 matrix into viewport space.
            let vdx = rest_parent[0] * cdx + rest_parent[2] * cdy;
            let vdy = rest_parent[1] * cdx + rest_parent[3] * cdy;
            if let Some(f) = n.flight.as_mut() {
                f.carry(vdx, vdy);
            }
            if let Some(v) = n.view.as_mut() {
                v.x += vdx;
                v.y += vdy;
            }
            // If the node itself resized alongside a parent reflow (e.g. responsive font-scale
            // breakpoint change), snap cleanly instead of launching a residual resize jitter.
            let self_resized = (rect.width - prev.width).abs() > RECT_EPS
                || (rect.height - prev.height).abs() > RECT_EPS;
            if n.flight.is_none() && self_resized {
                return;
            }
        }
        let moved = rect_differs(prev, rect);
        if !moved && !transfer {
            // An ancestor transform, scroll container, or the node's own radius may still have
            // moved the destination of a running flight.
            if !scroll_only
                && let Some(to) = self.static_view(slot)
                && let Some(f) = self.nodes[slot as usize].as_mut().and_then(|n| n.flight.as_mut())
                && f.fade.is_none()
                && hero_differs(f.f.to_rect(), to)
                && f.retarget(to, self.adaptive)
            {
                self.finish_flight(slot);
            }
            return;
        }
        if scroll_only && !transfer {
            let (dx, dy) = (rect.x - prev.x, rect.y - prev.y);
            let vdx = rest_parent[0] * dx + rest_parent[2] * dy;
            let vdy = rest_parent[1] * dx + rest_parent[3] * dy;
            if let Some(f) = n.flight.as_mut() {
                f.carry(vdx, vdy);
            }
            if let Some(v) = n.view.as_mut() {
                v.x += vdx;
                v.y += vdy;
            }
            return;
        }
        let (mode, shared, flying) = (n.spec.mode, n.spec.is_shared(), n.flight.is_some());
        let animates = matches!(
            mode,
            LayoutAnimMode::Bounds | LayoutAnimMode::Position | LayoutAnimMode::LocalPosition
        );
        if !(animates || transfer || (shared && flying)) {
            return;
        }
        let Some(to) = self.static_view(slot) else {
            return;
        };
        let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::as_mut) else { return };
        // A live transfer paints in the top layer only when the element asks for it.
        let promote = transfer && n.spec.shared.layer == SharedLayer::TopLayer;
        if let Some(f) = n.flight.as_mut().filter(|f| f.fade.is_none()) {
            f.hold = false;
            f.promote |= promote;
            if f.retarget(to, self.adaptive) {
                self.finish_flight(slot);
            }
            return;
        }
        let Some(from) = n.view else {
            return;
        };
        if self.reduced {
            return;
        }
        let from = if matches!(mode, LayoutAnimMode::Position | LayoutAnimMode::LocalPosition) && !transfer {
            let (cx, cy) = (from.x + from.width * 0.5, from.y + from.height * 0.5);
            HeroRect::new(cx - to.width * 0.5, cy - to.height * 0.5, to.width, to.height, from.border_radius)
        } else {
            from
        };
        if !hero_differs(from, to) {
            return;
        }
        let solver = FlipFlight4D::new(from, to, n.spec.spring_or_default());
        n.flight = Flight::start(solver, self.adaptive).map(|mut flight| {
            flight.promote = promote;
            flight.shared = transfer;
            flight
        });
    }
}

/// Returns the center-delta `(dx, dy)` when a `LocalPosition` node's parent moved outside an
/// in-place growth/shrink envelope (left-, center-, or right-anchored), or `None` when the parent
/// stayed anchored in place so intra-parent sibling glides animate normally.
#[inline]
fn parent_reflow_carry(prev: LayoutRect, cur: LayoutRect) -> Option<(f32, f32)> {
    let dx = cur.x - prev.x;
    let dy = cur.y - prev.y;
    let dw = cur.width - prev.width;
    let dh = cur.height - prev.height;
    let in_place_x = dx >= 0.0f32.min(-dw) - RECT_EPS && dx <= 0.0f32.max(-dw) + RECT_EPS;
    let in_place_y = dy >= 0.0f32.min(-dh) - RECT_EPS && dy <= 0.0f32.max(-dh) + RECT_EPS;
    if in_place_x && in_place_y {
        None
    } else {
        Some((
            (cur.x + cur.width * 0.5) - (prev.x + prev.width * 0.5),
            (cur.y + cur.height * 0.5) - (prev.y + prev.height * 0.5),
        ))
    }
}

#[inline]
pub(super) fn sanitize_xy(v: [f32; 2]) -> [f32; 2] {
    [
        if v[0].is_finite() { v[0] } else { 0.0 },
        if v[1].is_finite() { v[1] } else { 0.0 },
    ]
}

#[inline]
fn rect_differs(a: LayoutRect, b: LayoutRect) -> bool {
    (a.x - b.x).abs() > RECT_EPS
        || (a.y - b.y).abs() > RECT_EPS
        || (a.width - b.width).abs() > RECT_EPS
        || (a.height - b.height).abs() > RECT_EPS
}

#[inline]
pub(crate) fn hero_differs(a: HeroRect, b: HeroRect) -> bool {
    rect_differs(layout_box(a), layout_box(b)) || (a.border_radius - b.border_radius).abs() > RECT_EPS
}
