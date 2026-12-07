//! Retained instanced 2D scene (`GpuScene2D`) with O(1) camera updates and deterministic `xxh64`
//! content fingerprinting.

use nativeview_hash::xxh64;

use crate::camera::Camera2D;
use crate::lod::LodPolicy;
use crate::primitives::{
    Aabb2D, CircleInstance, ColorRgba32, EdgeInstance, PrimitiveId, PrimitiveKind,
    RoundedRectInstance,
};
use crate::spatial::{PickHit, PickRef, SpatialGrid2D};

/// Summary of visible primitives intersecting the current camera frustum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisibleCounts {
    pub circles: usize,
    pub rects: usize,
    pub edges: usize,
}

/// Pure, domain-agnostic retained instanced 2D scene for 10k–100k interactive primitives.
///
/// - Mutating geometry (`push_*`, `update_*`, `clear`) increments [`Self::geometry_generation`].
/// - Mutating camera (`pan_by_screen`, `zoom_at`, `set_camera`, `fit_scene`) ONLY increments
///   [`Self::camera_generation`] so GPU renderers update the single 32-byte uniform buffer with
///   zero CPU geometry replay and zero vertex buffer re-upload.
#[derive(Clone, Debug)]
pub struct GpuScene2D {
    circles: Vec<CircleInstance>,
    rects: Vec<RoundedRectInstance>,
    edges: Vec<EdgeInstance>,
    camera: Camera2D,
    lod: LodPolicy,
    spatial: SpatialGrid2D,
    geometry_generation: u64,
    camera_generation: u64,
    spatial_generation: u64,
    clear_color: ColorRgba32,
}

impl Default for GpuScene2D {
    fn default() -> Self {
        Self::new(Camera2D::default())
    }
}

impl GpuScene2D {
    #[must_use]
    pub fn new(camera: Camera2D) -> Self {
        Self {
            circles: Vec::new(),
            rects: Vec::new(),
            edges: Vec::new(),
            camera,
            lod: LodPolicy::default(),
            spatial: SpatialGrid2D::new(),
            geometry_generation: 1,
            camera_generation: 1,
            spatial_generation: 0,
            clear_color: ColorRgba32::new(0.06, 0.07, 0.09, 1.0),
        }
    }

    #[inline]
    #[must_use]
    pub fn geometry_generation(&self) -> u64 {
        self.geometry_generation
    }

    #[inline]
    #[must_use]
    pub fn camera_generation(&self) -> u64 {
        self.camera_generation
    }

    #[inline]
    #[must_use]
    pub fn camera(&self) -> &Camera2D {
        &self.camera
    }

    #[inline]
    #[must_use]
    pub fn lod(&self) -> &LodPolicy {
        &self.lod
    }

    #[inline]
    pub fn set_lod(&mut self, lod: LodPolicy) {
        self.lod = lod;
    }

    #[inline]
    #[must_use]
    pub fn clear_color(&self) -> ColorRgba32 {
        self.clear_color
    }

    #[inline]
    pub fn set_clear_color(&mut self, color: ColorRgba32) {
        self.clear_color = color;
    }

    #[inline]
    pub fn set_camera(&mut self, camera: Camera2D) {
        self.camera = camera;
        self.camera_generation = self.camera_generation.wrapping_add(1);
    }

    #[inline]
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.camera.set_viewport(width, height);
        self.camera_generation = self.camera_generation.wrapping_add(1);
    }

    /// O(1) pan update (never touches geometry generation or spatial index).
    #[inline]
    pub fn pan_by_screen(&mut self, delta_px: [f32; 2]) {
        self.camera.pan_by_screen(delta_px);
        self.camera_generation = self.camera_generation.wrapping_add(1);
    }

    /// O(1) cursor-anchored zoom update (never touches geometry generation or spatial index).
    #[inline]
    pub fn zoom_at(&mut self, screen_pt: [f32; 2], factor: f32) {
        self.camera.zoom_at(screen_pt, factor);
        self.camera_generation = self.camera_generation.wrapping_add(1);
    }

    /// Fits the camera to encompass all primitives in the scene with `padding_px` margin.
    pub fn fit_scene(&mut self, padding_px: f32) -> bool {
        let Some(bounds) = self.scene_bounds() else {
            return false;
        };
        self.camera.fit_bounds(bounds, padding_px);
        self.camera_generation = self.camera_generation.wrapping_add(1);
        true
    }

    #[inline]
    #[must_use]
    pub fn circles(&self) -> &[CircleInstance] {
        &self.circles
    }

    #[inline]
    #[must_use]
    pub fn rects(&self) -> &[RoundedRectInstance] {
        &self.rects
    }

    #[inline]
    #[must_use]
    pub fn edges(&self) -> &[EdgeInstance] {
        &self.edges
    }

    #[inline]
    #[must_use]
    pub fn primitive_count(&self) -> usize {
        self.circles.len() + self.rects.len() + self.edges.len()
    }

    pub fn reserve(&mut self, circles: usize, rects: usize, edges: usize) {
        self.circles.reserve(circles);
        self.rects.reserve(rects);
        self.edges.reserve(edges);
    }

    pub fn clear(&mut self) {
        self.circles.clear();
        self.rects.clear();
        self.edges.clear();
        self.spatial.clear();
        self.bump_geometry();
    }

    #[inline]
    pub fn push_circle(&mut self, circle: CircleInstance) -> usize {
        let idx = self.circles.len();
        self.circles.push(circle);
        self.bump_geometry();
        idx
    }

    #[inline]
    pub fn push_rounded_rect(&mut self, rect: RoundedRectInstance) -> usize {
        let idx = self.rects.len();
        self.rects.push(rect);
        self.bump_geometry();
        idx
    }

    #[inline]
    pub fn push_edge(&mut self, edge: EdgeInstance) -> usize {
        let idx = self.edges.len();
        self.edges.push(edge);
        self.bump_geometry();
        idx
    }

    #[inline]
    pub fn push_line(
        &mut self,
        id: PrimitiveId,
        start: [f32; 2],
        end: [f32; 2],
        width: f32,
        color: ColorRgba32,
    ) -> usize {
        self.push_edge(EdgeInstance::line(id, start, end, width, color))
    }

    #[inline]
    pub fn push_quad_bezier(
        &mut self,
        id: PrimitiveId,
        pts: [[f32; 2]; 3],
        width: f32,
        color: ColorRgba32,
        opacity: f32,
    ) -> usize {
        self.push_edge(EdgeInstance::quad_bezier(
            id, pts[0], pts[1], pts[2], width, color, opacity,
        ))
    }

    pub fn update_circle(&mut self, idx: usize, f: impl FnOnce(&mut CircleInstance)) -> bool {
        let Some(c) = self.circles.get_mut(idx) else {
            return false;
        };
        f(c);
        self.bump_geometry();
        true
    }

    pub fn update_rounded_rect(
        &mut self,
        idx: usize,
        f: impl FnOnce(&mut RoundedRectInstance),
    ) -> bool {
        let Some(r) = self.rects.get_mut(idx) else {
            return false;
        };
        f(r);
        self.bump_geometry();
        true
    }

    pub fn update_edge(&mut self, idx: usize, f: impl FnOnce(&mut EdgeInstance)) -> bool {
        let Some(e) = self.edges.get_mut(idx) else {
            return false;
        };
        f(e);
        self.bump_geometry();
        true
    }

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

    #[inline]
    fn bump_geometry(&mut self) {
        self.geometry_generation = self.geometry_generation.wrapping_add(1);
    }
}
