//! Deterministic pure-Rust CSR spatial hash grid for O(1) hover/click picking and frustum culling.

use crate::primitives::{
    dist_to_quad_bezier, sdf_circle, sdf_rounded_rect, Aabb2D, CircleInstance, EdgeInstance,
    PrimitiveId, PrimitiveKind, RoundedRectInstance,
};

/// Reference to one primitive stored in [`SpatialGrid2D`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PickRef {
    /// Which primitive buffer holds this entry.
    pub kind: PrimitiveKind,
    /// Dense 0-based index within that primitive buffer.
    pub index: u32,
    /// Application-assigned [`PrimitiveId`].
    pub id: PrimitiveId,
}

/// Closest / top-most primitive returned by [`SpatialGrid2D::pick_point`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickHit {
    /// Which primitive buffer holds the hit primitive.
    pub kind: PrimitiveKind,
    /// Dense 0-based index within that primitive buffer.
    pub index: u32,
    /// Application-assigned [`PrimitiveId`].
    pub id: PrimitiveId,
    /// Signed distance (`<= 0` means strictly inside the primitive, `0..=hit_slop` within margin).
    pub distance: f32,
    /// Depth tie-breaker of the matched primitive.
    pub z_order: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CellKey(i32, i32);

/// Flat CSR uniform spatial hash grid supporting 10k–100k primitives with minimal heap overhead.
#[derive(Clone, Debug, Default)]
pub struct SpatialGrid2D {
    cell_size: f32,
    inv_cell: f32,
    /// Sorted unique non-empty grid cells.
    cells: Vec<CellKey>,
    /// CSR offsets into `entries` (`offsets.len() == cells.len() + 1`).
    offsets: Vec<u32>,
    /// Packed primitive references grouped by cell.
    entries: Vec<PickRef>,
    /// Primitives spanning more than `MAX_CELLS_PER_PRIM` cells (e.g., giant background frames or
    /// long cross-canvas edges) are checked directly to keep grid memory O(N).
    overflow: Vec<PickRef>,
}

const MAX_CELLS_PER_PRIM: i64 = 64;

