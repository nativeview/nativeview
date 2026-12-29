//! Retained instanced 2D scene (`GpuScene2D`) with O(1) camera updates and deterministic `xxh64`
//! content fingerprinting.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::atlas::GlyphAtlas;
use crate::camera::Camera2D;
use crate::font::{BuiltinSdfFont, GlyphRasterizer};
use crate::labels::{
    place_labels_with_rasterizer, GlyphQuadInstance, LabelInstance, LabelPlacementConfig,
    PlacedLabel,
};
use crate::lod::LodPolicy;
use crate::primitives::{
    CircleInstance, ColorRgba32, EdgeInstance, PrimitiveId, RoundedRectInstance,
};
use crate::spatial::SpatialGrid2D;

mod query;

pub use self::query::VisibleCounts;
use self::query::{insert_painter_ordered, update_painter_ordered};

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GpuSceneId(u64);

#[inline]
fn next_scene_id() -> GpuSceneId {
    GpuSceneId(NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed))
}

/// Pure, domain-agnostic retained instanced 2D scene for 10k–100k interactive primitives.
///
/// - Mutating geometry (`push_*`, `update_*`, `clear`) increments [`Self::geometry_generation`].
/// - Mutating camera (`pan_by_screen`, `zoom_at`, `set_camera`, `fit_scene`) ONLY increments
///   [`Self::camera_generation`] so GPU renderers update the single 32-byte uniform buffer with
///   zero CPU geometry replay and zero vertex buffer re-upload.
#[derive(Debug)]
pub struct GpuScene2D {
    scene_id: GpuSceneId,
    circles: Vec<CircleInstance>,
    rects: Vec<RoundedRectInstance>,
    edges: Vec<EdgeInstance>,
    labels: Vec<LabelInstance>,
    atlas: GlyphAtlas,
    placed_labels: Vec<PlacedLabel>,
    glyph_quads: Vec<GlyphQuadInstance>,
    label_config: LabelPlacementConfig,
    camera: Camera2D,
    lod: LodPolicy,
    spatial: SpatialGrid2D,
    geometry_generation: u64,
    camera_generation: u64,
    spatial_generation: u64,
    label_generation: u64,
    glyphs_generation: u64,
    placed_camera_gen: u64,
    placed_label_gen: u64,
    clear_color: ColorRgba32,
}

impl Clone for GpuScene2D {
    fn clone(&self) -> Self {
        Self {
            scene_id: next_scene_id(),
            circles: self.circles.clone(),
            rects: self.rects.clone(),
            edges: self.edges.clone(),
            labels: self.labels.clone(),
            atlas: self.atlas.clone(),
            placed_labels: self.placed_labels.clone(),
            glyph_quads: self.glyph_quads.clone(),
            label_config: self.label_config,
            camera: self.camera,
            lod: self.lod,
            spatial: self.spatial.clone(),
            geometry_generation: self.geometry_generation,
            camera_generation: self.camera_generation,
            spatial_generation: self.spatial_generation,
            label_generation: self.label_generation,
            glyphs_generation: self.glyphs_generation,
            placed_camera_gen: self.placed_camera_gen,
            placed_label_gen: self.placed_label_gen,
            clear_color: self.clear_color,
        }
    }
}

impl Default for GpuScene2D {
    fn default() -> Self {
        Self::new(Camera2D::default())
    }
}

impl GpuScene2D {
    /// Creates an empty retained 2D scene initialized with `camera`.
    #[must_use]
    pub fn new(camera: Camera2D) -> Self {
        Self {
            scene_id: next_scene_id(),
            circles: Vec::new(),
            rects: Vec::new(),
            edges: Vec::new(),
            labels: Vec::new(),
            atlas: GlyphAtlas::default(),
            placed_labels: Vec::new(),
            glyph_quads: Vec::new(),
            label_config: LabelPlacementConfig::default(),
            camera,
            lod: LodPolicy::default(),
            spatial: SpatialGrid2D::new(),
            geometry_generation: 1,
            camera_generation: 1,
            spatial_generation: 0,
            label_generation: 1,
            glyphs_generation: 1,
            placed_camera_gen: 0,
            placed_label_gen: 0,
            clear_color: ColorRgba32::new(0.06, 0.07, 0.09, 1.0),
        }
    }

    /// Unique process-local identifier distinguishing independent [`GpuScene2D`] instances even
    /// when their `geometry_generation()` counters happen to match.
    #[inline]
    #[must_use]
    pub fn scene_id(&self) -> u64 {
        self.scene_id.0
    }

    /// Generation counter incremented whenever geometry buffers change.
    #[inline]
    #[must_use]
    pub fn geometry_generation(&self) -> u64 {
        self.geometry_generation
    }

