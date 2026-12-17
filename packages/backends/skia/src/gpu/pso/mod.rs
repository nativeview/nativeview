//! Shared Skia Ganesh GPU `ContextOptions` tuning, persistent on-disk shader caching, and
//! two-phase (Frame-1 critical + post-Frame-1 deferred) PSO/shader warmup.

#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
pub(crate) mod disk_cache;

use skia_safe::{
    gpu::{ganesh::context_options::Enable, ContextOptions, DirectContext, SyncCpu},
    gradient::{self, interpolation::InPremul, Colors as GradientColors, Gradient, Interpolation},
    surfaces, BlurStyle, ClipOp, Color, Color4f, FilterMode, Font, MaskFilter, MipmapMode, Paint,
    PaintStyle, Point, RRect, Rect, SamplingOptions, TextBlob, TileMode,
};

use super::ganesh::create_ganesh_offscreen_surface;
use super::SwapchainExtent;

/// Maximum per-texture byte budget for Skia's GPU glyph atlas (4 MiB).
pub(crate) const GLYPH_CACHE_TEXTURE_MAX_BYTES: usize = 4 * 1024 * 1024;
/// SkSL runtime effect program cache capacity.
pub(crate) const RUNTIME_PROGRAM_CACHE_SIZE: i32 = 512;

/// Builds tuned Skia Ganesh [`ContextOptions`] shared across Metal, Vulkan, and Direct3D 12.
pub(crate) fn tuned_context_options() -> ContextOptions {
    let mut opts = ContextOptions::new();
    opts.reduce_ops_task_splitting = Enable::Yes;
    opts.allow_path_mask_caching = true;
    opts.glyph_cache_texture_maximum_bytes = GLYPH_CACHE_TEXTURE_MAX_BYTES;
    opts.allow_multiple_glyph_cache_textures = Enable::Yes;
    opts.runtime_program_cache_size = RUNTIME_PROGRAM_CACHE_SIZE;
    opts.suppress_prints = true;
    opts
}

/// Builds tuned [`ContextOptions`] with the on-disk [`disk_cache`] persistent shader cache
/// attached for `(backend, device_name)` unless disabled via `NV_DISABLE_PSO_CACHE=1`.
#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
pub(crate) fn tuned_context_options_for_device(backend: &str, device_name: &str) -> ContextOptions {
    let mut opts = tuned_context_options();
    disk_cache::attach_persistent_cache(&mut opts, backend, device_name);
    opts
}

/// Flushes any newly stored Skia shaders atomically to disk.
#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
pub(crate) fn flush_persistent_cache() {
    disk_cache::flush_persistent_cache();
}

/// Returns `true` when `NV_SKIP_PSO_WARMUP` is set to `"1"` or `"true"` (for A/B benchmarking).
pub(crate) fn pso_warmup_disabled() -> bool {
    std::env::var_os("NV_SKIP_PSO_WARMUP").is_some_and(|v| {
        v.eq_ignore_ascii_case("1") || v.eq_ignore_ascii_case("true")
    })
}

/// Runs [`warmup_ui_pipelines`] unless opted out via `NV_SKIP_PSO_WARMUP=1`.
#[cfg(any(feature = "skia-vulkan", feature = "skia-d3d"))]
pub(crate) fn maybe_warmup_ui_pipelines(dc: &mut DirectContext) {
    if !pso_warmup_disabled() {
        warmup_ui_pipelines(dc);
    }
}

/// Warms only the Frame-1 critical UI primitives (solid rect, AA rrect, nested drrect, stroked
/// border) unless opted out via `NV_SKIP_PSO_WARMUP=1`.
#[cfg(feature = "skia-metal")]
pub(crate) fn maybe_warmup_critical_ui_pipelines(dc: &mut DirectContext) {
    if !pso_warmup_disabled() {
        warmup_critical_ui_pipelines(dc);
    }
}

/// Number of incremental post-Frame-1 deferred UI pipeline warmup stages (1 pipeline per frame).
#[cfg(feature = "skia-metal")]
pub(crate) const DEFERRED_PSO_STAGE_COUNT: u8 = 5;

