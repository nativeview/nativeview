//! Skia rendering of lowered `filter` / `backdrop-filter` chains: each stage maps to
//! `SkImageFilter`s (`blur`, `color_filter(matrix)`, `drop_shadow` (with `dilate` / `erode` +
//! `merge` for a spread), `dilate` / `erode`, and a directional blur as rotate, x-only blur,
//! rotate back), chained input to output.

use nativeview_engine::LayoutRect;
use nativeview_tables::filter::{
    FilterStage, FilterStages, MAX_FILTER_BLUR_SIGMA, MAX_FILTER_MORPHOLOGY_RADIUS,
};
use nativeview_tables::tables::CornerCurve;
use nativeview_tables::BoxShape;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::color_filters::{self, Clamp};
use skia_safe::{image_filters, Canvas, Color4f, ImageFilter, Matrix, Paint, Rect, SamplingOptions, TileMode};

use crate::gpu::renderer_cache::{FilterChainKey, SkiaRendererCaches};

use super::shapes::{apply_box_shape_clip, apply_clip_curved};

/// Looks up or builds the compiled `SkImageFilter` for `(stages, tile)` in `caches.image_filters`,
/// keying by `stages.stage_hash()` and `tile` so steady frames allocate zero Rust heap bytes.
pub(crate) fn get_or_build_filter_chain(
    caches: &mut SkiaRendererCaches,
    stages: &FilterStages,
    tile: TileMode,
) -> Option<ImageFilter> {
    if stages.is_empty() {
        return None;
    }
    let key = FilterChainKey {
        stage_hash: stages.stage_hash(),
        tile: tile as u8,
    };
    if let Some((cached_stages, cached_filter)) = caches.image_filters.get_mut(&key)
        && *cached_stages == *stages
    {
        caches.stats.image_filter_hits = caches.stats.image_filter_hits.saturating_add(1);
        return Some(cached_filter.clone());
    }
    caches.stats.image_filter_misses = caches.stats.image_filter_misses.saturating_add(1);
    let built = image_filter_chain(stages, tile)?;
    let est_bytes = 64 + stages.len() * 128;
    caches.image_filters.insert(key, (*stages, built.clone()), est_bytes);
    Some(built)
}

#[inline]
fn clamp_sigma(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, MAX_FILTER_BLUR_SIGMA) } else { 0.0 }
}

#[inline]
fn clamp_morph(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, MAX_FILTER_MORPHOLOGY_RADIUS) } else { 0.0 }
}

/// The image filter of `stages` (`None` for an empty chain). Content filters blur with
/// transparent edges (`TileMode::Decal`), backdrop filters clamp the sampled edge
/// (`TileMode::Clamp`) so a frosted panel does not darken at its border.
pub(crate) fn image_filter_chain(stages: &FilterStages, tile: TileMode) -> Option<ImageFilter> {
    stages.as_slice().iter().fold(None, |input: Option<ImageFilter>, stage| {
        let next = match *stage {
            FilterStage::Blur { sigma } => {
                let s = clamp_sigma(sigma);
                image_filters::blur((s, s), tile, input.clone(), None)
            }
            FilterStage::Matrix(m) => {
                let cf = color_filters::matrix_row_major(&m.0, Clamp::Yes);
                image_filters::color_filter(cf, input.clone(), None)
            }
            FilterStage::DropShadow { dx, dy, sigma, spread, color } => {
                let dx = if dx.is_finite() { dx } else { 0.0 };
                let dy = if dy.is_finite() { dy } else { 0.0 };
                let sigma = clamp_sigma(sigma);
                let spread = if spread.is_finite() {
                    spread.clamp(-MAX_FILTER_MORPHOLOGY_RADIUS, MAX_FILTER_MORPHOLOGY_RADIUS)
                } else {
                    0.0
                };
                let c = Color4f::new(
                    f32::from(color.r()) / 255.0,
                    f32::from(color.g()) / 255.0,
                    f32::from(color.b()) / 255.0,
                    f32::from(color.a()) / 255.0,
                );
                if spread == 0.0 {
                    image_filters::drop_shadow((dx, dy), (sigma, sigma), c, None, input.clone(), None)
                } else {
                    // The silhouette grows (or shrinks) before the blur; the input stays on top.
                    let r = spread.abs();
                    let grown = if spread > 0.0 {
                        image_filters::dilate((r, r), input.clone(), None)
                    } else {
                        image_filters::erode((r, r), input.clone(), None)
                    };
                    let shadow = image_filters::drop_shadow_only((dx, dy), (sigma, sigma), c, None, grown, None);
                    image_filters::merge([shadow, input.clone()], None)
                }
            }
            FilterStage::Morphology { erode, rx, ry } => {
                let (rx, ry) = (clamp_morph(rx), clamp_morph(ry));
                if erode {
                    image_filters::erode((rx, ry), input.clone(), None)
                } else {
                    image_filters::dilate((rx, ry), input.clone(), None)
                }
            }
            FilterStage::DirectionalBlur { sigma, angle_deg } => {
                let sigma = clamp_sigma(sigma);
                let angle_deg = if angle_deg.is_finite() { angle_deg } else { 0.0 };
                // Rotate the direction onto the x axis, blur along x only, rotate back.
                let to_x = image_filters::matrix_transform(&Matrix::rotate_deg(-angle_deg), SamplingOptions::default(), input.clone());
                let blurred = image_filters::blur((sigma, 0.0), tile, to_x, None);
                image_filters::matrix_transform(&Matrix::rotate_deg(angle_deg), SamplingOptions::default(), blurred)
            }
        };
        next.or(input)
    })
}

