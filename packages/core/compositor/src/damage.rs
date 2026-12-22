//! Zero-allocation renderer-agnostic damage-rect tracking ([`DamageRegion`], [`DamageHistory`])
//! and world-space visual bounds calculation for [`CompositorScene`].

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_layout::intersect_rects;
use nativeview_store::NodeStore;

use crate::chunks::LocalPaintOp;
use crate::frame_ring::BufferAgeRing;
use crate::property_tree::ChunkIdx;
use crate::CompositorScene;

/// Maximum number of disjoint logical damage rectangles tracked inline before pairwise merging.
pub const MAX_DAMAGE_RECTS: usize = 8;

/// Number of recent frame commits retained in [`DamageHistory`] for multi-buffered swapchains
/// (double/triple/quad buffering: `buffer_age` in `1..=4`).
pub const DAMAGE_HISTORY_LEN: usize = 4;

const MAX_ANCESTOR_DEPTH: usize = 64;
const MAX_SUBTREE_WALK: usize = 32;

/// Zero-allocation damage region in logical viewport coordinates.
///
/// Tracks up to [`MAX_DAMAGE_RECTS`] disjoint rectangles inline; additional rectangles merge
/// pairwise (minimum wasted area) or collapse to full-viewport damage so callers never
/// under-damage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageRegion {
    rects: [LayoutRect; MAX_DAMAGE_RECTS],
    len: u8,
    full: bool,
}

impl Default for DamageRegion {
    #[inline]
    fn default() -> Self {
        Self::empty()
    }
}

impl DamageRegion {
    /// Returns an empty damage region (zero dirty pixels).
    #[inline]
    pub const fn empty() -> Self {
        Self {
            rects: [LayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }; MAX_DAMAGE_RECTS],
            len: 0,
            full: false,
        }
    }

    /// Returns a full-viewport damage region covering `viewport`.
    #[inline]
    pub fn full(viewport: LayoutRect) -> Self {
        let mut region = Self::empty();
        region.mark_full(viewport);
        region
    }

    /// Returns `true` when no pixels are damaged.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        !self.full && self.len == 0
    }

    /// Returns `true` when the entire viewport must be repainted.
    #[inline]
    pub const fn is_full(&self) -> bool {
        self.full
    }

    /// Returns the number of active damage rectangles (`0..=8`).
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns the active logical-space damage rectangles.
    #[inline]
    pub fn rects(&self) -> &[LayoutRect] {
        &self.rects[..self.len as usize]
    }

    /// Returns the axis-aligned bounding union of all damage rectangles, or `None` if empty.
    #[inline]
    pub fn bounding_rect(&self) -> Option<LayoutRect> {
        if self.len == 0 {
            return None;
        }
        let live = &self.rects[..self.len as usize];
        Some(live[1..].iter().fold(live[0], |acc, &r| union_rects(acc, r)))
    }

    /// Collapses this region to full-viewport damage.
    #[inline]
    pub fn mark_full(&mut self, viewport: LayoutRect) {
        self.full = true;
        self.len = 1;
        self.rects[0] = sanitize_viewport(viewport);
    }

    /// Adds a logical-space dirty rectangle, inflating outward by 1 px to cover anti-aliasing
    /// fringes and clamping to `viewport`.
    pub fn add_rect(&mut self, rect: LayoutRect, viewport: LayoutRect) {
        if self.full {
            return;
        }
        if !rect_is_finite(rect) {
            self.mark_full(viewport);
            return;
        }
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let (x0, y0) = (rect.x.floor() - 1.0, rect.y.floor() - 1.0);
        let (x1, y1) = ((rect.x + rect.width).ceil() + 1.0, (rect.y + rect.height).ceil() + 1.0);
        self.add_rect_clamped(LayoutRect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }, viewport);
    }

    /// Adds an already-inflated rectangle clamped to `viewport` without re-inflating.
    pub fn add_rect_exact(&mut self, rect: LayoutRect, viewport: LayoutRect) {
        if self.full {
            return;
        }
        if !rect_is_finite(rect) {
            self.mark_full(viewport);
            return;
        }
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        self.add_rect_clamped(rect, viewport);
    }

    /// Unions `other` into `self` in-place with zero heap allocations.
    pub fn union_with(&mut self, other: &Self, viewport: LayoutRect) {
        if self.full || other.is_empty() {
            return;
        }
        if other.full {
            self.mark_full(viewport);
            return;
        }
        for &rect in &other.rects[..other.len as usize] {
            self.add_rect_exact(rect, viewport);
            if self.full {
                return;
            }
        }
    }

    fn add_rect_clamped(&mut self, rect: LayoutRect, viewport: LayoutRect) {
        let vp = sanitize_viewport(viewport);
        if vp.width <= 0.0 || vp.height <= 0.0 {
            return;
        }
        let Some(mut r) = intersect_rects(rect, vp) else {
            return;
        };
        if covers_rect(r, vp) {
            self.mark_full(vp);
            return;
        }

        // Coalesce against any existing overlapping or touching rects.
        let mut i = 0usize;
        while i < self.len as usize {
            let existing = self.rects[i];
            if covers_rect(existing, r) {
                return;
            }
            if rects_overlap_or_touch(existing, r) {
                r = union_rects(existing, r);
                let last = (self.len as usize) - 1;
                self.rects[i] = self.rects[last];
                self.len -= 1;
                if covers_rect(r, vp) {
                    self.mark_full(vp);
                    return;
                }
                // Restart check because the enlarged `r` may now overlap an earlier rect.
                i = 0;
            } else {
                i += 1;
            }
        }

        if (self.len as usize) < MAX_DAMAGE_RECTS {
            self.rects[self.len as usize] = r;
            self.len += 1;
            return;
        }

        // > MAX_DAMAGE_RECTS disjoint rects: merge the pair with minimum wasted area so we stay
        // strictly bounded inline and never under-damage.
        let mut best_waste = f32::INFINITY;
        let mut best_a = 0usize;
        let mut best_b = MAX_DAMAGE_RECTS; // MAX_DAMAGE_RECTS represents `r`
        for a in 0..MAX_DAMAGE_RECTS {
            let ra = self.rects[a];
            let area_a = rect_area(ra);
            for (b, &rb) in self.rects.iter().chain([&r]).enumerate().skip(a + 1) {
                let waste = rect_area(union_rects(ra, rb)) - area_a - rect_area(rb);
                if waste < best_waste {
                    best_waste = waste;
                    best_a = a;
                    best_b = b;
                }
            }
        }
        if best_b == MAX_DAMAGE_RECTS {
            self.rects[best_a] = union_rects(self.rects[best_a], r);
        } else {
            self.rects[best_a] = union_rects(self.rects[best_a], self.rects[best_b]);
            self.rects[best_b] = r;
        }
        if covers_rect(self.rects[best_a], vp) {
            self.mark_full(vp);
        }
    }
}

