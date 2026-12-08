//! Retained [`GpuScene2D`] state controller, O(1) camera actions, spatial picking, frustum
//! culling, and telemetry snapshot helpers shared across Skia desktop and Web/WASM.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

use nativeview_gpu_canvas::{
    Camera2D, ColorRgba32, GlyphRasterizer, GpuScene2D, LabelPlacementConfig, LodPolicy, PickHit,
    PickRef, PlacedLabel, PrimitiveId, PrimitiveKind, VisibleCounts,
};

use crate::presets::{populate_chip_topology, populate_cluster_network, populate_stress_1k};

/// Logical viewport width in pixels.
pub const VIEWPORT_WIDTH: f32 = 730.0;
/// Logical viewport height in pixels.
pub const VIEWPORT_HEIGHT: f32 = 340.0;

/// Built-in 2D GPU canvas scene presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePreset {
    ClusterNetwork,
    ChipTopology,
    Stress1k,
}

impl ScenePreset {
    pub const ALL: [Self; 3] = [Self::ClusterNetwork, Self::ChipTopology, Self::Stress1k];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ClusterNetwork => "Cluster Network",
            Self::ChipTopology => "Chip Topology",
            Self::Stress1k => "Stress 1k",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::ClusterNetwork => "preset-btn-cluster",
            Self::ChipTopology => "preset-btn-chip",
            Self::Stress1k => "preset-btn-stress",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::ClusterNetwork => {
                "4 service zones, curved Bezier traffic links, SDF nodes, and priority-placed labels"
            }
            Self::ChipTopology => {
                "Accelerator die floorplan with IP blocks, crossbar Bezier buses, and ring routers"
            }
            Self::Stress1k => {
                "1,050 retained SDF primitives exercising frustum culling, LOD thresholds, and greedy labels"
            }
        }
    }
}

/// Summary of the most recent [`SpatialGrid2D`] hit-test pick.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedInfo {
    pub id: PrimitiveId,
    pub kind: PrimitiveKind,
    pub distance: f32,
    pub world_pos: [f32; 2],
    pub name: String,
}

impl PickedInfo {
    #[must_use]
    pub const fn kind_label(&self) -> &'static str {
        match self.kind {
            PrimitiveKind::Circle => "Circle",
            PrimitiveKind::RoundedRect => "Rect",
            PrimitiveKind::Edge => "Edge",
        }
    }
}

/// Positioned label info extracted from `GpuScene2D::placed_labels()` for Web overlay rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedLabelView {
    pub key: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub font_size_px: f32,
    pub color: [f32; 4],
    pub priority: i32,
}

/// Immutable telemetry snapshot displayed by the showcase UI badges and status strip.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneTelemetry {
    pub preset: ScenePreset,
    pub circles: usize,
    pub rects: usize,
    pub edges: usize,
    pub total_primitives: usize,
    pub visible: VisibleCounts,
    pub geometry_generation: u64,
    pub camera_generation: u64,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub placed_labels: usize,
    pub total_labels: usize,
    pub glyph_quads: usize,
    pub atlas_glyphs: usize,
    pub lod_labels_active: bool,
    pub lod_bundles_active: bool,
    pub geometry_digest: u64,
    pub picked: Option<PickedInfo>,
}

impl SceneTelemetry {
    #[must_use]
    pub const fn visible_total(&self) -> usize {
        self.visible.circles + self.visible.rects + self.visible.edges
    }
}

/// Owns the retained [`GpuScene2D`] so camera moves mutate only [`Camera2D`] in O(1) without
/// bumping `geometry_generation()`.
pub struct SceneController {
    scene_id: u64,
    preset: ScenePreset,
    scene: GpuScene2D,
    names: HashMap<u32, String>,
    probe_points: Vec<[f32; 2]>,
    probe_cursor: usize,
    picked: Option<PickedInfo>,
    visible_scratch: Vec<PickRef>,
    last_visible: VisibleCounts,
    frames_rendered: u64,
    geometry_uploads: u64,
}

