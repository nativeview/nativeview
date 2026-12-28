//! Layout and scroll observation for [`super::ProjectionEngine`]: ancestor walks (depth, nearest
//! projecting ancestor, static transform chain, scroll sums), layout-change detection that
//! starts or retargets `layout` flights, and scroll offsets that carry flights.

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_physics::{FlipFlight4D, HeroRect};

use super::engine::{Flight, ProjectionEngine, ProjectionLayout, NO_SLOT};
use super::scale_correct::{hero, IDENTITY};
use super::table::{LayoutAnimMode, SharedLayer};

const RECT_EPS: f32 = 0.01;
/// Deepest ancestor chain walked per node.
pub(super) const MAX_DEPTH: usize = 256;

impl Flight {
    fn carry(&mut self, dx: f32, dy: f32) {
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
            n.rest = super::scale_correct::then(&super::scale_correct::matrix_of(&n.base_tf, r), &rest_parent);
            if let Some(f) = n.flight.as_mut() {
                f.carry(r.x - prev.x, r.y - prev.y);
            }
        }
        if moved {
            self.resolve();
        }
    }

    /// Walks `slot`'s ancestors: depth, nearest tracked ancestor, the static authored-transform
    /// chain below it, and the ancestor list used for scroll sums.
    fn observe_tree<L: ProjectionLayout>(&mut self, layout: &L, slot: u32) {
        let Some(id) = self.node(slot).map(|n| n.id) else {
            return;
        };
        let start = self.anc.len() as u32;
        let (mut chain, mut proj_parent, mut seg_len) = (IDENTITY, NO_SLOT, None);
        let mut cur = layout.parent(id);
        while let Some(a) = cur {
            if self.anc.len() - start as usize >= MAX_DEPTH {
                break;
            }
            let tf = layout.transform(a).filter(|tf| !tf.is_identity());
            let m = tf.zip(layout.rect(a)).map_or(IDENTITY, |(tf, rect)| {
                super::scale_correct::matrix_of(&tf, rect)
            });
            self.anc.push((a, [m[0], m[1], m[2], m[3]]));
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

    /// Scroll offset of `id` (zero when it does not scroll).
    #[inline]
    pub(crate) fn offset_of(&self, id: NodeId) -> [f32; 2] {
        self.offsets
            .binary_search_by_key(&id.raw(), |(n, _)| n.raw())
            .map_or([0.0; 2], |i| self.offsets[i].1)
    }

    /// Recomputes `slot`'s scroll sums; returns the change of the whole-path sum.
    pub(crate) fn refresh_scroll(&mut self, slot: u32) -> [f32; 2] {
        let Some(n) = self.node(slot) else {
            return [0.0; 2];
        };
        let (start, len, seg) = (n.anc_start as usize, n.anc_len as usize, n.seg_len as usize);
        // A scroller shifts content *before* its transform. Carry that vector through
        // every outer linear map. A projecting parent supplies its own map at resolve time.
        // Promoted boxes escape transforms, so they also need the raw content offset.
        let (mut raw, mut viewport, mut local) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        for (i, &(a, [xx, yx, xy, yy])) in self.anc[start..start + len].iter().enumerate() {
            let [dx, dy] = self.offset_of(a);
            raw[0] += dx;
            raw[1] += dy;
            let (x, y) = (viewport[0] + dx, viewport[1] + dy);
            viewport = [xx * x + xy * y, yx * x + yy * y];
            if i + 1 == seg {
                local = if n.proj_parent == NO_SLOT { viewport } else { [x, y] };
            }
        }
        let Some(n) = self.node_mut(slot) else { return [0.0; 2] };
        let delta = [viewport[0] - n.viewport_scroll[0], viewport[1] - n.viewport_scroll[1]];
        n.scroll_all = raw;
        n.viewport_scroll = viewport;
        n.scroll_seg = local;
        delta
    }

    /// Records scroll container `id`'s offset and carries every flight below it by the delta
    /// (velocity untouched). Returns `true` when any pose moved.
    pub fn set_scroll_offset(&mut self, id: NodeId, x: f32, y: f32) -> bool {
        self.record_offset(id, [x, y]) && self.apply_scroll()
    }

    /// Stores `id`'s offset; returns whether it changed.
    fn record_offset(&mut self, id: NodeId, v: [f32; 2]) -> bool {
        let v = v.map(|c| if c.is_finite() { c } else { 0.0 });
        match self.offsets.binary_search_by_key(&id.raw(), |(n, _)| n.raw()) {
            Ok(i) if self.offsets[i].1 == v => false,
            Ok(i) => {
                self.offsets[i].1 = v;
                true
            }
            Err(i) => {
                self.offsets.insert(i, (id, v));
                true
            }
        }
    }

    /// Replaces every scroll offset (sorted by node id, as `FrameTickHook::on_scroll` delivers
    /// them). Returns `true` when any pose moved.
    pub fn set_scroll_offsets(&mut self, offsets: impl Iterator<Item = (NodeId, [f32; 2])>) -> bool {
        let before = self.offsets.len();
        let mut same = true;
        let mut i = 0usize;
        for (id, v) in offsets {
            if i < before && self.offsets[i] == (id, v) {
                i += 1;
                continue;
            }
            same = false;
            if i < self.offsets.len() {
                self.offsets[i] = (id, v);
            } else {
                self.offsets.push((id, v));
            }
            i += 1;
        }
        if i != before {
            same = false;
            self.offsets.truncate(i);
        }
        if same || self.tracked.is_empty() {
            return false;
        }
        self.apply_scroll()
    }

    fn apply_scroll(&mut self) -> bool {
        let mut moved = false;
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let d = self.refresh_scroll(slot);
            if d == [0.0; 2] {
                continue;
            }
            moved = true;
            let Some(n) = self.node_mut(slot) else { continue };
            if let Some(f) = n.flight.as_mut() {
                f.carry(-d[0], -d[1]);
            }
            n.rest[4] -= d[0];
            n.rest[5] -= d[1];
            if let Some(v) = n.view.as_mut() {
                v.x -= d[0];
                v.y -= d[1];
            }
        }
        if moved {
            self.resolve();
        }
        moved
    }

    /// Viewport rect of `slot`'s laid-out box (before its own transform) through its ancestors'
    /// current live matrix.
    pub(crate) fn static_view(&self, slot: u32) -> Option<HeroRect> {
        let n = self.node(slot)?;
        let layout = n.layout?;
        let m = self.parent_map(slot, false, false);
        Some(super::scale_correct::map_rect(&m, hero(layout, n.radius)))
    }

    /// Matrix from `slot`'s layout space to the viewport: promoted nodes only follow scroll;
    /// others go through the static chain, segment scroll, and the projecting ancestor's live
    /// (current poses) or rest (settled) matrix.
    pub(crate) fn parent_map(&self, slot: u32, promoted: bool, live: bool) -> [f32; 6] {
        use super::scale_correct::{then, translation};
        let Some(n) = self.node(slot) else {
            return IDENTITY;
        };
        if promoted {
            return translation(-n.scroll_all[0], -n.scroll_all[1]);
        }
        let local = then(&n.chain, &translation(-n.scroll_seg[0], -n.scroll_seg[1]));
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
        n.rest = super::scale_correct::then(&super::scale_correct::matrix_of(&n.base_tf, rect), &rest_parent);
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
            {
                f.f.retarget_to(to);
            }
            return;
        }
        if scroll_only && !transfer {
            let (dx, dy) = (rect.x - prev.x, rect.y - prev.y);
            if let Some(f) = n.flight.as_mut() {
                f.carry(dx, dy);
            }
            if let Some(v) = n.view.as_mut() {
                v.x += dx;
                v.y += dy;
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
            f.f.retarget_to(to);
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
        let spring = n.spec.spring_or_default();
        n.flight = Some(Flight {
            f: FlipFlight4D::new(from, to, spring),
            promote,
            shared: transfer,
            partner: NodeId::NULL,
            fade: None,
            hold: false,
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
fn rect_differs(a: LayoutRect, b: LayoutRect) -> bool {
    (a.x - b.x).abs() > RECT_EPS
        || (a.y - b.y).abs() > RECT_EPS
        || (a.width - b.width).abs() > RECT_EPS
        || (a.height - b.height).abs() > RECT_EPS
}

#[inline]
pub(crate) fn hero_differs(a: HeroRect, b: HeroRect) -> bool {
    rect_differs(
        LayoutRect { x: a.x, y: a.y, width: a.width, height: a.height },
        LayoutRect { x: b.x, y: b.y, width: b.width, height: b.height },
    ) || (a.border_radius - b.border_radius).abs() > RECT_EPS
}