/// Fixed 4-frame ring buffer of committed [`DamageRegion`]s for multi-buffered swapchain
/// `buffer_age` queries.
#[derive(Debug, Clone, Copy)]
pub struct DamageHistory {
    ring: BufferAgeRing<DamageRegion>,
}

impl Default for DamageHistory {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl DamageHistory {
    /// Creates an empty damage history ring.
    #[inline]
    pub const fn new() -> Self {
        Self { ring: BufferAgeRing::new(DamageRegion::empty()) }
    }

    /// Clears all recorded frame damage entries.
    #[inline]
    pub fn clear(&mut self) {
        self.ring.clear();
    }

    /// Records the damage region for the most recent commit.
    #[inline]
    pub fn push(&mut self, region: DamageRegion) {
        self.ring.push(region);
    }

    /// Number of commits currently recorded in the ring (`0..=4`).
    #[inline]
    pub const fn len(&self) -> u8 {
        self.ring.len()
    }

    /// Returns `true` when no commits have been recorded yet.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    /// Returns the damage region of the most recent commit (or empty if none).
    #[inline]
    pub fn last(&self) -> DamageRegion {
        self.ring.at_age(1).unwrap_or_else(DamageRegion::empty)
    }

    /// Returns the combined damage region for a backbuffer of `age` frames.
    ///
    /// - `age == 0` or `age > self.len()` returns [`DamageRegion::full(viewport)`].
    /// - `age == 1..=4` unions the last `age` recorded commits' damage regions.
    pub fn damage_for_buffer_age(&self, age: u8, viewport: LayoutRect) -> DamageRegion {
        if age == 0 || age > self.ring.len() {
            return DamageRegion::full(viewport);
        }
        let mut acc = DamageRegion::empty();
        for region in (1..=age).filter_map(|a| self.ring.at_age(a)) {
            acc.union_with(&region, viewport);
            if acc.is_full() {
                break;
            }
        }
        acc
    }
}

#[inline]
fn rect_is_finite(r: LayoutRect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
}

#[inline]
fn sanitize_viewport(vp: LayoutRect) -> LayoutRect {
    LayoutRect {
        x: if vp.x.is_finite() { vp.x } else { 0.0 },
        y: if vp.y.is_finite() { vp.y } else { 0.0 },
        width: if vp.width.is_finite() { vp.width.max(0.0) } else { 0.0 },
        height: if vp.height.is_finite() { vp.height.max(0.0) } else { 0.0 },
    }
}

#[inline]
fn union_rects(a: LayoutRect, b: LayoutRect) -> LayoutRect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.width).max(b.x + b.width), (a.y + a.height).max(b.y + b.height));
    LayoutRect { x: x0, y: y0, width: (x1 - x0).max(0.0), height: (y1 - y0).max(0.0) }
}

