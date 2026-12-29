//! Spatial picking, frustum culling, bounds, content digest, and painter-order helpers for
//! [`GpuScene2D`].

use nativeview_hash::xxh64;

use crate::primitives::{Aabb2D, PrimitiveKind};
use crate::spatial::{PickHit, PickRef};

use super::GpuScene2D;

/// Summary of visible primitives intersecting the current camera frustum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisibleCounts {
    /// Visible circle instances passing frustum and LOD checks.
    pub circles: usize,
    /// Visible rounded-rectangle instances passing frustum and LOD checks.
    pub rects: usize,
    /// Visible edge instances passing frustum and LOD checks.
    pub edges: usize,
}

impl GpuScene2D {
    /// Rebuilds the CPU spatial index if geometry changed since the last build.
    pub fn ensure_spatial_index(&mut self) {
        if self.spatial_generation != self.geometry_generation {
            self.spatial.rebuild(&self.circles, &self.rects, &self.edges);
            self.spatial_generation = self.geometry_generation;
        }
    }

    /// Picks the top-most primitive at a world coordinate within `hit_slop_world`.
    pub fn pick_world(&mut self, world_pt: [f32; 2], hit_slop_world: f32) -> Option<PickHit> {
        self.ensure_spatial_index();
        self.spatial
            .pick_point(world_pt, hit_slop_world, &self.circles, &self.rects, &self.edges)
    }

    /// Picks the top-most primitive at a screen pixel coordinate within `hit_slop_px`.
    pub fn pick_screen(&mut self, screen_pt: [f32; 2], hit_slop_px: f32) -> Option<PickHit> {
        let world_pt = self.camera.screen_to_world(screen_pt);
        let slop_world = hit_slop_px.max(0.0) / self.camera.zoom.max(self.camera.min_zoom);
        self.pick_world(world_pt, slop_world)
    }

    /// Collects all unique primitives intersecting the current camera frustum (and passing LOD).
    pub fn cull_visible(&mut self, out: &mut Vec<PickRef>) -> VisibleCounts {
        self.ensure_spatial_index();
        let frustum = self.camera.visible_bounds();
        self.spatial
            .query_aabb_unique(frustum, &self.circles, &self.rects, &self.edges, out);
        let zoom = self.camera.zoom;
        let lod = self.lod;
        let circles = &self.circles;
        let rects = &self.rects;
        let edges = &self.edges;
        let mut counts = VisibleCounts::default();
        out.retain(|r| match r.kind {
            PrimitiveKind::Circle => {
                let keep = circles
                    .get(r.index as usize)
                    .is_some_and(|c| lod.circle_visible(c.radius, c.lod_min_px, zoom));
                if keep {
                    counts.circles += 1;
                }
                keep
            }
            PrimitiveKind::RoundedRect => {
                let keep = rects
                    .get(r.index as usize)
                    .is_some_and(|rr| lod.rect_visible(rr.size, zoom));
                if keep {
                    counts.rects += 1;
                }
                keep
            }
            PrimitiveKind::Edge => {
                let keep = edges
                    .get(r.index as usize)
                    .is_some_and(|e| lod.edge_opacity(e.opacity, e.width, e.lod_min_px, zoom) > 0.0);
                if keep {
                    counts.edges += 1;
                }
                keep
            }
        });
        counts
    }

    /// Computes the union world-space AABB of all primitives in the scene (`None` if empty).
    #[must_use]
    pub fn scene_bounds(&self) -> Option<Aabb2D> {
        let mut acc: Option<Aabb2D> = None;
        let mut add = |b: Aabb2D| {
            acc = Some(match acc {
                None => b,
                Some(prev) => prev.union(b),
            });
        };
        for c in &self.circles {
            add(c.bounds());
        }
        for r in &self.rects {
            add(r.bounds());
        }
        for e in &self.edges {
            add(e.bounds());
        }
        acc
    }

    /// Computes a deterministic 64-bit `XXH64` content digest of all retained geometry buffers.
    #[must_use]
    pub fn geometry_digest(&self) -> u64 {
        let h_circles = xxh64(bytemuck::cast_slice(&self.circles), 0x4750_5543_0000_0001);
        let h_rects = xxh64(bytemuck::cast_slice(&self.rects), h_circles);
        xxh64(bytemuck::cast_slice(&self.edges), h_rects)
    }
}

/// Inserts `item` after every element whose `z_order` is `<= z` and returns its index.
///
/// Every buffer of [`GpuScene2D`] is kept in painter order: renderers draw instances in buffer
/// order without a depth buffer, so a higher `z_order` paints on top and equal `z_order` keeps
/// insertion order. Pushing in non-decreasing `z_order` appends in O(1); an out-of-order push
/// shifts the later elements, which invalidates their previously returned indices.
pub(super) fn insert_painter_ordered<T>(
    buf: &mut Vec<T>,
    item: T,
    z: f32,
    z_of: impl Fn(&T) -> f32,
) -> usize {
    let idx = if buf.last().is_none_or(|last| z_of(last).total_cmp(&z).is_le()) {
        buf.len()
    } else {
        buf.partition_point(|e| z_of(e).total_cmp(&z).is_le())
    };
    buf.insert(idx, item);
    idx
}

/// Applies `f` to `buf[idx]` and, if it changed `z_order`, moves it back into painter order
/// (see [`insert_painter_ordered`]). Returns `false` if `idx` is out of bounds.
pub(super) fn update_painter_ordered<T>(
    buf: &mut Vec<T>,
    idx: usize,
    f: impl FnOnce(&mut T),
    z_of: impl Fn(&T) -> f32,
) -> bool {
    let Some(item) = buf.get_mut(idx) else {
        return false;
    };
    let before = z_of(item);
    f(item);
    let after = z_of(item);
    if before.to_bits() != after.to_bits() {
        let item = buf.remove(idx);
        let _ = insert_painter_ordered(buf, item, after, &z_of);
    }
    true
}
