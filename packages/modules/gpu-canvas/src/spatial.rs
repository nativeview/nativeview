//! Deterministic pure-Rust CSR spatial hash grid for O(1) hover/click picking and frustum culling.
//!
//! Backed by the shared generic [`nativeview_layout::SpatialGrid2D`].

use nativeview_layout::SpatialGrid2D as CoreSpatialGrid2D;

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

/// Flat CSR uniform spatial hash grid supporting 10k–100k primitives with minimal heap overhead.
#[derive(Clone, Debug, Default)]
pub struct SpatialGrid2D {
    inner: CoreSpatialGrid2D<PickRef>,
}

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
        self.inner.cell_size()
    }

    /// Returns `true` when no primitives are indexed.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Removes all indexed cells and overflow entries.
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// Rebuilds the spatial grid in one deterministic O(N log N) pass over all primitives.
    pub fn rebuild(
        &mut self,
        circles: &[CircleInstance],
        rects: &[RoundedRectInstance],
        edges: &[EdgeInstance],
    ) {
        let circle_iter = circles.iter().enumerate().map(|(i, c)| {
            let b = c.bounds();
            (
                (b.min[0], b.min[1], b.max[0], b.max[1]),
                PickRef {
                    kind: PrimitiveKind::Circle,
                    index: i as u32,
                    id: PrimitiveId(c.id),
                },
            )
        });
        let rect_iter = rects.iter().enumerate().map(|(i, r)| {
            let b = r.bounds();
            (
                (b.min[0], b.min[1], b.max[0], b.max[1]),
                PickRef {
                    kind: PrimitiveKind::RoundedRect,
                    index: i as u32,
                    id: PrimitiveId(r.id),
                },
            )
        });
        let edge_iter = edges.iter().enumerate().map(|(i, e)| {
            let b = e.bounds();
            (
                (b.min[0], b.min[1], b.max[0], b.max[1]),
                PickRef {
                    kind: PrimitiveKind::Edge,
                    index: i as u32,
                    id: PrimitiveId(e.id),
                },
            )
        });
        self.inner
            .rebuild_from_iter(circle_iter.chain(rect_iter).chain(edge_iter));
    }

    /// Queries all unique primitives whose bounds intersect `rect`.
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
        self.inner
            .for_each_in_rect(rect.min[0], rect.min[1], rect.max[0], rect.max[1], |pref| {
                out.push(pref);
            });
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
        let mut best: Option<PickHit> = None;
        self.inner.for_each_in_rect(
            world_pt[0] - slop,
            world_pt[1] - slop,
            world_pt[0] + slop,
            world_pt[1] + slop,
            |pref| {
                if let Some(cand) = evaluate_pick(pref, world_pt, slop, circles, rects, edges) {
                    best = Some(match best {
                        None => cand,
                        Some(prev) => pick_winner(prev, cand),
                    });
                }
            },
        );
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