impl SpatialGrid2D {
    /// Creates an empty spatial hash grid.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// World-space side length of one hash cell (`0.0` when empty).
    #[inline]
    #[must_use]
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// Returns `true` when no primitives are indexed.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.overflow.is_empty()
    }

    /// Removes all indexed cells and overflow entries.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.offsets.clear();
        self.entries.clear();
        self.overflow.clear();
        self.cell_size = 0.0;
        self.inv_cell = 0.0;
    }

    /// Rebuilds the spatial grid in one deterministic O(N log N) pass over all primitives.
    pub fn rebuild(
        &mut self,
        circles: &[CircleInstance],
        rects: &[RoundedRectInstance],
        edges: &[EdgeInstance],
    ) {
        self.clear();
        let total = circles.len() + rects.len() + edges.len();
        if total == 0 {
            return;
        }

        // Choose cell size from median-like average extent clamped to a sane range.
        let mut sum_ext = 0.0f64;
        for c in circles {
            let b = c.bounds();
            sum_ext += f64::from(b.width().max(b.height()));
        }
        for r in rects {
            let b = r.bounds();
            sum_ext += f64::from(b.width().max(b.height()));
        }
        for e in edges {
            let b = e.bounds();
            sum_ext += f64::from(b.width().max(b.height()));
        }
        let avg_ext = (sum_ext / (total as f64)) as f32;
        self.cell_size = (avg_ext * 2.0).clamp(4.0, 2048.0);
        self.inv_cell = 1.0 / self.cell_size;

        let mut pairs: Vec<(CellKey, PickRef)> = Vec::with_capacity(total * 2);

        for (i, c) in circles.iter().enumerate() {
            let pref = PickRef {
                kind: PrimitiveKind::Circle,
                index: i as u32,
                id: PrimitiveId(c.id),
            };
            self.insert_bounds(c.bounds(), pref, &mut pairs);
        }
        for (i, r) in rects.iter().enumerate() {
            let pref = PickRef {
                kind: PrimitiveKind::RoundedRect,
                index: i as u32,
                id: PrimitiveId(r.id),
            };
            self.insert_bounds(r.bounds(), pref, &mut pairs);
        }
        for (i, e) in edges.iter().enumerate() {
            let pref = PickRef {
                kind: PrimitiveKind::Edge,
                index: i as u32,
                id: PrimitiveId(e.id),
            };
            self.insert_bounds(e.bounds(), pref, &mut pairs);
        }

        pairs.sort_unstable_by_key(|(k, _)| *k);

        self.cells.reserve(pairs.len() / 2 + 1);
        self.offsets.reserve(pairs.len() / 2 + 2);
        self.entries.reserve(pairs.len());

        let mut i = 0usize;
        while i < pairs.len() {
            let key = pairs[i].0;
            self.cells.push(key);
            self.offsets.push(self.entries.len() as u32);
            while i < pairs.len() && pairs[i].0 == key {
                self.entries.push(pairs[i].1);
                i += 1;
            }
        }
        self.offsets.push(self.entries.len() as u32);
    }

    fn cell_coord(&self, v: f32) -> i32 {
        (v * self.inv_cell).floor().clamp(-1_000_000.0, 1_000_000.0) as i32
    }

    fn insert_bounds(
        &mut self,
        bounds: Aabb2D,
        pref: PickRef,
        pairs: &mut Vec<(CellKey, PickRef)>,
    ) {
        let min_x = self.cell_coord(bounds.min[0]);
        let max_x = self.cell_coord(bounds.max[0]);
        let min_y = self.cell_coord(bounds.min[1]);
        let max_y = self.cell_coord(bounds.max[1]);
        let span_x = i64::from(max_x) - i64::from(min_x) + 1;
        let span_y = i64::from(max_y) - i64::from(min_y) + 1;
        if span_x <= 0 || span_y <= 0 || span_x.saturating_mul(span_y) > MAX_CELLS_PER_PRIM {
            self.overflow.push(pref);
            return;
        }
        for cy in min_y..=max_y {
            for cx in min_x..=max_x {
                pairs.push((CellKey(cx, cy), pref));
            }
        }
    }

    fn cell_slice(&self, key: CellKey) -> &[PickRef] {
        match self.cells.binary_search(&key) {
            Ok(idx) => {
                let start = self.offsets[idx] as usize;
                let end = self.offsets[idx + 1] as usize;
                &self.entries[start..end]
            }
            Err(_) => &[],
        }
    }

    /// Queries all candidate primitives whose cell intersects `rect` (may contain duplicates across
    /// cells; call `dedup` or use [`Self::query_aabb_unique`] for unique results).
    pub fn query_aabb_unique(
        &self,
        rect: Aabb2D,
        circles: &[CircleInstance],
        rects: &[RoundedRectInstance],
        edges: &[EdgeInstance],
        out: &mut Vec<PickRef>,
    ) {
        out.clear();
        if self.is_empty() {
            return;
        }
        let min_x = self.cell_coord(rect.min[0]);
        let max_x = self.cell_coord(rect.max[0]);
        let min_y = self.cell_coord(rect.min[1]);
        let max_y = self.cell_coord(rect.max[1]);

        let span_x = i64::from(max_x) - i64::from(min_x) + 1;
        let span_y = i64::from(max_y) - i64::from(min_y) + 1;
        let grid_cells = span_x.saturating_mul(span_y);

        // If the query spans more cells than exist in the grid, iterate cells directly.
        if grid_cells > (self.cells.len() as i64) * 2 {
            for (idx, &key) in self.cells.iter().enumerate() {
                if key.0 >= min_x && key.0 <= max_x && key.1 >= min_y && key.1 <= max_y {
                    let start = self.offsets[idx] as usize;
                    let end = self.offsets[idx + 1] as usize;
                    out.extend_from_slice(&self.entries[start..end]);
                }
            }
        } else {
            for cy in min_y..=max_y {
                for cx in min_x..=max_x {
                    out.extend_from_slice(self.cell_slice(CellKey(cx, cy)));
                }
            }
        }
        out.extend_from_slice(&self.overflow);
        out.sort_unstable_by_key(|r| (kind_rank(r.kind), r.index));
        out.dedup();
        out.retain(|r| match r.kind {
            PrimitiveKind::Circle => circles
                .get(r.index as usize)
                .is_some_and(|c| c.bounds().intersects(rect)),
            PrimitiveKind::RoundedRect => rects
                .get(r.index as usize)
                .is_some_and(|rr| rr.bounds().intersects(rect)),
            PrimitiveKind::Edge => edges
                .get(r.index as usize)
                .is_some_and(|e| e.bounds().intersects(rect)),
        });
    }

    /// Picks the top-most primitive at `world_pt` within `hit_slop` world units using exact SDFs.
    ///
    /// Priority: higher `z_order` wins; ties prefer circles > rounded rects > edges, then smaller
    /// signed distance, then higher index (later drawn on top).
    #[must_use]
    pub fn pick_point(
        &self,
        world_pt: [f32; 2],
        hit_slop: f32,
        circles: &[CircleInstance],
        rects: &[RoundedRectInstance],
        edges: &[EdgeInstance],
    ) -> Option<PickHit> {
        if self.is_empty() {
            return None;
        }
        let slop = hit_slop.max(0.0);
        let min_x = self.cell_coord(world_pt[0] - slop);
        let max_x = self.cell_coord(world_pt[0] + slop);
        let min_y = self.cell_coord(world_pt[1] - slop);
        let max_y = self.cell_coord(world_pt[1] + slop);

        let mut best: Option<PickHit> = None;
        let mut test = |pref: PickRef| {
            let hit = evaluate_pick(pref, world_pt, slop, circles, rects, edges);
            if let Some(cand) = hit {
                best = Some(match best {
                    None => cand,
                    Some(prev) => pick_winner(prev, cand),
                });
            }
        };

        for cy in min_y..=max_y {
            for cx in min_x..=max_x {
                for &pref in self.cell_slice(CellKey(cx, cy)) {
                    test(pref);
                }
            }
        }
        for &pref in &self.overflow {
            test(pref);
        }
        best
    }
}

