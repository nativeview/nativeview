//! Skia rendering of lowered `filter` / `backdrop-filter` chains: each stage maps to
//! `SkImageFilter`s (`blur`, `color_filter(matrix)`, `drop_shadow` (with `dilate` / `erode` +
//! `merge` for a spread), `dilate` / `erode`, and a directional blur as rotate, x-only blur,
//! rotate back), chained input to output.

use nativeview_engine::LayoutRect;
use nativeview_tables::filter::{FilterStage, FilterStages};
use nativeview_tables::tables::CornerCurve;
use nativeview_tables::BoxShape;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::color_filters::{self, Clamp};
use skia_safe::{image_filters, Canvas, Color4f, ImageFilter, Matrix, Paint, Rect, SamplingOptions, TileMode};

use super::shapes::{apply_box_shape_clip, apply_clip_curved};

/// The image filter of `stages` (`None` for an empty chain). Content filters blur with
/// transparent edges (`TileMode::Decal`), backdrop filters clamp the sampled edge
/// (`TileMode::Clamp`) so a frosted panel does not darken at its border.
pub(crate) fn image_filter_chain(stages: &FilterStages, tile: TileMode) -> Option<ImageFilter> {
    stages.as_slice().iter().fold(None, |input: Option<ImageFilter>, stage| {
        let next = match *stage {
            FilterStage::Blur { sigma } => image_filters::blur((sigma, sigma), tile, input.clone(), None),
            FilterStage::Matrix(m) => {
                let cf = color_filters::matrix_row_major(&m.0, Clamp::Yes);
                image_filters::color_filter(cf, input.clone(), None)
            }
            FilterStage::DropShadow { dx, dy, sigma, spread, color } => {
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
                if erode {
                    image_filters::erode((rx, ry), input.clone(), None)
                } else {
                    image_filters::dilate((rx, ry), input.clone(), None)
                }
            }
            FilterStage::DirectionalBlur { sigma, angle_deg } => {
                // Rotate the direction onto the x axis, blur along x only, rotate back.
                let to_x = image_filters::matrix_transform(&Matrix::rotate_deg(-angle_deg), SamplingOptions::default(), input.clone());
                let blurred = image_filters::blur((sigma, 0.0), tile, to_x, None);
                image_filters::matrix_transform(&Matrix::rotate_deg(angle_deg), SamplingOptions::default(), blurred)
            }
        };
        next.or(input)
    })
}

/// A layer paint applying the content filter `stages`.
pub(crate) fn filter_layer_paint(stages: &FilterStages) -> Paint {
    let mut paint = Paint::default();
    paint.set_image_filter(image_filter_chain(stages, TileMode::Decal));
    paint
}

/// Replaces the pixels behind `rect` (clipped to `shape`, else `radius` / `curve`) with the
/// backdrop filtered by `stages`, composited at `opacity`.
pub(crate) fn draw_backdrop_filter(
    canvas: &Canvas,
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
    let Some(filter) = image_filter_chain(stages, TileMode::Clamp) else { return };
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