/// A layer paint applying the content filter `stages` (stage-hash cached in `caches`).
pub(crate) fn filter_layer_paint_cached(
    caches: &mut SkiaRendererCaches,
    stages: &FilterStages,
) -> Paint {
    let mut paint = Paint::default();
    paint.set_image_filter(get_or_build_filter_chain(caches, stages, TileMode::Decal));
    paint
}

/// Replaces the pixels behind `rect` (clipped to `shape`, else `radius` / `curve`) with the
/// backdrop filtered by `stages` (stage-hash cached in `caches`), composited at `opacity`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_backdrop_filter_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    rect: LayoutRect,
    radius: f32,
    curve: CornerCurve,
    shape: Option<&BoxShape>,
    stages: &FilterStages,
    opacity: f32,
) {
    if !(rect.width > 0.0 && rect.height > 0.0) || opacity <= 0.001 {
        return;
    }
    let Some(filter) = get_or_build_filter_chain(caches, stages, TileMode::Clamp) else { return };
    let bounds = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    let saved = canvas.save();
    match shape {
        Some(s) => apply_box_shape_clip(canvas, rect, s, 0.0),
        None => apply_clip_curved(canvas, rect, radius.max(0.0), curve),
    }
    let mut paint = Paint::default();
    if opacity < 0.999 {
        paint.set_alpha_f(opacity);
    }
    canvas.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&paint).backdrop(&filter));
    canvas.restore_to_count(saved);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::ColorRgba;
    use nativeview_compositor::CompositorScene;
    use nativeview_tables::filter::{Filter, FilterList};
    use nativeview_tables::paint::GradientStop;
    use nativeview_tables::tables::MaskImage;
    use nativeview_text::CosmicTextEngine;

    #[test]
    fn image_filter_chain_clamps_huge_and_non_finite_parameters() {
        let huge = FilterList::from_slice(&[
            Filter::Blur(f32::NAN),
            Filter::Blur(f32::INFINITY),
            Filter::Blur(1e6),
            Filter::DropShadow {
                x: f32::NAN,
                y: f32::INFINITY,
                blur: 1e6,
                spread: -999.0,
                color: ColorRgba::rgba(0, 0, 0, 128).into(),
            },
            Filter::Dilate { x: f32::INFINITY, y: f32::NAN },
            Filter::DirectionalBlur { angle: f32::NAN, blur: 1e6 },
        ]);
        let stages = huge.lower();
        assert!(
            image_filter_chain(&stages, TileMode::Decal).is_some(),
            "clamped huge/NaN/Inf filter stages must build a valid SkImageFilter without panicking"
        );
        assert_eq!(clamp_sigma(f32::NAN), 0.0);
        assert_eq!(clamp_sigma(f32::INFINITY), 0.0);
        assert_eq!(clamp_sigma(1e6), MAX_FILTER_BLUR_SIGMA);
        assert_eq!(clamp_morph(f32::NAN), 0.0);
        assert_eq!(clamp_morph(1e6), MAX_FILTER_MORPHOLOGY_RADIUS);
    }

    #[test]
    fn nested_skia_replay_preserves_active_mask_and_filter_scratch() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((32, 32)).expect("raster surface");
        let font_mgr = skia_safe::FontMgr::new();
        let text_engine = CosmicTextEngine::new();
        let mut caches = SkiaRendererCaches::new();
        let scene = CompositorScene::new();

        // Simulate an active outer frame holding an in-flight MaskImage slot and Filter paint.
        let mask = MaskImage::linear(
            180.0,
            vec![GradientStop::new(0.0, ColorRgba::WHITE), GradientStop::new(1.0, ColorRgba::TRANSPARENT)],
        );
        assert_eq!(caches.mask_scratch.push(&mask), 0);
        caches.filter_scratch.push(Paint::default());

        crate::retained::replay::skia::paint_scene_nested_onto_skia_target(
            &scene,
            surface.canvas(),
            &font_mgr,
            &text_engine,
            &mut caches,
            1.0,
            None,
            None,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            None,
        );
        assert_eq!(caches.filter_scratch.len(), 1, "nested replay must not wipe outer filter_scratch");
        assert_eq!(
            caches.mask_scratch.push(&mask),
            1,
            "nested replay must not reset outer mask_scratch slots"
        );
        caches.mask_scratch.pop();

        crate::retained::replay::skia::paint_scene_onto_skia_target_filtered(
            &scene,
            surface.canvas(),
            &font_mgr,
            &text_engine,
            &mut caches,
            1.0,
            LayoutRect { x: 0.0, y: 0.0, width: 32.0, height: 32.0 },
            nativeview_compositor::ReplayFilter::NONE,
            None,
        );
        assert_eq!(caches.filter_scratch.len(), 1, "filtered capture must not wipe outer filter_scratch");
        assert_eq!(
            caches.mask_scratch.push(&mask),
            1,
            "filtered capture must not reset outer mask_scratch slots"
        );
        caches.mask_scratch.pop();

        // Top-level frame replay (`begin_frame = true`) MUST reset both scratch pools.
        crate::retained::replay::skia::paint_scene_onto_skia_canvas(
            &scene,
            surface.canvas(),
            &font_mgr,
            &text_engine,
            &mut caches,
            1.0,
            None,
            None,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            None,
        );
        assert!(caches.filter_scratch.is_empty(), "top-level frame must reset filter_scratch");
        assert_eq!(caches.mask_scratch.push(&mask), 0, "top-level frame must reset mask_scratch");
    }
}