#[inline]
fn rect_area(r: LayoutRect) -> f32 {
    r.width.max(0.0) * r.height.max(0.0)
}

#[inline]
fn covers_rect(outer: LayoutRect, inner: LayoutRect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && (outer.x + outer.width) >= (inner.x + inner.width)
        && (outer.y + outer.height) >= (inner.y + inner.height)
}

#[inline]
fn rects_overlap_or_touch(a: LayoutRect, b: LayoutRect) -> bool {
    a.x <= b.x + b.width
        && b.x <= a.x + a.width
        && a.y <= b.y + b.height
        && b.y <= a.y + a.height
}

#[inline]
fn map_rect_aabb(m: &[f32; 6], r: LayoutRect) -> Option<LayoutRect> {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.width, r.y + r.height);
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let (tx, ty) = (m[0] * cx + m[2] * cy + m[4], m[1] * cx + m[3] * cy + m[5]);
        if !tx.is_finite() || !ty.is_finite() {
            return None;
        }
        min_x = min_x.min(tx);
        min_y = min_y.min(ty);
        max_x = max_x.max(tx);
        max_y = max_y.max(ty);
    }
    Some(LayoutRect { x: min_x, y: min_y, width: (max_x - min_x).max(0.0), height: (max_y - min_y).max(0.0) })
}

