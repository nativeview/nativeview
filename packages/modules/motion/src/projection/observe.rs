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
const MAX_DEPTH: usize = 256;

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
                let a = self.anc[k];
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
            if !rect_differs(prev, r) {
                continue;
            }
            moved = true;
            let rest_parent = self.parent_map(slot, false, false);
            let n = self.nodes[slot as usize].as_mut().expect("tracked");
            n.layout = Some(r);
            n.rest = super::scale_correct::then(&super::scale_correct::matrix_of(&n.base_tf, r), &rest_parent);
            if let Some(f) = n.flight.as_mut() {
                f.f.shift_by(r.x - prev.x, r.y - prev.y);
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
            self.anc.push(a);
            if let Some(o) = layout.scroll_offset(a) {
                self.record_offset(a, o);
            }
            if seg_len.is_none() {
                if let Some(ps) = self.slot_of(a) {
                    proj_parent = ps;
                    seg_len = Some(self.anc.len() - start as usize);
                } else if let (Some(tf), Some(r)) = (layout.transform(a), layout.rect(a))
                    && !tf.is_identity()
                {
                    chain = super::scale_correct::then(&chain, &super::scale_correct::matrix_of(&tf, r));
                }
            }
            cur = layout.parent(a).filter(|&p| p != a);
        }
        let len = self.anc.len() - start as usize;
        let parent = self.anc.get(start as usize).copied().unwrap_or(NodeId::NULL);
        let n = self.nodes[slot as usize].as_mut().expect("tracked");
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
        let (mut all, mut segs) = ([0.0f32; 2], [0.0f32; 2]);
        for (i, &a) in self.anc[start..start + len].iter().enumerate() {
            let o = self.offset_of(a);
            all = [all[0] + o[0], all[1] + o[1]];
            if i < seg {
                segs = [segs[0] + o[0], segs[1] + o[1]];
            }
        }
        let n = self.nodes[slot as usize].as_mut().expect("tracked");
        let delta = [all[0] - n.scroll_all[0], all[1] - n.scroll_all[1]];
        n.scroll_all = all;
        n.scroll_seg = segs;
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
            let n = self.nodes[slot as usize].as_mut().expect("tracked");
            if let Some(f) = n.flight.as_mut() {
                f.f.shift_by(-d[0], -d[1]);
            }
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
        self.nodes[slot as usize].as_mut().expect("tracked").observed = true;
        let Some(rect) = layout.rect(id).filter(|r| r.is_finite()) else {
            self.release_hidden_owner(slot);
            let n = self.nodes[slot as usize].as_mut().expect("tracked");
            n.layout = None;
            n.view = None;
            self.end_flight(slot);
            return;
        };
        let rect = LayoutRect { width: rect.width.max(0.0), height: rect.height.max(0.0), ..rect };
        let rest_parent = self.parent_map(slot, false, false);
        let n = self.nodes[slot as usize].as_mut().expect("tracked");
        n.rest = super::scale_correct::then(&super::scale_correct::matrix_of(&n.base_tf, rect), &rest_parent);
        let prev = n.layout.replace(rect);
        let transfer = core::mem::take(&mut n.transfer);
        self.claim_owner(slot);
        let n = self.nodes[slot as usize].as_mut().expect("tracked");
        let Some(prev) = prev else {
            return;
        };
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
                f.f.shift_by(dx, dy);
            }
            if let Some(v) = n.view.as_mut() {
                v.x += dx;
                v.y += dy;
            }
            return;
        }
        let (mode, shared, flying) = (n.spec.mode, n.spec.is_shared(), n.flight.is_some());
        let animates = matches!(mode, LayoutAnimMode::Bounds | LayoutAnimMode::Position);
        if !(animates || transfer || (shared && flying)) {
            return;
        }
        let Some(to) = self.static_view(slot) else {
            return;
        };
        let n = self.nodes[slot as usize].as_mut().expect("tracked");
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
        let from = if mode == LayoutAnimMode::Position && !transfer {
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
