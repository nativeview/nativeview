//! DevTools Timeline animation helpers, per-frame compositor telemetry ring buffer, and
//! runtime `nv.compositor` [`nativeview_view::devtools::ViewDevToolsPlugin`] (`devtools` feature).

mod plugin;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nativeview_abi::FrameId;
use nativeview_engine::devtools::{ActiveAnimationInfo, PluginValue};

use crate::{CompositorFrameHookList, CompositorScene};

pub use plugin::compositor_devtools_plugin;

/// Stable DevTools plugin identifier for the compositor diagnostics panel.
pub const COMPOSITOR_PLUGIN_ID: &str = "nv.compositor";

/// Maximum number of recent frames retained in [`CompositorDevToolsCollector`]'s ring buffer.
pub const COMPOSITOR_HISTORY_CAPACITY: usize = 64;

impl CompositorFrameHookList {
    /// Collects live active animations reported by every registered [`crate::CompositorFrameHook`].
    pub fn collect_active_animations(&self) -> Vec<ActiveAnimationInfo> {
        let mut out = Vec::new();
        for (_, hook) in &self.hooks {
            hook.collect_active_animations(&mut out);
        }
        out
    }
}

/// Per-frame compositor and damage-tracking diagnostics recorded by [`CompositorDevToolsCollector`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CompositorStatsSnapshot {
    /// Monotonic frame identifier.
    pub frame_id: u64,
    /// Number of live paint operations across active retained chunks.
    pub paint_ops: u32,
    /// Number of disjoint logical damage rectangles (`0..=8`).
    pub damage_rects: u8,
    /// Fraction of the logical viewport area covered by damage rectangles (`0.0..=100.0`).
    pub damage_area_pct: f32,
    /// Number of live property-tree nodes (`TransformNode` / `ClipNode` / `EffectNode` slots).
    pub property_tree_nodes: u32,
    /// Number of CSS 2.1 Appendix E stacking contexts in the current `StackingPlan`.
    pub stacking_contexts: u32,
    /// Number of SDF quad batches flushed during replay.
    pub sdf_batches: u32,
    /// Number of chunks skipped by viewport/clip culling during replay.
    pub culled_nodes: u32,
    /// `true` when the frame triggered a full-viewport repaint.
    pub full_repaint: bool,
}

impl CompositorStatsSnapshot {
    /// Extracts a live [`CompositorStatsSnapshot`] directly from a synchronized [`CompositorScene`].
    pub fn from_scene(
        frame_id: FrameId,
        scene: &CompositorScene,
        sdf_batches: u32,
        culled_nodes: u32,
    ) -> Self {
        let damage = scene.last_damage();
        let (vw, vh) = scene.viewport_size();
        let vp_area = (vw.max(0.0)) * (vh.max(0.0));
        let damage_area_pct = if damage.is_full() {
            100.0
        } else if damage.is_empty() || vp_area <= 0.0 {
            0.0
        } else {
            let dirty_area: f32 = damage
                .rects()
                .iter()
                .map(|r| r.width.max(0.0) * r.height.max(0.0))
                .sum();
            ((dirty_area / vp_area) * 100.0).clamp(0.0, 100.0)
        };
        let property_tree_nodes = scene.chunks().iter().filter(|c| c.is_live()).count() as u32;
        Self {
            frame_id: frame_id.0,
            paint_ops: scene.live_op_count() as u32,
            damage_rects: damage.len() as u8,
            damage_area_pct,
            property_tree_nodes,
            stacking_contexts: scene.stacking_plan().scopes.len() as u32,
            sdf_batches,
            culled_nodes,
            full_repaint: damage.is_full(),
        }
    }

    pub(crate) fn to_plugin_value(self) -> PluginValue {
        PluginValue::map([
            ("frame_id", PluginValue::Int(self.frame_id as i64)),
            ("paint_ops", PluginValue::Int(i64::from(self.paint_ops))),
            ("damage_rects", PluginValue::Int(i64::from(self.damage_rects))),
            (
                "damage_area_pct",
                PluginValue::Float(f64::from(sanitize_pct(self.damage_area_pct))),
            ),
            (
                "property_tree_nodes",
                PluginValue::Int(i64::from(self.property_tree_nodes)),
            ),
            (
                "stacking_contexts",
                PluginValue::Int(i64::from(self.stacking_contexts)),
            ),
            ("sdf_batches", PluginValue::Int(i64::from(self.sdf_batches))),
            ("culled_nodes", PluginValue::Int(i64::from(self.culled_nodes))),
            ("full_repaint", PluginValue::Bool(self.full_repaint)),
        ])
    }
}

/// Interactive compositor debug visualization & replay override flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CompositorDebugFlags {
    /// Highlights active logical damage rectangles on screen.
    pub show_damage_rects: bool,
    /// Disables viewport-band frustum culling during scene replay.
    pub disable_culling: bool,
    /// Draws chunk bounding boxes as wireframes.
    pub wireframe: bool,
}