impl CompositorScene {
    /// Returns the logical viewport rectangle `(0, 0, viewport_width, viewport_height)`.
    #[inline]
    pub(crate) fn viewport_rect(&self) -> LayoutRect {
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: self.viewport_width.max(0.0),
            height: self.viewport_height.max(0.0),
        }
    }

    /// Computes `cidx`'s conservative world-space visual bounds (accounting for ancestor scroll
    /// offsets, sticky/top-layer deltas, `paint_outset_px`, outer box shadows with `3*sigma`
    /// blur inflation, local paint ops, and 2D affine transforms).
    ///
    /// Returns `None` when the ancestor chain exceeds [`MAX_ANCESTOR_DEPTH`] or contains
    /// non-finite coordinates, signaling the caller to mark full-viewport damage.
    pub(crate) fn chunk_world_visual_bounds(&self, cidx: ChunkIdx) -> Option<LayoutRect> {
        let meta = self.chunks.get(cidx.index())?;
        if !meta.is_live() {
            return Some(LayoutRect::default());
        }
        if !self.promoted.is_empty() && self.promoted.contains(&meta.node_id) {
            return None;
        }

        // Collect ancestor chain bottom-up into a fixed inline buffer (0 heap allocs).
        let mut ancestors = [ChunkIdx::NONE; MAX_ANCESTOR_DEPTH];
        let mut anc_len = 0usize;
        let mut cur = meta.parent_chunk;
        while cur.is_some() {
            if anc_len >= MAX_ANCESTOR_DEPTH {
                return None;
            }
            let cur_meta = self.chunks.get(cur.index())?;
            if !self.promoted.is_empty() && self.promoted.contains(&cur_meta.node_id) {
                return None;
            }
            ancestors[anc_len] = cur;
            anc_len += 1;
            cur = cur_meta.parent_chunk;
        }

        // Walk top-down to accumulate exact scroll/sticky offsets at each ancestor.
        let mut anc_world = [(0.0f32, 0.0f32); MAX_ANCESTOR_DEPTH];
        let mut off = (0.0f32, 0.0f32);
        for i in (0..anc_len).rev() {
            let ac = ancestors[i].index();
            let atf = self.props.transforms[ac];
            let delta = if atf.is_sticky() || atf.is_top_layer() {
                (atf.sticky_x, atf.sticky_y)
            } else {
                (0.0, 0.0)
            };
            anc_world[i] = (atf.base_x + off.0 + delta.0, atf.base_y + off.1 + delta.1);
            let scroll_shift = if atf.scroll_idx.is_some()
                && let Some(sc) = self.props.scrolls.get(atf.scroll_idx.index())
            {
                (sc.scroll_shift_x, sc.scroll_shift_y)
            } else {
                (0.0, 0.0)
            };
            off = (
                off.0 + delta.0 - scroll_shift.0,
                off.1 + delta.1 - scroll_shift.1,
            );
        }

        let tf = self.props.transforms[cidx.index()];
        let eff = self.props.effects[cidx.index()];
        let self_delta = if tf.is_sticky() || tf.is_top_layer() {
            (tf.sticky_x, tf.sticky_y)
        } else {
            (0.0, 0.0)
        };
        let wx = tf.base_x + off.0 + self_delta.0;
        let wy = tf.base_y + off.1 + self_delta.1;

        let outset = f32::from(eff.paint_outset_px);
        let mut bounds = LayoutRect {
            x: wx - outset,
            y: wy - outset,
            width: tf.width + outset * 2.0,
            height: tf.height + outset * 2.0,
        };

        // Include outer box-shadow extents (`offset + spread + 3*sigma + 2px`, where
        // `sigma = blur_radius * 0.5`, so `3*sigma = 1.5 * blur_radius`).
        for &sh_op in self.arenas.shadow_slice(meta) {
            if let LocalPaintOp::DrawShadow { offset_x, offset_y, blur_radius, spread_radius, inset: false, .. }
            | LocalPaintOp::DrawShapeShadow { offset_x, offset_y, blur_radius, spread_radius, inset: false, .. } = sh_op
            {
                let expand = spread_radius.max(0.0) + blur_radius.max(0.0) * 1.5 + 2.0;
                let sb = LayoutRect {
                    x: wx + offset_x - expand,
                    y: wy + offset_y - expand,
                    width: tf.width + expand * 2.0,
                    height: tf.height + expand * 2.0,
                };
                if !rect_is_finite(sb) {
                    return None;
                }
                bounds = union_rects(bounds, sb);
            }
        }

        // Include any local paint op rect that extends beyond the border box (e.g. text/caret).
        for &op in self.arenas.op_slice(meta) {
            let local_r = match op {
                LocalPaintOp::FillRoundedRect { local_rect, .. }
                | LocalPaintOp::FillSnappedRect { local_rect, .. }
                | LocalPaintOp::FillRoundedRectGradient { local_rect, .. }
                | LocalPaintOp::StrokeRoundedRect { local_rect, .. }
                | LocalPaintOp::FillShape { local_rect, .. }
                | LocalPaintOp::FillShapeGradient { local_rect, .. }
                | LocalPaintOp::StrokeShape { local_rect, .. }
                | LocalPaintOp::StrokeBoxBorders { local_rect, .. }
                | LocalPaintOp::DrawFocusRing { local_rect, .. }
                | LocalPaintOp::DrawText { local_rect, .. }
                | LocalPaintOp::DrawParagraph { local_rect, .. }
                | LocalPaintOp::Plugin { local_rect, .. } => Some(local_rect),
                _ => None,
            };
            if let Some(lr) = local_r {
                let wr = LayoutRect {
                    x: wx + lr.x,
                    y: wy + lr.y,
                    width: lr.width,
                    height: lr.height,
                };
                if !rect_is_finite(wr) {
                    return None;
                }
                bounds = union_rects(bounds, wr);
            }
        }

        // Detect whether self or any ancestor has a 3D transform/perspective so we compose in 4×4
        // projective space top-down; pure 2D scenes keep the fast 6-float affine path.
        let self_ltf = self.props.local_transform(&tf);
        let mut chain_has_3d = self_ltf.is_some_and(|t| t.has_3d());
        if !chain_has_3d {
            for &anc in &ancestors[..anc_len] {
                if self.props.local_transform(&self.props.transforms[anc.index()]).is_some_and(|t| t.has_3d()) {
                    chain_has_3d = true;
                    break;
                }
            }
        }
        if chain_has_3d {
            use nativeview_tables::tables::TransformStyle;
            use nativeview_tables::transform::Mat4;
            let mut mat = Mat4::IDENTITY;
            for i in (0..anc_len).rev() {
                let ac = ancestors[i].index();
                let atf = self.props.transforms[ac];
                if let Some(ltf) = self.props.local_transform(&atf) {
                    let (awx, awy) = anc_world[i];
                    if ltf.has_transform_ops() {
                        mat = mat.mul(&ltf.to_surface_matrix_3d(awx, awy, atf.width, atf.height));
                    }
                    if ltf.transform_style != TransformStyle::Preserve3d {
                        mat = mat.flatten_z();
                    }
                    if let Some(p) = ltf.to_child_perspective_matrix(awx, awy, atf.width, atf.height) {
                        mat = mat.mul(&p);
                    }
                }
            }
            if let Some(ltf) = self_ltf && ltf.has_transform_ops() {
                mat = mat.mul(&ltf.to_surface_matrix_3d(wx, wy, tf.width, tf.height));
            }
            let (rx, ry, rw, rh) = mat.map_aabb_2d(bounds.x, bounds.y, bounds.width, bounds.height)?;
            bounds = LayoutRect { x: rx, y: ry, width: rw, height: rh };
        } else {
            // Apply self 2D transform.
            if let Some(ltf) = self_ltf {
                let m = ltf.to_surface_matrix_2d(wx, wy, tf.width, tf.height);
                bounds = map_rect_aabb(&m, bounds)?;
            }

            // Apply ancestor 2D transforms bottom-up.
            for i in 0..anc_len {
                let ac = ancestors[i].index();
                let atf = self.props.transforms[ac];
                if let Some(ltf) = self.props.local_transform(&atf) {
                    let (awx, awy) = anc_world[i];
                    let m = ltf.to_surface_matrix_2d(awx, awy, atf.width, atf.height);
                    bounds = map_rect_aabb(&m, bounds)?;
                }
            }
        }

        rect_is_finite(bounds).then_some(bounds)
    }

    /// Records `cidx`'s current world-space visual bounds into `damage`.
    #[inline]
    pub(crate) fn record_chunk_damage(&self, cidx: ChunkIdx, damage: &mut DamageRegion) {
        if damage.is_full() {
            return;
        }
        let vp = self.viewport_rect();
        match self.chunk_world_visual_bounds(cidx) {
            Some(r) => damage.add_rect(r, vp),
            None => damage.mark_full(vp),
        }
    }

    /// Records damage for a scroll container whose scroll offset changed.
    #[inline]
    pub(crate) fn record_scroll_container_damage(&self, cidx: ChunkIdx, damage: &mut DamageRegion) {
        if damage.is_full() {
            return;
        }
        let vp = self.viewport_rect();
        if self.props.clips[cidx.index()].clips_children {
            self.record_chunk_damage(cidx, damage);
        } else {
            damage.mark_full(vp);
        }
    }

    /// Records `id`'s chunk visual bounds and (when `id` has children) up to [`MAX_SUBTREE_WALK`]
    /// descendant chunks into `damage`, falling back to full-viewport damage if exceeded.
    pub(crate) fn record_subtree_damage(
        &self,
        store: &NodeStore,
        id: NodeId,
        damage: &mut DamageRegion,
    ) {
        if damage.is_full() {
            return;
        }
        let vp = self.viewport_rect();
        if id == NodeId::ROOT {
            damage.mark_full(vp);
            return;
        }
        if let Some(cidx) = self.live_chunk_idx(id) {
            self.record_chunk_damage(cidx, damage);
            if damage.is_full() {
                return;
            }
        }
        let children = store.children(id);
        if children.is_empty() {
            return;
        }
        let mut stack = [NodeId::NULL; MAX_SUBTREE_WALK];
        let mut sp = 0usize;
        let mut visited = 0usize;
        for &cid in children {
            if sp >= MAX_SUBTREE_WALK {
                damage.mark_full(vp);
                return;
            }
            stack[sp] = cid;
            sp += 1;
        }
        while sp > 0 {
            sp -= 1;
            let nid = stack[sp];
            visited += 1;
            if visited > MAX_SUBTREE_WALK {
                damage.mark_full(vp);
                return;
            }
            if let Some(cidx) = self.live_chunk_idx(nid) {
                self.record_chunk_damage(cidx, damage);
                if damage.is_full() {
                    return;
                }
            }
            for &cid in store.children(nid) {
                if sp >= MAX_SUBTREE_WALK {
                    damage.mark_full(vp);
                    return;
                }
                stack[sp] = cid;
                sp += 1;
            }
        }
    }
}
