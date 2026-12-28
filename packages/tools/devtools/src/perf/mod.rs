//! Performance & Memory diagnostics model (`nv.perf` plugin schema + honest fallback
//! from `TimelineSnapshot` without fabricating GPU/atlas memory telemetry).

pub mod memory;
pub mod waterfall;

use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, PluginValue, TimelineSnapshot,
};
use nativeview_reactive::untrack;

use crate::state::DevToolsState;

/// Well-known plugin id for host-supplied frame timing & texture/font atlas diagnostics.
pub const PERF_PLUGIN_ID: &str = "nv.perf";

/// 60 FPS frame budget in microseconds (`16.67 ms`).
pub const FRAME_BUDGET_60FPS_US: u32 = 16_667;
/// 120 FPS frame budget in microseconds (`8.33 ms`).
pub const FRAME_BUDGET_120FPS_US: u32 = 8_333;

/// Per-frame timing waterfall sample decomposed by pipeline phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameTimingSample {
    /// Monotonic frame or flush sequence index.
    pub frame_index: u64,
    /// Reactive flush / reconciliation duration in microseconds.
    pub flush_us: u32,
    /// Layout calculation duration in microseconds.
    pub layout_us: u32,
    /// Paint / display-list recording duration in microseconds.
    pub paint_us: u32,
    /// GPU command flush & submit duration in microseconds.
    pub gpu_submit_us: u32,
    /// Swapchain present duration in microseconds.
    pub present_us: u32,
    /// Total end-to-end frame duration in microseconds.
    pub total_us: u32,
}

impl FrameTimingSample {
    /// Returns `true` when this frame exceeded the 60fps (`16.67 ms`) budget.
    #[inline]
    pub const fn is_dropped(&self) -> bool {
        self.total_us > FRAME_BUDGET_60FPS_US
    }
}

/// Texture, font/glyph atlas, and GPU resource cache memory statistics reported by a live host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasMemoryStats {
    /// Active rendering backend label (e.g. `"Metal"`, `"Vulkan"`, `"WebGL"`, `"Skia CPU"`).
    pub backend: String,
    /// Font / glyph atlas live bytes.
    pub font_atlas_used_bytes: u64,
    /// Font / glyph atlas configured byte budget (default 4 MiB matching Ganesh).
    pub font_atlas_budget_bytes: u64,
    /// Cached glyph count.
    pub glyph_count: u32,
    /// Cached base typeface count.
    pub typeface_count: u32,
    /// Cached paragraph / text blob count.
    pub paragraph_blobs: u32,
    /// Live texture & decoded image bytes.
    pub texture_used_bytes: u64,
    /// Texture cache budget in bytes.
    pub texture_budget_bytes: u64,
    /// Live GPU texture count.
    pub texture_count: u32,
    /// General GPU resource cache live bytes.
    pub gpu_cache_used_bytes: u64,
    /// General GPU resource cache byte budget.
    pub gpu_cache_budget_bytes: u64,
}