impl SceneController {
    /// Creates a new controller initialized with [`ScenePreset::ClusterNetwork`].
    #[must_use]
    pub fn new() -> Self {
        let mut scene = GpuScene2D::new(Camera2D::new([VIEWPORT_WIDTH, VIEWPORT_HEIGHT]));
        scene.set_clear_color(ColorRgba32::from_hex(0x0B1120, 1.0));
        scene.set_lod(LodPolicy {
            min_circle_diameter_px: 0.75,
            min_rect_extent_px: 1.5,
            edge_fade_start_px: 0.65,
            edge_fade_end_px: 0.15,
            bundle_zoom_threshold: 0.45,
            label_zoom_threshold: 0.78,
        });
        scene.set_label_config(LabelPlacementConfig {
            max_labels: 96,
            padding_px: 5.0,
            cell_size_px: 64.0,
            always_show_priority: 280,
        });

        let mut ctrl = Self {
            scene_id: NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed),
            preset: ScenePreset::ClusterNetwork,
            scene,
            names: HashMap::new(),
            probe_points: Vec::new(),
            probe_cursor: 0,
            picked: None,
            visible_scratch: Vec::with_capacity(1200),
            last_visible: VisibleCounts::default(),
            frames_rendered: 0,
            geometry_uploads: 0,
        };
        ctrl.load_preset(ScenePreset::ClusterNetwork);
        ctrl
    }

    #[inline]
    #[must_use]
    pub const fn scene_id(&self) -> u64 {
        self.scene_id
    }

    /// Records one published desktop frame and returns this controller's `(frames_rendered, geometry_uploads)`.
    #[inline]
    pub fn record_published_frame(&mut self, geometry_uploaded: bool) -> (u64, u64) {
        self.frames_rendered += 1;
        if geometry_uploaded {
            self.geometry_uploads += 1;
        }
        (self.frames_rendered, self.geometry_uploads)
    }

    #[inline]
    #[must_use]
    pub fn preset(&self) -> ScenePreset {
        self.preset
    }

    #[inline]
    #[must_use]
    pub fn scene(&self) -> &GpuScene2D {
        &self.scene
    }

    #[inline]
    #[must_use]
    pub fn picked(&self) -> Option<&PickedInfo> {
        self.picked.as_ref()
    }

    #[inline]
    #[must_use]
    pub fn visible_refs(&self) -> &[PickRef] {
        &self.visible_scratch
    }

    /// Rebuilds the retained scene geometry for `preset` (increments `geometry_generation()`).
    pub fn load_preset(&mut self, preset: ScenePreset) {
        self.preset = preset;
        self.names.clear();
        self.probe_points.clear();
        self.probe_cursor = 0;
        self.picked = None;
        self.scene.clear();

        match preset {
            ScenePreset::ClusterNetwork => {
                populate_cluster_network(&mut self.scene, &mut self.names, &mut self.probe_points);
            }
            ScenePreset::ChipTopology => {
                populate_chip_topology(&mut self.scene, &mut self.names, &mut self.probe_points);
            }
            ScenePreset::Stress1k => {
                populate_stress_1k(&mut self.scene, &mut self.names, &mut self.probe_points);
            }
        }

        let _ = self.scene.fit_scene(28.0);
        self.scene.ensure_spatial_index();
        self.refresh_visibility_and_labels(None);
    }

    /// O(1) zoom around the viewport center (never touches `geometry_generation()`).
    pub fn zoom_center(&mut self, factor: f32) {
        self.scene
            .zoom_at([VIEWPORT_WIDTH * 0.5, VIEWPORT_HEIGHT * 0.5], factor);
        self.refresh_visibility_and_labels(None);
    }

    /// O(1) screen-space pan (never touches `geometry_generation()`).
    pub fn pan_screen(&mut self, delta_px: [f32; 2]) {
        self.scene.pan_by_screen(delta_px);
        self.refresh_visibility_and_labels(None);
    }

    /// O(1) camera fit reset (never touches `geometry_generation()`).
    pub fn reset_camera(&mut self) {
        let _ = self.scene.fit_scene(28.0);
        self.refresh_visibility_and_labels(None);
    }

    /// Picks the top-most primitive at the center of the current viewport via `pick_screen`.
    pub fn pick_center(&mut self) -> Option<PickedInfo> {
        let center_px = [VIEWPORT_WIDTH * 0.5, VIEWPORT_HEIGHT * 0.5];
        let world_pt = self.scene.camera().screen_to_world(center_px);
        let hit = self.scene.pick_screen(center_px, 18.0);
        self.record_pick(hit, world_pt)
    }

    /// Cycles deterministic world-space probe targets and runs `SpatialGrid2D` `pick_world`.
    pub fn pick_next_probe(&mut self) -> Option<PickedInfo> {
        if self.probe_points.is_empty() {
            return None;
        }
        let world_pt = self.probe_points[self.probe_cursor % self.probe_points.len()];
        self.probe_cursor = self.probe_cursor.wrapping_add(1);
        let hit = self.scene.pick_world(world_pt, 8.0);
        self.record_pick(hit, world_pt)
    }

    /// Runs label layout with a custom [`GlyphRasterizer`] (e.g. `CosmicGlyphRasterizer` on Skia).
    pub fn refresh_visibility_and_labels(&mut self, rasterizer: Option<&dyn GlyphRasterizer>) {
        self.last_visible = self.scene.cull_visible(&mut self.visible_scratch);
        match rasterizer {
            Some(r) => {
                let _ = self.scene.layout_labels_with(r);
            }
            None => {
                let _ = self.scene.layout_labels();
            }
        }
    }

    /// Collects the current telemetry snapshot.
    #[must_use]
    pub fn telemetry(&self) -> SceneTelemetry {
        let cam = self.scene.camera();
        let lod = self.scene.lod();
        SceneTelemetry {
            preset: self.preset,
            circles: self.scene.circles().len(),
            rects: self.scene.rects().len(),
            edges: self.scene.edges().len(),
            total_primitives: self.scene.primitive_count(),
            visible: self.last_visible,
            geometry_generation: self.scene.geometry_generation(),
            camera_generation: self.scene.camera_generation(),
            zoom: cam.zoom,
            pan: cam.pan,
            placed_labels: self.scene.placed_labels().len(),
            total_labels: self.scene.labels().len(),
            glyph_quads: self.scene.glyph_quads().len(),
            atlas_glyphs: self.scene.atlas().glyph_count(),
            lod_labels_active: lod.show_labels(cam.zoom),
            lod_bundles_active: lod.use_edge_bundles(cam.zoom),
            geometry_digest: self.scene.geometry_digest(),
            picked: self.picked.clone(),
        }
    }

    /// Extracts positioned label views from `scene.placed_labels()` for DOM overlay rendering.
    #[must_use]
    pub fn placed_label_views(&self) -> Vec<PlacedLabelView> {
        let labels = self.scene.labels();
        self.scene
            .placed_labels()
            .iter()
            .filter_map(|p: &PlacedLabel| {
                let src = labels.get(p.label_index.0)?;
                Some(PlacedLabelView {
                    key: format!("{}-{}", p.id.0, p.label_index.0),
                    text: src.text.clone(),
                    x: p.screen_rect.min[0].clamp(2.0, VIEWPORT_WIDTH - 48.0),
                    y: p.screen_rect.min[1].clamp(2.0, VIEWPORT_HEIGHT - 16.0),
                    font_size_px: src.font_size_px,
                    color: src.color.0,
                    priority: src.priority,
                })
            })
            .collect()
    }

    fn record_pick(&mut self, hit: Option<PickHit>, fallback_world: [f32; 2]) -> Option<PickedInfo> {
        self.picked = hit.map(|h| {
            let world_pos = primitive_anchor(&self.scene, h).unwrap_or(fallback_world);
            let name = self
                .names
                .get(&h.id.0)
                .cloned()
                .unwrap_or_else(|| format!("Prim #{}", h.id.0));
            PickedInfo {
                id: h.id,
                kind: h.kind,
                distance: h.distance,
                world_pos,
                name,
            }
        });
        self.picked.clone()
    }
}

