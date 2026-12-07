//! Skia `SkiaTableSystem` adapter for `nativeview-shader` (`nv.shader`).
//!
//! Compiles built-in preset SkSL and custom [`ShaderSource`] SkSL programs via
//! `skia_safe::RuntimeEffect::make_for_shader`, caches compiled (and failed) effects in
//! [`ShaderEffectCache`], binds `iResolution`, `iTime`, `iScale`, and typed [`ShaderUniforms`]
//! into a stack buffer with zero per-frame Rust heap allocations on cache hit, and paints in
//! [`SkiaPaintPhase::BeforeBorders`] respecting `Visual::border_radius` and
//! [`CornerCurve::Continuous`] squircles.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

mod cache;

pub use cache::{
    CompiledEffect, DEFAULT_SHADER_CACHE_MAX_BYTES, DEFAULT_SHADER_CACHE_MAX_ENTRIES,
    MAX_PACKED_UNIFORM_BYTES, MIN_SHADER_CACHE_MAX_BYTES, ShaderCacheKey, ShaderEffectCache,
};

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use nativeview_backend_skia::{
    MemoryPressureLevel, PluginCanvas, SkiaPaintPhase, SkiaTableSystem,
};
use nativeview_resources::CoalescedWake;
use nativeview_shader::{
    PortableShader, Shader, ShaderFlags, ShaderLanguage, ShaderSource, ShaderUniforms,
    sanitize_f32,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::clip::{PathVerb, emit_continuous_rrect};
use nativeview_tables::tables::{CornerCurve, Visual};
use skia_safe::{Data, Paint, PaintStyle, PathBuilder, RRect, Rect};

#[derive(Debug, Clone, Copy)]
struct NodeAnimClock {
    base_time_s: f32,
    accumulated_s: f64,
    started_at: Option<Instant>,
}

struct ShaderAnimState {
    clocks: Mutex<HashMap<NodeId, NodeAnimClock>>,
    has_clocks: AtomicBool,
    wake: CoalescedWake,
    #[cfg(test)]
    test_offset_ns: std::sync::atomic::AtomicU64,
}

impl Default for ShaderAnimState {
    fn default() -> Self {
        Self {
            clocks: Mutex::new(HashMap::new()),
            has_clocks: AtomicBool::new(false),
            wake: CoalescedWake::default(),
            #[cfg(test)]
            test_offset_ns: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

impl ShaderAnimState {
    #[inline]
    fn now(&self) -> Instant {
        #[cfg(test)]
        {
            let extra = self.test_offset_ns.load(Ordering::Relaxed);
            Instant::now() + Duration::from_nanos(extra)
        }
        #[cfg(not(test))]
        {
            Instant::now()
        }
    }

    #[cfg(test)]
    fn advance_test_clock(&self, delta: Duration) {
        self.test_offset_ns
            .fetch_add(delta.as_nanos() as u64, Ordering::Relaxed);
    }

    fn sync_node(&self, node: NodeId, base_time_s: f32, flags: ShaderFlags) {
        let base_time_s = sanitize_f32(base_time_s);
        if !flags.animate() {
            if self.has_clocks.load(Ordering::Acquire) {
                let mut clocks = self.clocks.lock().unwrap_or_else(|e| e.into_inner());
                clocks.remove(&node);
                if clocks.is_empty() {
                    self.has_clocks.store(false, Ordering::Release);
                }
            }
            return;
        }
        let now = self.now();
        let mut clocks = self.clocks.lock().unwrap_or_else(|e| e.into_inner());
        let entry = clocks.entry(node).or_insert(NodeAnimClock {
            base_time_s,
            accumulated_s: 0.0,
            started_at: (!flags.paused()).then_some(now),
        });
        if entry.base_time_s.to_bits() != base_time_s.to_bits() {
            entry.base_time_s = base_time_s;
            entry.accumulated_s = 0.0;
            entry.started_at = (!flags.paused()).then_some(now);
        } else if flags.paused() {
            if let Some(started) = entry.started_at.take() {
                entry.accumulated_s += now.saturating_duration_since(started).as_secs_f64();
            }
        } else if entry.started_at.is_none() {
            entry.started_at = Some(now);
        }
        self.has_clocks.store(true, Ordering::Release);
    }

    fn resolve_time_s(&self, node: NodeId, row_time_s: f32, flags: ShaderFlags) -> f32 {
        let base_time_s = sanitize_f32(row_time_s);
        if !flags.animate() {
            return base_time_s;
        }
        let now = self.now();
        let time_s = {
            let mut clocks = self.clocks.lock().unwrap_or_else(|e| e.into_inner());
            let entry = clocks.entry(node).or_insert(NodeAnimClock {
                base_time_s,
                accumulated_s: 0.0,
                started_at: (!flags.paused()).then_some(now),
            });
            if entry.base_time_s.to_bits() != base_time_s.to_bits() {
                entry.base_time_s = base_time_s;
                entry.accumulated_s = 0.0;
                entry.started_at = (!flags.paused()).then_some(now);
            }
            self.has_clocks.store(true, Ordering::Release);
            if flags.paused() {
                if let Some(started) = entry.started_at.take() {
                    entry.accumulated_s += now.saturating_duration_since(started).as_secs_f64();
                }
                sanitize_f32(entry.base_time_s + entry.accumulated_s as f32)
            } else {
                let started = *entry.started_at.get_or_insert(now);
                let elapsed = entry.accumulated_s + now.saturating_duration_since(started).as_secs_f64();
                sanitize_f32(entry.base_time_s + elapsed as f32)
            }
        };
        if flags.is_running() {
            self.wake.notify();
        }
        time_s
    }

    fn remove_node(&self, node: NodeId) {
        if !self.has_clocks.load(Ordering::Acquire) {
            return;
        }
        let mut clocks = self.clocks.lock().unwrap_or_else(|e| e.into_inner());
        clocks.remove(&node);
        if clocks.is_empty() {
            self.has_clocks.store(false, Ordering::Release);
        }
    }

    fn clear(&self) {
        if self.has_clocks.swap(false, Ordering::AcqRel) {
            self.clocks.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        self.wake.clear_pending();
    }
}

/// `SkiaTableSystem` plugin painting [`Shader`] (`nv.shader`) nodes with `SkRuntimeEffect`.
#[derive(Clone)]
pub struct ShaderSkiaSystem {
    cache: Option<Arc<ShaderEffectCache>>,
    anim: Arc<ShaderAnimState>,
}

impl Default for ShaderSkiaSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ShaderSkiaSystem {
    /// Creates a plugin backed by the process-wide shared [`ShaderEffectCache::global`].
    #[inline]
    pub fn new() -> Self {
        Self {
            cache: None,
            anim: Arc::new(ShaderAnimState::default()),
        }
    }

    /// Creates a plugin backed by an explicit isolated [`ShaderEffectCache`].
    #[inline]
    pub fn with_cache(cache: Arc<ShaderEffectCache>) -> Self {
        Self {
            cache: Some(cache),
            anim: Arc::new(ShaderAnimState::default()),
        }
    }

    #[inline]
    fn cache(&self) -> &ShaderEffectCache {
        match &self.cache {
            Some(c) => c.as_ref(),
            None => ShaderEffectCache::global(),
        }
    }

    #[cfg(test)]
    pub(crate) fn advance_test_clock(&self, delta: Duration) {
        self.anim.advance_test_clock(delta);
    }
}

impl SkiaTableSystem for ShaderSkiaSystem {
    fn slot(&self) -> TableSlot {
        Shader::slot()
    }

    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::BeforeBorders
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Visual::slot().bit())
    }

    fn may_be_time_varying(&self) -> bool {
        true
    }

    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<Shader>(node)
            .is_some_and(|row| ShaderFlags(row.shader_flags()).is_running())
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        for &node in detached {
            self.anim.remove_node(node);
        }
        let mut any_running = false;
        for &node in dirty {
            if let Some(row) = store.try_row::<Shader>(node) {
                let flags = ShaderFlags(row.shader_flags());
                self.anim.sync_node(node, row.time_s(), flags);
                if flags.is_running() {
                    any_running = true;
                }
            } else {
                self.anim.remove_node(node);
            }
        }
        if any_running {
            self.anim.wake.notify();
        }
    }

    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn remove_node(&self, node: NodeId) {
        self.anim.remove_node(node);
    }

    fn reset(&self) {
        self.anim.clear();
    }

    fn set_wake_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.anim.wake.set(sink);
    }

    fn clear_wake_pending(&self) {
        self.anim.wake.clear_pending();
    }

    fn trim_memory(&self, level: MemoryPressureLevel) {
        // `ShaderEffectCache::global()` trims via `MemoryPressureHub::global()` without double-trimming.
        if let Some(cache) = &self.cache {
            let _ = cache.trim_memory(level);
        }
    }

    fn composites_src_over(&self) -> bool {
        true
    }

    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<Shader>(node) else {
            return false;
        };
        let (w, h) = (target.width(), target.height());
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let preset = row.preset();
        let custom = store.resource::<ShaderSource>(row.source());
        let Some(sksl) = PortableShader::resolve_source(preset, custom, ShaderLanguage::Sksl)
        else {
            return false;
        };
        let Some(compiled) = self.cache().get_or_compile(sksl, preset) else {
            return false;
        };
        let flags = ShaderFlags(row.shader_flags());
        let time_s = self.anim.resolve_time_s(node, row.time_s(), flags);
        let uniforms = store.resource::<ShaderUniforms>(row.uniforms());
        let mut stack_buf = [0u8; MAX_PACKED_UNIFORM_BYTES];
        let Some(packed_len) = compiled.pack_uniforms(w, h, time_s, uniforms, &mut stack_buf)
        else {
            return false;
        };
        let uniform_data = Data::new_copy(&stack_buf[..packed_len]);
        let Some(shader) = compiled.effect().make_shader(uniform_data, &[], None) else {
            return false;
        };

        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_style(PaintStyle::Fill)
            .set_shader(shader);

        let rect = Rect::from_xywh(0.0, 0.0, w, h);
        let (radius, curve) = if flags.clip_to_bounds() {
            store.try_row::<Visual>(node).map_or((0.0, CornerCurve::Circular), |v| {
                let r = v.border_radius();
                let clamped = if r.is_finite() && r > 0.0 {
                    r.min(w * 0.5).min(h * 0.5)
                } else {
                    0.0
                };
                (clamped, v.corner_curve())
            })
        } else {
            (0.0, CornerCurve::Circular)
        };

        if radius > 0.0 {
            if curve == CornerCurve::Continuous {
                let mut pb = PathBuilder::new();
                emit_continuous_rrect(0.0, 0.0, w, h, radius, |verb| match verb {
                    PathVerb::MoveTo(x, y) => {
                        pb.move_to((x, y));
                    }
                    PathVerb::LineTo(x, y) => {
                        pb.line_to((x, y));
                    }
                    PathVerb::CubicTo {
                        c1x,
                        c1y,
                        c2x,
                        c2y,
                        x,
                        y,
                    } => {
                        pb.cubic_to((c1x, c1y), (c2x, c2y), (x, y));
                    }
                    PathVerb::Close => {
                        pb.close();
                    }
                });
                let path = pb.detach();
                target.draw_path(&path, &paint);
            } else {
                let rrect = RRect::new_rect_xy(rect, radius, radius);
                target.canvas().draw_rrect(rrect, &paint);
            }
        } else {
            target.canvas().draw_rect(rect, &paint);
        }
        true
    }
}

#[cfg(test)]
mod tests;
