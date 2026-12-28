//! Opt-in runtime `nv.gpu_canvas` DevTools plugin, live [`GpuSurface`] node inspection, and
//! per-pass draw-call/vertex/render-pass telemetry recorder (`devtools` feature).

mod plugin;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::PluginValue;
use nativeview_store::{NodeId, NodeStore};

use crate::{GpuScene2D, GpuSurface, GpuSurfaceId};

pub use plugin::{gpu_canvas_devtools_plugin, GpuCanvasDevToolsPlugin};

/// Stable DevTools plugin identifier for the GPU Canvas diagnostics panel.
pub const GPU_CANVAS_PLUGIN_ID: &str = "nv.gpu_canvas";

/// Maximum number of recent render-pass telemetry events retained in [`GpuCanvasDevToolsRecorder`].
pub const GPU_CANVAS_LOG_CAPACITY: usize = 64;

/// Typed 32-bit GPU pass duration in microseconds (`#[repr(transparent)]` over `u32`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct GpuPassTimeUs(pub u32);

impl GpuPassTimeUs {
    /// Zero duration (`0` µs).
    pub const ZERO: Self = Self(0);

    /// Returns the underlying microsecond count.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the underlying microsecond count.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for GpuPassTimeUs {
    #[inline(always)]
    fn from(us: u32) -> Self {
        Self(us)
    }
}

impl core::fmt::Display for GpuPassTimeUs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Single GPU canvas frame / render-pass telemetry record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuCanvasPassEvent {
    /// Producer `GpuSurface` identifier.
    pub surface_id: GpuSurfaceId,
    /// Monotonic frame revision published for `surface_id`.
    pub frame_rev: u32,
    /// Number of draw calls issued during this frame/pass.
    pub draw_calls: u32,
    /// Total vertices processed (e.g. `6 * instances` for instanced SDF quads).
    pub vertices: u64,
    /// Total primitive instances drawn (circles, rounded rects, edges, glyph quads).
    pub instances: u64,
    /// Number of GPU render passes executed.
    pub render_passes: u32,
    /// Measured CPU/GPU pass duration in microseconds (`0` if unmeasured).
    pub pass_time_us: GpuPassTimeUs,
    /// Short pass or backend label (e.g. `"wgpu-sdf"`, `"scene-2d"`).
    pub label: String,
}

impl GpuCanvasPassEvent {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("surface_id", PluginValue::Int(i64::from(self.surface_id.0))),
            ("frame_rev", PluginValue::Int(i64::from(self.frame_rev))),
            ("draw_calls", PluginValue::Int(i64::from(self.draw_calls))),
            ("vertices", PluginValue::Int(self.vertices as i64)),
            ("instances", PluginValue::Int(self.instances as i64)),
            (
                "render_passes",
                PluginValue::Int(i64::from(self.render_passes)),
            ),
            (
                "pass_time_us",
                PluginValue::Int(i64::from(self.pass_time_us.0)),
            ),
            ("label", PluginValue::str(self.label.clone())),
        ])
    }
}

/// Per-surface latest and cumulative GPU canvas statistics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuCanvasSurfaceStats {
    /// Producer `GpuSurface` identifier.
    pub surface_id: GpuSurfaceId,
    /// Most recent frame revision recorded for this surface.
    pub last_frame_rev: u32,
    /// Cumulative number of frames recorded for this surface.
    pub frames: u64,
    /// Draw calls in the most recent recorded frame.
    pub draw_calls: u32,
    /// Vertices in the most recent recorded frame.
    pub vertices: u64,
    /// Primitive instances in the most recent recorded frame.
    pub instances: u64,
    /// Render passes in the most recent recorded frame.
    pub render_passes: u32,
    /// Pass duration in microseconds in the most recent recorded frame.
    pub pass_time_us: GpuPassTimeUs,
}