/// Warms one incremental deferred UI pipeline stage (`0..DEFERRED_PSO_STAGE_COUNT`) so Metal
/// shader compilation is budgeted across frames instead of stalling Frame 1.
#[cfg(feature = "skia-metal")]
pub(crate) fn maybe_warmup_deferred_ui_pipeline_stage(dc: &mut DirectContext, stage: u8) {
    if !pso_warmup_disabled() && stage < DEFERRED_PSO_STAGE_COUNT {
        warmup_deferred_stage(dc, stage, SyncCpu::No);
    }
}

/// Pre-compiles core Frame-1 critical UI primitives on `dc` (`SyncCpu::No`).
#[cfg(feature = "skia-metal")]
pub(crate) fn warmup_critical_ui_pipelines(dc: &mut DirectContext) {
    warmup_selected_pipelines(dc, true, false, SyncCpu::No);
}

/// Pre-compiles non-critical/deferred UI shader permutations on `dc` (`SyncCpu::No`).
#[cfg(all(feature = "skia-metal", test))]
pub(crate) fn warmup_deferred_ui_pipelines(dc: &mut DirectContext) {
    warmup_selected_pipelines(dc, false, true, SyncCpu::No);
}

/// Pre-compiles all core UI shader/PSO permutations on `dc` and submits asynchronously (`SyncCpu::No`).
#[cfg(any(feature = "skia-vulkan", feature = "skia-d3d", test))]
pub(crate) fn warmup_ui_pipelines(dc: &mut DirectContext) {
    warmup_ui_pipelines_with_sync(dc, SyncCpu::No);
}

/// Pre-compiles all core UI shader/PSO permutations on `dc`, flushing with `sync`.
#[cfg(any(feature = "skia-vulkan", feature = "skia-d3d", test))]
pub(crate) fn warmup_ui_pipelines_with_sync(dc: &mut DirectContext, sync: SyncCpu) {
    warmup_selected_pipelines(dc, true, true, sync);
}

#[cfg(feature = "skia-metal")]
fn warmup_deferred_stage(dc: &mut DirectContext, stage: u8, sync: SyncCpu) {
    if dc.abandoned() {
        return;
    }
    let extent = SwapchainExtent {
        width: 64,
        height: 64,
        scale_factor: 1.0,
    };
    let Ok(mut surface) = create_ganesh_offscreen_surface(dc, extent, "PSO-warmup") else {
        return;
    };
    {
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);
        let mut fill = Paint::default();
        fill.set_anti_alias(true);
        fill.set_style(PaintStyle::Fill);
        fill.set_color(Color::from_argb(255, 37, 99, 235));
        draw_deferred_stage(canvas, &mut fill, stage);
    }
    let _ = dc.flush_and_submit_surface(&mut surface, sync);
    drop(surface);
}