    /// Generation counter incremented whenever camera pan, zoom, or viewport changes.
    #[inline]
    #[must_use]
    pub fn camera_generation(&self) -> u64 {
        self.camera_generation
    }

    /// Returns the active [`Camera2D`].
    #[inline]
    #[must_use]
    pub fn camera(&self) -> &Camera2D {
        &self.camera
    }

    /// Returns the active [`LodPolicy`].
    #[inline]
    #[must_use]
    pub fn lod(&self) -> &LodPolicy {
        &self.lod
    }

    /// Replaces the [`LodPolicy`] and invalidates placed labels.
    #[inline]
    pub fn set_lod(&mut self, lod: LodPolicy) {
        self.lod = lod;
        self.label_generation = self.label_generation.wrapping_add(1);
    }

    /// Returns the active [`LabelPlacementConfig`].
    #[inline]
    #[must_use]
    pub fn label_config(&self) -> &LabelPlacementConfig {
        &self.label_config
    }

    /// Replaces the [`LabelPlacementConfig`] and invalidates placed labels.
    #[inline]
    pub fn set_label_config(&mut self, config: LabelPlacementConfig) {
        self.label_config = config;
        self.label_generation = self.label_generation.wrapping_add(1);
    }

    /// Generation counter incremented whenever packed [`GlyphQuadInstance`]s change.
    #[inline]
    #[must_use]
    pub fn glyphs_generation(&self) -> u64 {
        self.glyphs_generation
    }

    /// Retained CPU [`LabelInstance`] slice.
    #[inline]
    #[must_use]
    pub fn labels(&self) -> &[LabelInstance] {
        &self.labels
    }

    /// Labels accepted during the most recent layout pass.
    #[inline]
    #[must_use]
    pub fn placed_labels(&self) -> &[PlacedLabel] {
        &self.placed_labels
    }

    /// Packed GPU glyph quads produced by the most recent label layout pass.
    #[inline]
    #[must_use]
    pub fn glyph_quads(&self) -> &[GlyphQuadInstance] {
        &self.glyph_quads
    }

    /// Shared R8/SDF [`GlyphAtlas`] backing rendered labels.
    #[inline]
    #[must_use]
    pub fn atlas(&self) -> &GlyphAtlas {
        &self.atlas
    }

    /// Mutable access to the shared R8/SDF [`GlyphAtlas`].
    #[inline]
    pub fn atlas_mut(&mut self) -> &mut GlyphAtlas {
        &mut self.atlas
    }

    /// Background clear color used by GPU render passes.
    #[inline]
    #[must_use]
    pub fn clear_color(&self) -> ColorRgba32 {
        self.clear_color
    }

    /// Sets the background clear color.
    #[inline]
    pub fn set_clear_color(&mut self, color: ColorRgba32) {
        self.clear_color = color;
    }

    /// Replaces the active [`Camera2D`] (O(1) camera-only update).
    #[inline]
    pub fn set_camera(&mut self, camera: Camera2D) {
        self.camera = camera;
        self.camera_generation = self.camera_generation.wrapping_add(1);
    }

    /// Resizes the camera viewport in pixels (O(1) camera-only update).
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

    /// Retained [`CircleInstance`] buffer.
    #[inline]
    #[must_use]
    pub fn circles(&self) -> &[CircleInstance] {
        &self.circles
    }

    /// Retained [`RoundedRectInstance`] buffer.
    #[inline]
    #[must_use]
    pub fn rects(&self) -> &[RoundedRectInstance] {
        &self.rects
    }

    /// Retained [`EdgeInstance`] buffer.
    #[inline]
    #[must_use]
    pub fn edges(&self) -> &[EdgeInstance] {
        &self.edges
    }

    /// Total count of circles, rounded rectangles, and edges currently in the scene.
    #[inline]
    #[must_use]
    pub fn primitive_count(&self) -> usize {
        self.circles.len() + self.rects.len() + self.edges.len()
    }

    /// Preallocates capacity for circles, rounded rectangles, and edges.
    pub fn reserve(&mut self, circles: usize, rects: usize, edges: usize) {
        self.circles.reserve(circles);
        self.rects.reserve(rects);
        self.edges.reserve(edges);
    }

    /// Clears all primitives, labels, glyph quads, and the spatial index.
    pub fn clear(&mut self) {
        self.circles.clear();
        self.rects.clear();
        self.edges.clear();
        self.labels.clear();
        self.placed_labels.clear();
        self.glyph_quads.clear();
        self.spatial.clear();
        self.bump_geometry();
        self.label_generation = self.label_generation.wrapping_add(1);
        self.glyphs_generation = self.glyphs_generation.wrapping_add(1);
    }

    /// Clears all labels and packed glyph quads while keeping geometry intact.
    pub fn clear_labels(&mut self) {
        self.labels.clear();
        self.placed_labels.clear();
        self.glyph_quads.clear();
        self.label_generation = self.label_generation.wrapping_add(1);
        self.glyphs_generation = self.glyphs_generation.wrapping_add(1);
    }