impl GpuCanvasSurfaceStats {
    pub(crate) fn to_plugin_value(self) -> PluginValue {
        PluginValue::map([
            ("surface_id", PluginValue::Int(i64::from(self.surface_id.0))),
            (
                "last_frame_rev",
                PluginValue::Int(i64::from(self.last_frame_rev)),
            ),
            ("frames", PluginValue::Int(self.frames as i64)),
            ("draw_calls", PluginValue::Int(i64::from(self.draw_calls))),
            ("vertices", PluginValue::Int(self.vertices as i64)),
            ("instances", PluginValue::Int(self.instances as i64)),
            (
                "render_passes",
                PluginValue::Int(i64::from(self.render_passes)),
            ),
            (
                "pass_time_us",
                PluginValue::Int(i64::from(self.pass_time_us.0)),
            ),
        ])
    }
}

/// Aggregated GPU Canvas telemetry snapshot across all tracked surfaces and recent passes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GpuCanvasTelemetrySnapshot {
    /// Cumulative recorded frames across all surfaces.
    pub total_frames: u64,
    /// Cumulative draw calls across all recorded passes.
    pub total_draw_calls: u64,
    /// Cumulative vertices across all recorded passes.
    pub total_vertices: u64,
    /// Cumulative primitive instances across all recorded passes.
    pub total_instances: u64,
    /// Cumulative render passes across all recorded passes.
    pub total_passes: u64,
    /// Latest per-surface telemetry ordered by `surface_id`.
    pub surfaces: Vec<GpuCanvasSurfaceStats>,
    /// Recent pass telemetry events (oldest to newest, capped at [`GPU_CANVAS_LOG_CAPACITY`]).
    pub recent_passes: Vec<GpuCanvasPassEvent>,
}

#[derive(Debug, Default)]
struct RecorderState {
    total_frames: u64,
    total_draw_calls: u64,
    total_vertices: u64,
    total_instances: u64,
    total_passes: u64,
    surfaces: BTreeMap<u32, GpuCanvasSurfaceStats>,
    recent_passes: VecDeque<GpuCanvasPassEvent>,
    revision: u64,
}

/// Thread-safe, cloneable recorder collecting live GPU canvas surface, draw-call, vertex, and
/// render-pass telemetry for [`gpu_canvas_devtools_plugin`].
#[derive(Debug, Clone, Default)]
pub struct GpuCanvasDevToolsRecorder {
    inner: Arc<Mutex<RecorderState>>,
}

