//! Skia `SkiaTableSystem` adapter for `nativeview-shader` (`nv.shader`).
//!
//! Compiles built-in preset SkSL and custom [`ShaderSource`] SkSL programs via
//! `skia_safe::RuntimeEffect::make_for_shader`, caches compiled effects in [`ShaderEffectCache`],
//! binds `iResolution`, `iTime`, and typed [`ShaderUniforms`] into a stack buffer with zero
//! per-frame Rust heap allocations on cache hit, and paints into [`PluginCanvas`] respecting
//! node bounds and `Visual::border_radius`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

mod cache;

pub use cache::{
    CompiledEffect, DEFAULT_SHADER_CACHE_MAX_BYTES, DEFAULT_SHADER_CACHE_MAX_ENTRIES,
    MAX_PACKED_UNIFORM_BYTES, ShaderCacheKey, ShaderEffectCache,
};

use std::sync::Arc;

use nativeview_backend_skia::{MemoryPressureLevel, PluginCanvas, SkiaTableSystem};
use nativeview_shader::{
    PortableShader, Shader, ShaderFlags, ShaderLanguage, ShaderSource, ShaderUniforms,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::Visual;
use skia_safe::{Data, Paint, PaintStyle, RRect, Rect};

/// `SkiaTableSystem` plugin painting [`Shader`] (`nv.shader`) nodes with `SkRuntimeEffect`.
#[derive(Clone, Default)]
pub struct ShaderSkiaSystem {
    cache: Option<Arc<ShaderEffectCache>>,
}

impl ShaderSkiaSystem {
    /// Creates a plugin backed by the process-wide shared [`ShaderEffectCache::global`].
    #[inline]
    pub const fn new() -> Self {
        Self { cache: None }
    }

    /// Creates a plugin backed by an explicit isolated [`ShaderEffectCache`].
    #[inline]
    pub const fn with_cache(cache: Arc<ShaderEffectCache>) -> Self {
        Self { cache: Some(cache) }
    }

    #[inline]
    fn cache(&self) -> &ShaderEffectCache {
        match &self.cache {
            Some(c) => c.as_ref(),
            None => ShaderEffectCache::global(),
        }
    }
}

impl SkiaTableSystem for ShaderSkiaSystem {
    fn slot(&self) -> TableSlot {
        Shader::slot()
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
        let uniforms = store.resource::<ShaderUniforms>(row.uniforms());
        let mut stack_buf = [0u8; MAX_PACKED_UNIFORM_BYTES];
        let Some(packed_len) =
            compiled.pack_uniforms(w, h, row.time_s(), uniforms, &mut stack_buf)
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
        let flags = ShaderFlags(row.flags());
        let radius = if flags.clip_to_bounds() {
            store
                .try_row::<Visual>(node)
                .map(|v| v.border_radius())
                .filter(|r| r.is_finite() && *r > 0.0)
                .map_or(0.0, |r| r.min(w * 0.5).min(h * 0.5))
        } else {
            0.0
        };

        let canvas = target.canvas();
        if radius > 0.0 {
            let rrect = RRect::new_rect_xy(rect, radius, radius);
            canvas.draw_rrect(rrect, &paint);
        } else {
            canvas.draw_rect(rect, &paint);
        }
        true
    }
}

#[cfg(test)]
mod tests;