fn draw_deferred_stage(canvas: &skia_safe::Canvas, fill: &mut Paint, stage: u8) {
    match stage {
        0 => {
            // Linear gradient shader fill (`gradient::shaders::linear_gradient`).
            let grad_colors = [
                Color4f::new(0.15, 0.39, 0.92, 1.0),
                Color4f::new(0.58, 0.20, 0.92, 1.0),
            ];
            let grad_stops = [0.0f32, 1.0f32];
            let grad = Gradient::new(
                GradientColors::new(&grad_colors, Some(&grad_stops), TileMode::Clamp, None),
                Interpolation {
                    in_premul: InPremul::Yes,
                    ..Default::default()
                },
            );
            if let Some(shader) = gradient::shaders::linear_gradient(
                (Point::new(0.0, 0.0), Point::new(64.0, 64.0)),
                &grad,
                None,
            ) {
                let mut grad_paint = Paint::default();
                grad_paint.set_anti_alias(true);
                grad_paint.set_shader(shader);
                canvas.draw_rrect(
                    RRect::new_rect_xy(Rect::from_xywh(34.0, 4.0, 26.0, 24.0), 6.0, 6.0),
                    &grad_paint,
                );
            }
        }
        1 => {
            // Soft blur / drop shadow (`MaskFilter::blur`).
            if let Some(blur) = MaskFilter::blur(BlurStyle::Normal, 3.0, false) {
                let mut shadow = Paint::default();
                shadow.set_anti_alias(true);
                shadow.set_color(Color::from_argb(128, 0, 0, 0));
                shadow.set_mask_filter(blur);
                canvas.draw_rrect(
                    RRect::new_rect_xy(Rect::from_xywh(8.0, 34.0, 24.0, 20.0), 4.0, 4.0),
                    &shadow,
                );
            }
        }
        2 => {
            // Image sampling (`draw_image_rect_with_sampling_options`, linear + linear mipmap).
            if let Some(mut tiny_raster) = surfaces::raster_n32_premul((8, 8)) {
                tiny_raster.canvas().clear(Color::from_argb(255, 56, 189, 248));
                let img = tiny_raster.image_snapshot();
                let mut img_paint = Paint::default();
                img_paint.set_anti_alias(true);
                let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
                canvas.draw_image_rect_with_sampling_options(
                    &img,
                    None,
                    Rect::from_xywh(36.0, 34.0, 16.0, 16.0),
                    sampling,
                    &img_paint,
                );
            }
        }
        3 => {
            // Clip-rrect + `save_layer_alpha` (opacity group).
            canvas.save();
            let clip_rr = RRect::new_rect_xy(Rect::from_xywh(2.0, 32.0, 60.0, 30.0), 6.0, 6.0);
            canvas.clip_rrect(clip_rr, ClipOp::Intersect, true);
            canvas.save_layer_alpha(Some(Rect::from_xywh(2.0, 32.0, 60.0, 30.0)), 128);
            fill.set_color(Color::from_argb(255, 16, 185, 129));
            canvas.draw_rrect(
                RRect::new_rect_xy(Rect::from_xywh(6.0, 36.0, 20.0, 18.0), 4.0, 4.0),
                fill,
            );
            canvas.restore();
            canvas.restore();
        }
        _ => {
            // Basic glyph/text draw (`TextBlob` + `draw_str` fallback).
            let font = Font::default();
            let mut text_paint = Paint::default();
            text_paint.set_anti_alias(true);
            text_paint.set_color(Color::WHITE);
            if let Some(blob) = TextBlob::from_str("Aa0", &font) {
                canvas.draw_text_blob(&blob, Point::new(4.0, 56.0), &text_paint);
            } else {
                canvas.draw_str("Aa0", Point::new(4.0, 56.0), &font, &text_paint);
            }
        }
    }
}

fn warmup_selected_pipelines(dc: &mut DirectContext, critical: bool, deferred: bool, sync: SyncCpu) {
    if dc.abandoned() || (!critical && !deferred) {
        return;
    }
    let extent = SwapchainExtent {
        width: 64,
        height: 64,
        scale_factor: 1.0,
    };
    let Ok(mut surface) = create_ganesh_offscreen_surface(dc, extent, "PSO-warmup") else {
        return;
    };

    {
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);

        let mut fill = Paint::default();
        fill.set_anti_alias(true);
        fill.set_style(PaintStyle::Fill);
        fill.set_color(Color::from_argb(255, 37, 99, 235));
        let outer = RRect::new_rect_xy(Rect::from_xywh(4.0, 4.0, 28.0, 24.0), 6.0, 6.0);

        if critical {
            // 1. Solid-color fill `draw_rect`, AA `draw_rrect`, and nested-rrect CSS border (`draw_drrect`).
            canvas.draw_rect(Rect::from_xywh(2.0, 2.0, 20.0, 20.0), &fill);
            canvas.draw_rrect(outer, &fill);

            let inner = RRect::new_rect_xy(Rect::from_xywh(6.0, 6.0, 24.0, 20.0), 4.0, 4.0);
            fill.set_color(Color::WHITE);
            canvas.draw_drrect(outer, inner, &fill);

            // 2. Stroked rounded border (`PaintStyle::Stroke`).
            let mut stroke = Paint::default();
            stroke.set_anti_alias(true);
            stroke.set_style(PaintStyle::Stroke);
            stroke.set_stroke_width(2.0);
            stroke.set_color(Color::from_argb(255, 148, 163, 184));
            canvas.draw_rrect(outer, &stroke);
        }

        if deferred {
            for stage in 0..5 {
                draw_deferred_stage(canvas, &mut fill, stage);
            }
        }
    }

    let _ = dc.flush_and_submit_surface(&mut surface, sync);
    drop(surface);
}

#[cfg(test)]
mod tests;