impl GpuCanvasDevToolsRecorder {
    /// Creates an empty GPU canvas telemetry recorder.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(RecorderState::default())),
        }
    }

    /// Records one completed GPU canvas pass/frame telemetry event.
    pub fn record_pass(&self, event: GpuCanvasPassEvent) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.total_frames = guard.total_frames.saturating_add(1);
        guard.total_draw_calls = guard
            .total_draw_calls
            .saturating_add(u64::from(event.draw_calls));
        guard.total_vertices = guard.total_vertices.saturating_add(event.vertices);
        guard.total_instances = guard.total_instances.saturating_add(event.instances);
        guard.total_passes = guard
            .total_passes
            .saturating_add(u64::from(event.render_passes));

        let entry = guard
            .surfaces
            .entry(event.surface_id.0)
            .or_insert_with(|| GpuCanvasSurfaceStats {
                surface_id: event.surface_id,
                ..GpuCanvasSurfaceStats::default()
            });
        entry.last_frame_rev = event.frame_rev;
        entry.frames = entry.frames.saturating_add(1);
        entry.draw_calls = event.draw_calls;
        entry.vertices = event.vertices;
        entry.instances = event.instances;
        entry.render_passes = event.render_passes;
        entry.pass_time_us = event.pass_time_us;

        if guard.recent_passes.len() >= GPU_CANVAS_LOG_CAPACITY {
            guard.recent_passes.pop_front();
        }
        guard.recent_passes.push_back(event);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Convenience helper deriving instanced SDF draw calls, instances, and quad vertex counts
    /// (6 vertices per quad instance) directly from a [`GpuScene2D`].
    pub fn record_scene_snapshot(&self, surface_id: u32, frame_rev: u32, scene: &GpuScene2D) {
        let circles = scene.circles().len() as u64;
        let rects = scene.rects().len() as u64;
        let edges = scene.edges().len() as u64;
        let glyphs = scene.glyph_quads().len() as u64;
        let draw_calls = u32::from(circles > 0)
            + u32::from(rects > 0)
            + u32::from(edges > 0)
            + u32::from(glyphs > 0);
        let instances = circles + rects + edges + glyphs;
        self.record_pass(GpuCanvasPassEvent {
            surface_id: GpuSurfaceId(surface_id),
            frame_rev,
            draw_calls,
            vertices: instances.saturating_mul(6),
            instances,
            render_passes: 1,
            pass_time_us: GpuPassTimeUs::ZERO,
            label: "scene-2d".to_owned(),
        });
    }

    /// Returns latest telemetry for `surface_id`, if recorded.
    #[must_use]
    pub fn surface_stats(&self, surface_id: u32) -> Option<GpuCanvasSurfaceStats> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .surfaces
            .get(&surface_id)
            .copied()
    }

    /// Clears the recorded pass log, per-surface stats, and cumulative counters.
    pub fn clear_log(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.total_frames = 0;
        guard.total_draw_calls = 0;
        guard.total_vertices = 0;
        guard.total_instances = 0;
        guard.total_passes = 0;
        guard.surfaces.clear();
        guard.recent_passes.clear();
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Returns a point-in-time [`GpuCanvasTelemetrySnapshot`].
    #[must_use]
    pub fn snapshot(&self) -> GpuCanvasTelemetrySnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        GpuCanvasTelemetrySnapshot {
            total_frames: guard.total_frames,
            total_draw_calls: guard.total_draw_calls,
            total_vertices: guard.total_vertices,
            total_instances: guard.total_instances,
            total_passes: guard.total_passes,
            surfaces: guard.surfaces.values().copied().collect(),
            recent_passes: guard.recent_passes.iter().cloned().collect(),
        }
    }

    /// Monotonic revision counter bumped whenever telemetry changes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).revision
    }
}

/// Decoded snapshot of one live [`GpuSurface`] node in a [`NodeStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuSurfaceNodeInfo {
    /// Typed [`NodeId`] value.
    pub node_id: NodeId,
    /// Producer `GpuSurface::surface_id`.
    pub surface_id: GpuSurfaceId,
    /// Current `GpuSurface::frame_rev`.
    pub frame_rev: u32,
}

impl GpuSurfaceNodeInfo {
    pub(crate) fn to_plugin_value(self, stats: Option<GpuCanvasSurfaceStats>) -> PluginValue {
        PluginValue::map([
            ("node_id", PluginValue::Int(i64::from(self.node_id.raw()))),
            ("surface_id", PluginValue::Int(i64::from(self.surface_id.0))),
            ("frame_rev", PluginValue::Int(i64::from(self.frame_rev))),
            (
                "stats",
                stats.map_or(PluginValue::Null, GpuCanvasSurfaceStats::to_plugin_value),
            ),
        ])
    }
}

/// Inspects a single [`GpuSurface`] node directly from `store`, returning `None` if `id` has no
/// [`GpuSurface`] row.
#[must_use]
pub fn inspect_gpu_surface_node(store: &NodeStore, id: NodeId) -> Option<GpuSurfaceNodeInfo> {
    let row = store.try_row::<GpuSurface>(id)?;
    Some(GpuSurfaceNodeInfo {
        node_id: id,
        surface_id: row.surface_id(),
        frame_rev: row.frame_rev(),
    })
}

/// Inspects every live [`GpuSurface`] node in `store` in node-list order.
#[must_use]
pub fn inspect_gpu_surface_nodes(store: &NodeStore) -> Vec<GpuSurfaceNodeInfo> {
    store
        .live_nodes()
        .filter_map(|id| inspect_gpu_surface_node(store, id))
        .collect()
}