impl Default for SceneController {
    fn default() -> Self {
        Self::new()
    }
}

fn primitive_anchor(scene: &GpuScene2D, hit: PickHit) -> Option<[f32; 2]> {
    match hit.kind {
        PrimitiveKind::Circle => scene.circles().get(hit.index as usize).map(|c| c.center),
        PrimitiveKind::RoundedRect => scene.rects().get(hit.index as usize).map(|r| {
            [
                r.origin[0] + 0.5 * r.size[0],
                r.origin[1] + 0.5 * r.size[1],
            ]
        }),
        PrimitiveKind::Edge => scene.edges().get(hit.index as usize).map(|e| e.p1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_populate_primitives_and_stress_exceeds_1k() {
        let mut ctrl = SceneController::new();
        for preset in ScenePreset::ALL {
            ctrl.load_preset(preset);
            let t = ctrl.telemetry();
            assert!(t.circles > 0, "{preset:?} must have circles");
            assert!(t.rects > 0, "{preset:?} must have rounded rects");
            assert!(t.edges > 0, "{preset:?} must have Bezier edges");
            assert!(t.total_labels > 0, "{preset:?} must have labels");
            assert!(t.placed_labels > 0, "{preset:?} must place labels");
            if preset == ScenePreset::Stress1k {
                assert!(
                    t.total_primitives >= 1_000,
                    "Stress 1k must hold >= 1000 primitives, got {}",
                    t.total_primitives
                );
            }
        }
    }

    #[test]
    fn o1_pan_and_zoom_keep_geometry_generation_constant_and_update_culling() {
        let mut ctrl = SceneController::new();
        ctrl.load_preset(ScenePreset::Stress1k);
        let initial = ctrl.telemetry();

        ctrl.zoom_center(2.8);
        ctrl.pan_screen([90.0, -45.0]);
        let zoomed = ctrl.telemetry();

        assert_eq!(
            zoomed.geometry_generation, initial.geometry_generation,
            "pan/zoom must be O(1) without bumping geometry_generation"
        );
        assert!(
            zoomed.camera_generation > initial.camera_generation,
            "pan/zoom must increment camera_generation"
        );
        assert!(
            zoomed.visible_total() < initial.total_primitives,
            "zooming into Stress 1k must frustum-cull offscreen primitives ({} vs {})",
            zoomed.visible_total(),
            initial.total_primitives
        );
    }

    #[test]
    fn spatial_grid_picking_hits_primitives_across_presets() {
        let mut ctrl = SceneController::new();
        for preset in ScenePreset::ALL {
            ctrl.load_preset(preset);
            let geo_before = ctrl.telemetry().geometry_generation;
            let hit = ctrl.pick_next_probe().expect("probe must hit primitive");
            assert_eq!(
                ctrl.telemetry().geometry_generation,
                geo_before,
                "picking must not mutate retained geometry buffers"
            );
            assert!(hit.id.0 > 0);
        }
    }

    #[test]
    fn placed_labels_are_mutually_non_overlapping() {
        let mut ctrl = SceneController::new();
        for preset in ScenePreset::ALL {
            ctrl.load_preset(preset);
            let placed = ctrl.scene().placed_labels();
            for i in 0..placed.len() {
                for j in (i + 1)..placed.len() {
                    assert!(
                        !placed[i].screen_rect.intersects(placed[j].screen_rect),
                        "placed labels {i} and {j} overlapped in {preset:?}"
                    );
                }
            }
        }
    }
}