#[inline]
const fn kind_rank(kind: PrimitiveKind) -> u8 {
    kind as u8
}

fn evaluate_pick(
    pref: PickRef,
    pt: [f32; 2],
    slop: f32,
    circles: &[CircleInstance],
    rects: &[RoundedRectInstance],
    edges: &[EdgeInstance],
) -> Option<PickHit> {
    match pref.kind {
        PrimitiveKind::Circle => {
            let c = circles.get(pref.index as usize)?;
            let d = sdf_circle(pt, c);
            (d <= slop).then_some(PickHit {
                kind: pref.kind,
                index: pref.index,
                id: PrimitiveId(c.id),
                distance: d,
                z_order: c.z_order,
            })
        }
        PrimitiveKind::RoundedRect => {
            let r = rects.get(pref.index as usize)?;
            let d = sdf_rounded_rect(pt, r);
            (d <= slop).then_some(PickHit {
                kind: pref.kind,
                index: pref.index,
                id: PrimitiveId(r.id),
                distance: d,
                z_order: r.z_order,
            })
        }
        PrimitiveKind::Edge => {
            let e = edges.get(pref.index as usize)?;
            if e.opacity <= 0.0 {
                return None;
            }
            let d = dist_to_quad_bezier(pt, e.p0, e.p1, e.p2) - 0.5 * e.width;
            (d <= slop).then_some(PickHit {
                kind: pref.kind,
                index: pref.index,
                id: PrimitiveId(e.id),
                distance: d,
                z_order: e.z_order,
            })
        }
    }
}

fn pick_winner(a: PickHit, b: PickHit) -> PickHit {
    if b.z_order > a.z_order {
        return b;
    }
    if b.z_order < a.z_order {
        return a;
    }
    let ra = kind_rank(a.kind);
    let rb = kind_rank(b.kind);
    if rb > ra {
        return b;
    }
    if rb < ra {
        return a;
    }
    if b.distance < a.distance - 1e-4 {
        return b;
    }
    if a.distance < b.distance - 1e-4 {
        return a;
    }
    if b.index >= a.index { b } else { a }
}
