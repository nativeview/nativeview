use nativeview_abi::num::finite_or_zero;
use nativeview_store::Rgba;
use nativeview_tables::StylePatchExt;

use crate::{BackdropFilter, BackdropFilterValue, DropShadow, DropShadowValue};

pub(crate) fn shadow_value(x: f32, y: f32, blur: f32, color: Rgba) -> DropShadowValue {
    DropShadowValue {
        offset_x: finite_or_zero(x),
        offset_y: finite_or_zero(y),
        blur_radius: finite_or_zero(blur).max(0.0),
        color,
    }
}

pub(crate) fn backdrop_value(blur: f32, saturation: f32) -> BackdropFilterValue {
    BackdropFilterValue {
        blur_radius: finite_or_zero(blur).max(0.0),
        saturate: if saturation.is_finite() {
            saturation.max(0.0)
        } else {
            1.0
        },
    }
}

/// Paint-effect declarations for responsive and interaction state rules.
pub trait PaintEffectPatchExt: Sized {
    /// Sets an alpha-channel drop shadow. A transparent color removes the effect in the rule.
    fn drop_shadow(self, x: f32, y: f32, blur: f32, color: impl Into<Rgba>) -> Self;

    /// Sets backdrop blur in logical pixels and resets saturation.
    fn backdrop_blur(self, blur: f32) -> Self {
        self.backdrop_filter(blur, 1.0)
    }

    /// Sets backdrop blur and saturation. A value of `(0.0, 1.0)` removes the effect in the rule.
    fn backdrop_filter(self, blur: f32, saturation: f32) -> Self;
}

impl<P: StylePatchExt> PaintEffectPatchExt for P {
    fn drop_shadow(mut self, x: f32, y: f32, blur: f32, color: impl Into<Rgba>) -> Self {
        let value = shadow_value(x, y, blur, color.into());
        self.row_patch_mut()
            .set(DropShadow::OFFSET_X, value.offset_x)
            .set(DropShadow::OFFSET_Y, value.offset_y)
            .set(DropShadow::BLUR_RADIUS, value.blur_radius)
            .set(DropShadow::COLOR, value.color);
        self
    }

    fn backdrop_filter(mut self, blur: f32, saturation: f32) -> Self {
        let value = backdrop_value(blur, saturation);
        self.row_patch_mut()
            .set(BackdropFilter::BLUR_RADIUS, value.blur_radius)
            .set(BackdropFilter::SATURATE, value.saturate);
        self
    }
}