impl Default for AtlasMemoryStats {
    fn default() -> Self {
        Self {
            backend: "Unknown".to_owned(),
            font_atlas_used_bytes: 0,
            font_atlas_budget_bytes: 4 * 1024 * 1024,
            glyph_count: 0,
            typeface_count: 0,
            paragraph_blobs: 0,
            texture_used_bytes: 0,
            texture_budget_bytes: 32 * 1024 * 1024,
            texture_count: 0,
            gpu_cache_used_bytes: 0,
            gpu_cache_budget_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Complete Performance & Memory snapshot rendered in the Performance & Timeline panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerfMemorySnapshot {
    /// `true` when hydrated from a live `nv.perf` host plugin; `false` when derived from
    /// reactive flush traces only.
    pub from_host_plugin: bool,
    /// Ordered recent frame timing waterfall samples (oldest to newest).
    pub frames: Vec<FrameTimingSample>,
    /// Live texture / font atlas / GPU cache memory stats (`None` when the host does not publish
    /// `nv.perf` — never fabricated).
    pub atlas: Option<AtlasMemoryStats>,
}

/// Aggregated KPI metrics computed across [`PerfMemorySnapshot::frames`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerfSummaryKpis {
    /// Estimated average FPS from mean frame duration (capped at 120 when < 8.33ms).
    pub fps: f32,
    /// Median (P50) frame duration in microseconds (nearest-rank).
    pub p50_us: u32,
    /// 95th-percentile frame duration in microseconds (nearest-rank).
    pub p95_us: u32,
    /// Worst frame duration in microseconds.
    pub max_us: u32,
    /// Number of frames exceeding [`FRAME_BUDGET_60FPS_US`].
    pub dropped_frames: usize,
}

/// Computes monotonic nearest-rank P50, P95, Max, FPS, and dropped frame counts over `frames`.
pub fn summarize_frames(frames: &[FrameTimingSample]) -> PerfSummaryKpis {
    if frames.is_empty() {
        return PerfSummaryKpis::default();
    }
    let mut totals: Vec<u32> = frames.iter().map(|f| f.total_us).collect();
    totals.sort_unstable();
    let len = totals.len();
    let rank = |p: usize| ((len * p).div_ceil(100)).saturating_sub(1).min(len - 1);
    let p50_us = totals[rank(50)];
    let p95_us = totals[rank(95)];
    let max_us = totals[len - 1];
    let sum: u64 = totals.iter().map(|&v| u64::from(v)).sum();
    let mean_us = (sum as f64 / len as f64).max(1.0);
    let fps = ((1_000_000.0 / mean_us) as f32).clamp(0.0, 120.0);
    let dropped_frames = frames.iter().filter(|f| f.is_dropped()).count();
    PerfSummaryKpis {
        fps,
        p50_us,
        p95_us,
        max_us,
        dropped_frames,
    }
}

/// Formats a byte count cleanly (`B`, `KiB`, `MiB`).
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.2} MiB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats microseconds concisely (`420 µs` or `4.82 ms`).
pub fn format_us(us: u32) -> String {
    if us >= 1000 {
        format!("{:.2} ms", f64::from(us) / 1000.0)
    } else {
        format!("{us} µs")
    }
}

fn u64_field(v: &PluginValue, key: &str, default: u64) -> u64 {
    v.get(key)
        .and_then(PluginValue::as_i64)
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(default)
}

fn u32_field(v: &PluginValue, key: &str, default: u32) -> u32 {
    v.get(key)
        .and_then(PluginValue::as_i64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(default)
}

/// Parses a [`PerfMemorySnapshot`] from an `nv.perf` [`PluginValue`].
pub fn parse_perf_plugin_snapshot(value: &PluginValue) -> PerfMemorySnapshot {
    let mut frames = Vec::new();
    if let Some(PluginValue::List(list)) = value.get("frames") {
        for item in list {
            let flush_us = u32_field(item, "flush_us", 0);
            let layout_us = u32_field(item, "layout_us", 0);
            let paint_us = u32_field(item, "paint_us", 0);
            let gpu_submit_us = u32_field(item, "gpu_submit_us", 0);
            let present_us = u32_field(item, "present_us", 0);
            let sum = flush_us
                .saturating_add(layout_us)
                .saturating_add(paint_us)
                .saturating_add(gpu_submit_us)
                .saturating_add(present_us);
            let total_us = u32_field(item, "total_us", sum).max(sum);
            frames.push(FrameTimingSample {
                frame_index: u64_field(item, "frame_index", frames.len() as u64 + 1),
                flush_us,
                layout_us,
                paint_us,
                gpu_submit_us,
                present_us,
                total_us,
            });
        }
    }

    let atlas = value.get("atlas").and_then(|a| {
        if matches!(a, PluginValue::Null) {
            return None;
        }
        let def = AtlasMemoryStats::default();
        Some(AtlasMemoryStats {
            backend: a
                .get("backend")
                .and_then(PluginValue::as_str)
                .unwrap_or("Host GPU")
                .to_owned(),
            font_atlas_used_bytes: u64_field(a, "font_atlas_used_bytes", 0),
            font_atlas_budget_bytes: u64_field(
                a,
                "font_atlas_budget_bytes",
                def.font_atlas_budget_bytes,
            )
            .max(1),
            glyph_count: u32_field(a, "glyph_count", 0),
            typeface_count: u32_field(a, "typeface_count", 0),
            paragraph_blobs: u32_field(a, "paragraph_blobs", 0),
            texture_used_bytes: u64_field(a, "texture_used_bytes", 0),
            texture_budget_bytes: u64_field(a, "texture_budget_bytes", def.texture_budget_bytes)
                .max(1),
            texture_count: u32_field(a, "texture_count", 0),
            gpu_cache_used_bytes: u64_field(a, "gpu_cache_used_bytes", 0),
            gpu_cache_budget_bytes: u64_field(
                a,
                "gpu_cache_budget_bytes",
                def.gpu_cache_budget_bytes,
            )
            .max(1),
        })
    });

    PerfMemorySnapshot {
        from_host_plugin: true,
        frames,
        atlas,
    }
}

/// Encodes a [`PerfMemorySnapshot`] into the canonical `nv.perf` [`PluginValue`].
pub fn perf_snapshot_to_plugin_value(snap: &PerfMemorySnapshot) -> PluginValue {
    let frames: Vec<PluginValue> = snap
        .frames
        .iter()
        .map(|f| {
            PluginValue::map([
                ("frame_index", PluginValue::Int(f.frame_index as i64)),
                ("flush_us", PluginValue::Int(i64::from(f.flush_us))),
                ("layout_us", PluginValue::Int(i64::from(f.layout_us))),
                ("paint_us", PluginValue::Int(i64::from(f.paint_us))),
                (
                    "gpu_submit_us",
                    PluginValue::Int(i64::from(f.gpu_submit_us)),
                ),
                ("present_us", PluginValue::Int(i64::from(f.present_us))),
                ("total_us", PluginValue::Int(i64::from(f.total_us))),
            ])
        })
        .collect();
    let atlas = match &snap.atlas {
        Some(a) => PluginValue::map([
            ("backend", PluginValue::Str(a.backend.clone())),
            (
                "font_atlas_used_bytes",
                PluginValue::Int(a.font_atlas_used_bytes as i64),
            ),
            (
                "font_atlas_budget_bytes",
                PluginValue::Int(a.font_atlas_budget_bytes as i64),
            ),
            ("glyph_count", PluginValue::Int(i64::from(a.glyph_count))),
            (
                "typeface_count",
                PluginValue::Int(i64::from(a.typeface_count)),
            ),
            (
                "paragraph_blobs",
                PluginValue::Int(i64::from(a.paragraph_blobs)),
            ),
            (
                "texture_used_bytes",
                PluginValue::Int(a.texture_used_bytes as i64),
            ),
            (
                "texture_budget_bytes",
                PluginValue::Int(a.texture_budget_bytes as i64),
            ),
            (
                "texture_count",
                PluginValue::Int(i64::from(a.texture_count)),
            ),
            (
                "gpu_cache_used_bytes",
                PluginValue::Int(a.gpu_cache_used_bytes as i64),
            ),
            (
                "gpu_cache_budget_bytes",
                PluginValue::Int(a.gpu_cache_budget_bytes as i64),
            ),
        ]),
        None => PluginValue::Null,
    };
    PluginValue::map([("frames", PluginValue::List(frames)), ("atlas", atlas)])
}

/// Builds an honest flush-only fallback [`PerfMemorySnapshot`] when the target host does not
/// publish the optional `nv.perf` plugin (`atlas: None`, zero fabricated memory counts).
pub fn derive_fallback_perf(timeline: &TimelineSnapshot) -> PerfMemorySnapshot {
    let frames = timeline
        .flushes
        .iter()
        .map(|f| FrameTimingSample {
            frame_index: f.seq,
            flush_us: f.duration_us.raw(),
            layout_us: 0,
            paint_us: 0,
            gpu_submit_us: 0,
            present_us: 0,
            total_us: f.duration_us.raw(),
        })
        .collect();
    PerfMemorySnapshot {
        from_host_plugin: false,
        frames,
        atlas: None,
    }
}

impl DevToolsState {
    /// Refreshes Performance & Memory diagnostics via the `nv.perf` plugin snapshot, falling back
    /// honestly to flush-only timing when the host does not publish `nv.perf`.
    pub fn refresh_perf(&self) {
        if let DevToolsResponse::PluginData { value, .. } =
            self.request(&DevToolsRequest::GetPluginSnapshot {
                plugin_id: PERF_PLUGIN_ID.to_owned(),
            })
        {
            self.perf.set(parse_perf_plugin_snapshot(&value));
            return;
        }
        let tl = untrack(|| self.timeline.get());
        self.perf.set(derive_fallback_perf(&tl));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perf_snapshot_roundtrips_and_percentiles_stay_monotonic() {
        let snap = PerfMemorySnapshot {
            from_host_plugin: true,
            frames: vec![
                FrameTimingSample {
                    frame_index: 1,
                    flush_us: 400,
                    layout_us: 1200,
                    paint_us: 2100,
                    gpu_submit_us: 900,
                    present_us: 400,
                    total_us: 5000,
                },
                FrameTimingSample {
                    frame_index: 2,
                    flush_us: 900,
                    layout_us: 6400,
                    paint_us: 7200,
                    gpu_submit_us: 3400,
                    present_us: 800,
                    total_us: 18700,
                },
            ],
            atlas: Some(AtlasMemoryStats {
                backend: "Metal".to_owned(),
                font_atlas_used_bytes: 1_572_864,
                font_atlas_budget_bytes: 4_194_304,
                glyph_count: 842,
                typeface_count: 6,
                paragraph_blobs: 124,
                texture_used_bytes: 8_388_608,
                texture_budget_bytes: 33_554_432,
                texture_count: 18,
                gpu_cache_used_bytes: 14_680_064,
                gpu_cache_budget_bytes: 67_108_864,
            }),
        };
        let wire = perf_snapshot_to_plugin_value(&snap);
        let decoded = parse_perf_plugin_snapshot(&wire);
        assert_eq!(decoded, snap);

        for count in [1usize, 2, 3, 4, 5, 10, 20] {
            let samples: Vec<_> = (1..=count)
                .map(|i| FrameTimingSample {
                    frame_index: i as u64,
                    flush_us: i as u32 * 1000,
                    layout_us: 0,
                    paint_us: 0,
                    gpu_submit_us: 0,
                    present_us: 0,
                    total_us: i as u32 * 1000,
                })
                .collect();
            let k = summarize_frames(&samples);
            assert!(
                k.p50_us <= k.p95_us && k.p95_us <= k.max_us,
                "len={count}: {k:?}"
            );
        }

        let fallback = derive_fallback_perf(&TimelineSnapshot::default());
        assert!(!fallback.from_host_plugin);
        assert!(fallback.atlas.is_none());
        assert_eq!(format_bytes(1_572_864), "1.50 MiB");
        assert_eq!(format_us(5000), "5.00 ms");
        assert_eq!(format_us(420), "420 µs");
    }
}
