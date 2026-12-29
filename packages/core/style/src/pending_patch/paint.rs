//! Background fill, gradient, box-shadow, and mask-image builders on [`PendingStylePatch`].

use std::sync::{Arc, LazyLock};

use nativeview_tables::paint::{
    BackgroundFill, ConicGradient, GradientStop, LinearGradient, RadialGradient,
};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BoxShadow, MaskImage};
use nativeview_tables::wide_color::WideColor;

use super::PendingStylePatch;

static EMPTY_SHADOWS: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| Arc::from([]));

impl PendingStylePatch {
    /// Stages a [`BackgroundFill`] override on this patch.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(fill);
        self
    }

    /// Stages a wide-gamut or HDR solid background fill override.
    #[inline]
    pub fn background_wide(mut self, color: WideColor) -> Self {
        self.background_fill = Some(BackgroundFill::wide_solid(color));
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self
    }

    /// Stages a Display P3 solid background fill override.
    #[inline]
    pub fn background_display_p3(self, r: f32, g: f32, b: f32, a: f32) -> Self {
        self.background_wide(WideColor::display_p3_alpha(r, g, b, a))
    }

    /// Stages a linear gradient [`BackgroundFill`] override at `angle_deg`.
    #[inline]
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    /// Stages a radial gradient [`BackgroundFill`] override.
    #[inline]
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    /// Stages a conic (sweep) gradient [`BackgroundFill`] override (`start_angle_rad` clockwise
    /// from 12 o'clock).
    #[inline]
    pub fn conic_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        start_angle_rad: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(BackgroundFill::Conic(ConicGradient::new(
            center_x,
            center_y,
            start_angle_rad,
            stops,
        )));
        self
    }

    /// Alias for [`Self::conic_gradient`].
    #[inline]
    pub fn bg_conic(
        self,
        center_x: f32,
        center_y: f32,
        start_angle_rad: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.conic_gradient(center_x, center_y, start_angle_rad, stops)
    }

    /// Stages a single `box-shadow` override on this patch (e.g. hover elevation).
    #[inline]
    pub fn box_shadow(mut self, shadow: BoxShadow) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(Arc::from([shadow]));
        self
    }

    /// Stages multiple `box-shadow` layers on this patch (`empty` clears shadows to `none`).
    #[inline]
    pub fn box_shadows(mut self, shadows: impl Into<Vec<BoxShadow>>) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        let vec = shadows.into();
        self.box_shadows = Some(if vec.is_empty() {
            Arc::clone(&EMPTY_SHADOWS)
        } else {
            Arc::from(vec)
        });
        self
    }

    /// Stages pre-shared `Arc<[BoxShadow]>` layers on this patch without cloning the slice.
    #[inline]
    pub fn box_shadows_arc(mut self, shadows: Arc<[BoxShadow]>) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(shadows);
        self
    }

    /// Explicitly clears `box-shadow` to `none` when this patch is active (zero allocations).
    #[inline]
    pub fn clear_box_shadows(mut self) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(Arc::clone(&EMPTY_SHADOWS));
        self
    }

    /// Stages `Visual::mask_image` on this patch.
    #[inline]
    pub fn mask_image(mut self, mask: MaskImage) -> Self {
        nativeview_tables::usage::MASK_IMAGE.mark();
        self.mask_image = Some(Some(mask));
        self
    }

    /// Explicitly clears `Visual::mask_image` (`mask-none`) when this patch is active.
    #[inline]
    pub fn mask_none(mut self) -> Self {
        nativeview_tables::usage::MASK_IMAGE.mark();
        self.mask_image = Some(None);
        self
    }

    /// Stages a linear gradient `mask-image` on this patch.
    #[inline]
    pub fn mask_linear(self, angle_deg: f32, stops: impl Into<Arc<[GradientStop]>>) -> Self {
        self.mask_image(MaskImage::linear(angle_deg, stops))
    }

    /// Stages a radial gradient `mask-image` on this patch.
    #[inline]
    pub fn mask_radial(
        self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(MaskImage::radial(cx, cy, rx, ry, stops))
    }

    /// Stages a conic gradient `mask-image` on this patch.
    #[inline]
    pub fn mask_conic(
        self,
        cx: f32,
        cy: f32,
        start_angle_rad: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(MaskImage::conic(cx, cy, start_angle_rad, stops))
    }

    /// Stages a validated URI `mask-image` on this patch.
    #[inline]
    pub fn mask_url(self, uri: impl Into<Arc<str>>) -> Self {
        self.mask_image(MaskImage::image(uri))
    }

    /// Stages a cutout `mask-image` punching transparent holes (`clip_to_box: false`).
    #[inline]
    pub fn mask_cutout(self, shapes: impl Into<Arc<[BoxShape]>>) -> Self {
        self.mask_image(MaskImage::cutout(shapes))
    }

    /// Stages a clipped cutout `mask-image` punching transparent holes (`clip_to_box: true`).
    #[inline]
    pub fn mask_cutout_clipped(self, shapes: impl Into<Arc<[BoxShape]>>) -> Self {
        self.mask_image(MaskImage::cutout_clipped(shapes))
    }

    /// Stages a single-shape cutout `mask-image` on this patch.
    #[inline]
    pub fn mask_cutout_one(self, shape: BoxShape) -> Self {
        self.mask_image(MaskImage::cutout_one(shape))
    }
}