    /// Appends a [`LabelInstance`] and returns its index.
    #[inline]
    pub fn push_label(&mut self, label: LabelInstance) -> usize {
        let idx = self.labels.len();
        self.labels.push(label);
        self.label_generation = self.label_generation.wrapping_add(1);
        idx
    }

    /// Mutates the label at `idx` in place, returning `false` if out of bounds.
    pub fn update_label(&mut self, idx: usize, f: impl FnOnce(&mut LabelInstance)) -> bool {
        let Some(lbl) = self.labels.get_mut(idx) else {
            return false;
        };
        f(lbl);
        self.label_generation = self.label_generation.wrapping_add(1);
        true
    }

    /// Runs greedy non-overlapping label placement using [`BuiltinSdfFont`], populating
    /// [`Self::placed_labels`] and [`Self::glyph_quads`]. Returns the count of placed labels.
    pub fn layout_labels(&mut self) -> usize {
        self.layout_labels_with(&BuiltinSdfFont)
    }

    /// Runs greedy non-overlapping label placement using a custom [`GlyphRasterizer`].
    pub fn layout_labels_with(&mut self, rasterizer: &dyn GlyphRasterizer) -> usize {
        place_labels_with_rasterizer(
            &self.labels,
            &self.camera,
            &self.lod,
            &self.label_config,
            &mut self.atlas,
            rasterizer,
            (&mut self.placed_labels, &mut self.glyph_quads),
        );
        self.placed_camera_gen = self.camera_generation;
        self.placed_label_gen = self.label_generation;
        self.glyphs_generation = self.glyphs_generation.wrapping_add(1);
        self.placed_labels.len()
    }

    /// Lazily runs [`Self::layout_labels`] only when camera, LOD, config, or labels changed since
    /// the last layout pass. Returns `true` if a layout pass ran.
    pub fn ensure_label_layout(&mut self) -> bool {
        if self.placed_camera_gen == self.camera_generation
            && self.placed_label_gen == self.label_generation
        {
            return false;
        }
        let _ = self.layout_labels();
        true
    }

    /// Inserts a [`CircleInstance`] in painter (`z_order`) order and returns its buffer index.
    #[inline]
    pub fn push_circle(&mut self, circle: CircleInstance) -> usize {
        let z = circle.z_order;
        let idx = insert_painter_ordered(&mut self.circles, circle, z, |c| c.z_order);
        self.bump_geometry();
        idx
    }

    /// Inserts a [`RoundedRectInstance`] in painter (`z_order`) order and returns its buffer index.
    #[inline]
    pub fn push_rounded_rect(&mut self, rect: RoundedRectInstance) -> usize {
        let z = rect.z_order;
        let idx = insert_painter_ordered(&mut self.rects, rect, z, |r| r.z_order);
        self.bump_geometry();
        idx
    }

    /// Inserts an [`EdgeInstance`] in painter (`z_order`) order and returns its buffer index.
    #[inline]
    pub fn push_edge(&mut self, edge: EdgeInstance) -> usize {
        let z = edge.z_order;
        let idx = insert_painter_ordered(&mut self.edges, edge, z, |e| e.z_order);
        self.bump_geometry();
        idx
    }

    /// Appends a straight line edge from `start` to `end` and returns its buffer index.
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

    /// Appends a quadratic Bézier edge defined by `pts = [p0, p1, p2]` and returns its index.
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

    /// Mutates the circle at `idx`, re-sorting it if `z_order` changed; `false` if out of bounds.
    pub fn update_circle(&mut self, idx: usize, f: impl FnOnce(&mut CircleInstance)) -> bool {
        if !update_painter_ordered(&mut self.circles, idx, f, |c| c.z_order) {
            return false;
        }
        self.bump_geometry();
        true
    }

    /// Mutates the rect at `idx`, re-sorting it if `z_order` changed; `false` if out of bounds.
    pub fn update_rounded_rect(
        &mut self,
        idx: usize,
        f: impl FnOnce(&mut RoundedRectInstance),
    ) -> bool {
        if !update_painter_ordered(&mut self.rects, idx, f, |r| r.z_order) {
            return false;
        }
        self.bump_geometry();
        true
    }

    /// Mutates the edge at `idx`, re-sorting it if `z_order` changed; `false` if out of bounds.
    pub fn update_edge(&mut self, idx: usize, f: impl FnOnce(&mut EdgeInstance)) -> bool {
        if !update_painter_ordered(&mut self.edges, idx, f, |e| e.z_order) {
            return false;
        }
        self.bump_geometry();
        true
    }

    #[inline]
    fn bump_geometry(&mut self) {
        self.geometry_generation = self.geometry_generation.wrapping_add(1);
    }
}
