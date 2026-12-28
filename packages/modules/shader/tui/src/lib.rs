//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-shader` (`nv.shader`).
//!
//! Renders built-in [`ShaderPreset`] surfaces (`MeshGradient`, `AuroraGlow`, `RippleWave`,
//! `NoiseGrain`, `ChromaticGlass`) with typed [`ShaderUniforms`] and [`ShaderFlags`] through a
//! reusable RGBA8 pixel buffer and submits them via [`TuiPainter::paint_raster_keyed`] (Kitty
//! `U=1` Unicode placeholders, iTerm2, Sixel, or pure-Unicode blocks).
//!
//! When the optional `wgpu` feature is enabled, renders WGSL presets and custom WGSL
//! [`ShaderSource`] modules through a headless offscreen `wgpu` pipeline and falls back to
//! the deterministic zero-allocation CPU evaluator when no GPU adapter exists.
//!
//! ## Registration
//!
//! ```rust,no_run
//! use nativeview_backend_tui::TuiBackend;
//!
//! let mut backend = TuiBackend::new(80, 24);
//! nativeview_shader_tui::register_on(&mut backend);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "wgpu")]
mod gpu;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_backend_tui::{
    NodeScratchPool, PixelBuffer, RasterProtocol, TuiBackend, TuiPainter, TuiTableRegistry,
    TuiTableSystem,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::StoreLayoutEngine;
use nativeview_shader::{
    combine_uniforms_hash, render_preset_rgba_buffer_with_overrides, Shader, ShaderFlags,
    ShaderPreset, ShaderSource, ShaderUniforms, MAX_SHADER_RASTER_DIM,
};
use nativeview_store::{NodeId, NodeStore, NvTable, ResourceId, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Visual};

#[cfg(feature = "wgpu")]
pub use gpu::gpu_available;

/// Maximum retained per-node shader scratch slots before recency eviction.
const MAX_SHADER_SCRATCH_NODES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShaderCacheKey {
    preset: ShaderPreset,
    source: ResourceId,
    uniforms: ResourceId,
    uniforms_hash: u64,
    time_bits: u32,
    px_w: u32,
    px_h: u32,
}

#[derive(Default)]
struct NodeShaderScratch {
    rgba: Vec<u8>,
    last_key: Option<ShaderCacheKey>,
}

/// [`TuiTableSystem`] painting [`Shader`] (`nv.shader`) surfaces through `PixelPresenter`.
///
/// Retains bounded per-node RGBA8 pixel buffers across frames so steady-state static and animated
/// multi-shader CPU repaints perform zero heap allocations.
#[derive(Clone)]
pub struct ShaderTuiSystem {
    fixed_time_s: Option<f32>,
    started_at: Instant,
    pool: Arc<Mutex<NodeScratchPool<NodeShaderScratch>>>,
}

impl Default for ShaderTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ShaderTuiSystem {
    /// Creates a [`ShaderTuiSystem`] advancing animated shaders from a monotonic clock.
    #[must_use]
    pub fn new() -> Self {
        Self {
            fixed_time_s: None,
            started_at: Instant::now(),
            pool: Arc::new(Mutex::new(NodeScratchPool::new(MAX_SHADER_SCRATCH_NODES))),
        }
    }

    /// Creates a [`ShaderTuiSystem`] pinned to `time_s` for deterministic testing and goldens.
    #[must_use]
    pub fn with_fixed_time(time_s: f32) -> Self {
        Self {
            fixed_time_s: Some(if time_s.is_finite() { time_s } else { 0.0 }),
            started_at: Instant::now(),
            pool: Arc::new(Mutex::new(NodeScratchPool::new(MAX_SHADER_SCRATCH_NODES))),
        }
    }

    #[inline]
    fn resolve_time(&self, base_time: f32, flags: ShaderFlags) -> f32 {
        let base = if base_time.is_finite() {
            base_time
        } else {
            0.0
        };
        if let Some(fixed) = self.fixed_time_s {
            return fixed;
        }
        if flags.is_running() {
            base + self.started_at.elapsed().as_secs_f32()
        } else {
            base
        }
    }
}

impl CompositorTableSystem for ShaderTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Shader::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBorders
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Visual::slot().bit())
    }
}

impl TuiTableSystem for ShaderTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        self.fixed_time_s.is_none()
    }

    #[inline]
    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        self.fixed_time_s.is_none()
            && store
                .try_row::<Shader>(node)
                .is_some_and(|row| row.shader_flags().is_running())
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<Shader>(node) else {
            return false;
        };
        if painter.width() == 0 || painter.height() == 0 {
            return false;
        }
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }

        let rec = painter.recommended_raster_size(inner.width, inner.height);
        let is_unicode = matches!(painter.raster_protocol(), RasterProtocol::Unicode(_));
        let (px_w, px_h) = painter.metrics().raster_pixel_size(
            inner.width,
            inner.height,
            rec,
            is_unicode,
            MAX_SHADER_RASTER_DIM,
        );
        if px_w == 0 || px_h == 0 {
            return false;
        }
        let preset = row.preset();
        let source_res = row.source();
        let uniforms_res = row.uniforms();
        let flags = row.shader_flags();
        let time_s = self.resolve_time(row.time_s(), flags);
        let overrides = painter.param_overrides();
        let uniforms_hash = combine_uniforms_hash(u64::from(uniforms_res.raw()), overrides);
        let key = ShaderCacheKey {
            preset,
            source: source_res,
            uniforms: uniforms_res,
            uniforms_hash,
            time_bits: time_s.to_bits(),
            px_w,
            px_h,
        };
        let stable_key = node_stable_key(node);

        let (mut slot, rebound) = NodeScratchPool::lease(&self.pool, node.raw());
        if rebound {
            slot.last_key = None;
        }
        let byte_len = (px_w as usize).saturating_mul(px_h as usize).saturating_mul(4);
        if slot.last_key == Some(key) && slot.rgba.len() == byte_len {
            let buf = PixelBuffer::new(&slot.rgba, px_w, px_h);
            return painter.paint_raster_keyed(inner, stable_key, &buf);
        }

        if slot.rgba.len() != byte_len {
            slot.rgba.resize(byte_len, 0);
        }

        let uview = store.resource::<ShaderUniforms>(uniforms_res);
        #[cfg(feature = "wgpu")]
        let gpu_rendered = {
            let custom_wgsl = store
                .resource::<ShaderSource>(source_res)
                .and_then(|s| s.wgsl());
            gpu::render_shader_wgpu(
                preset,
                custom_wgsl,
                px_w,
                px_h,
                time_s,
                uview,
                overrides,
                &mut slot.rgba,
            )
        };
        #[cfg(not(feature = "wgpu"))]
        let gpu_rendered = {
            let _ = store.resource::<ShaderSource>(source_res);
            false
        };

        if !gpu_rendered
            && !render_preset_rgba_buffer_with_overrides(
                preset,
                px_w,
                px_h,
                time_s,
                uview,
                overrides,
                &mut slot.rgba,
            )
        {
            return false;
        }

        slot.last_key = Some(key);
        let buf = PixelBuffer::new(&slot.rgba, px_w, px_h);
        painter.paint_raster_keyed(inner, stable_key, &buf)
    }
}

#[inline]
fn node_stable_key(node: NodeId) -> u64 {
    0x5348_4400_0000_0000u64 ^ u64::from(node.raw()).max(1)
}

/// Registers [`ShaderTuiSystem`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    backend.register_table_system(ShaderTuiSystem::new());
}

/// Registers [`ShaderTuiSystem`] on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(ShaderTuiSystem::new());
}