impl CompositorDebugFlags {
    pub(crate) fn to_plugin_value(self) -> PluginValue {
        PluginValue::map([
            ("show_damage_rects", PluginValue::Bool(self.show_damage_rects)),
            ("disable_culling", PluginValue::Bool(self.disable_culling)),
            ("wireframe", PluginValue::Bool(self.wireframe)),
        ])
    }
}

#[derive(Debug, Default)]
struct CollectorState {
    history: VecDeque<CompositorStatsSnapshot>,
    flags: CompositorDebugFlags,
    revision: u64,
}

/// Thread-safe, cloneable collector bridging a live compositor renderer with the
/// [`compositor_devtools_plugin`] panel and headless CLI/MCP queries.
#[derive(Debug, Clone, Default)]
pub struct CompositorDevToolsCollector {
    inner: Arc<Mutex<CollectorState>>,
}

impl CompositorDevToolsCollector {
    /// Creates an empty collector with a 64-frame ring buffer and default debug flags.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(CollectorState {
                history: VecDeque::with_capacity(COMPOSITOR_HISTORY_CAPACITY),
                flags: CompositorDebugFlags::default(),
                revision: 0,
            })),
        }
    }

    /// Appends one frame snapshot into the bounded 64-frame ring buffer.
    pub fn record_frame(&self, mut snapshot: CompositorStatsSnapshot) {
        snapshot.damage_area_pct = sanitize_pct(snapshot.damage_area_pct);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.history.len() >= COMPOSITOR_HISTORY_CAPACITY {
            guard.history.pop_front();
        }
        guard.history.push_back(snapshot);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Extracts stats directly from `scene` and records them into the ring buffer.
    pub fn record_scene(
        &self,
        frame_id: FrameId,
        scene: &CompositorScene,
        sdf_batches: u32,
        culled_nodes: u32,
    ) {
        self.record_frame(CompositorStatsSnapshot::from_scene(
            frame_id,
            scene,
            sdf_batches,
            culled_nodes,
        ));
    }

    /// Returns the most recently recorded frame snapshot, if any.
    #[must_use]
    pub fn latest(&self) -> Option<CompositorStatsSnapshot> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.history.back().copied()
    }

    /// Returns all recorded frames from oldest to newest (at most [`COMPOSITOR_HISTORY_CAPACITY`]).
    #[must_use]
    pub fn history(&self) -> Vec<CompositorStatsSnapshot> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.history.iter().copied().collect()
    }

    /// Clears the recorded frame ring buffer.
    pub fn clear_history(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.history.clear();
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Returns the current [`CompositorDebugFlags`].
    #[must_use]
    pub fn debug_flags(&self) -> CompositorDebugFlags {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).flags
    }

    /// Returns `true` when the damage-rectangle debug overlay is active.
    #[must_use]
    pub fn show_damage_rects(&self) -> bool {
        self.debug_flags().show_damage_rects
    }

    /// Enables or disables the damage-rectangle debug overlay.
    pub fn set_show_damage_rects(&self, enabled: bool) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.flags.show_damage_rects != enabled {
            guard.flags.show_damage_rects = enabled;
            guard.revision = guard.revision.wrapping_add(1);
        }
    }

    /// Enables or disables frustum culling override.
    pub fn set_disable_culling(&self, enabled: bool) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.flags.disable_culling != enabled {
            guard.flags.disable_culling = enabled;
            guard.revision = guard.revision.wrapping_add(1);
        }
    }

    /// Enables or disables wireframe bounding-box rendering override.
    pub fn set_wireframe(&self, enabled: bool) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.flags.wireframe != enabled {
            guard.flags.wireframe = enabled;
            guard.revision = guard.revision.wrapping_add(1);
        }
    }

    /// Returns a monotonic revision counter incremented on every frame record, clear, or flag flip.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).revision
    }

    pub(crate) fn snapshot_state(&self) -> (u64, CompositorDebugFlags, Vec<CompositorStatsSnapshot>) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        (guard.revision, guard.flags, guard.history.iter().copied().collect())
    }

    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        let (_, flags, history) = self.snapshot_state();
        let latest = history
            .last()
            .copied()
            .map_or(PluginValue::Null, CompositorStatsSnapshot::to_plugin_value);
        PluginValue::map([
            ("frame_count", PluginValue::Int(history.len() as i64)),
            ("flags", flags.to_plugin_value()),
            ("latest", latest),
            (
                "history",
                PluginValue::list(
                    history
                        .into_iter()
                        .map(CompositorStatsSnapshot::to_plugin_value),
                ),
            ),
        ])
    }
}

#[inline]
pub(crate) fn sanitize_pct(pct: f32) -> f32 {
    if pct.is_finite() {
        pct.clamp(0.0, 100.0)
    } else {
        0.0
    }
}
