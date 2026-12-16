use std::any::Any;
use std::fmt::Debug;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, num::finite_or_zero};
use nativeview_store::{NodeId, TableValue, Transaction};
use nativeview_style::{StyleExtension, TypedStyle};

use crate::patch::{backdrop_value, shadow_value};
use crate::{BackdropFilterValue, BackgroundPatternValue, DropShadowValue, PatternKind};

#[derive(Clone, Debug, Default, PartialEq)]
struct PaintStyle<T>(T);

#[expect(
    clippy::disallowed_methods,
    reason = "typed access to the paint StyleExtension"
)]
impl<T: TableValue + Clone + Debug + PartialEq + Send + Sync + 'static> StyleExtension
    for PaintStyle<T>
{
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(self.clone())
    }

    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, _: u8) -> bool {
        if let Some(other) = other.and_then(|other| other.as_any().downcast_ref::<Self>()) {
            self.0 = other.0.clone();
        }
        true
    }

    fn clear_color_channels(&mut self, _: u8) -> bool {
        true
    }

    fn apply_to_tx(
        &self,
        prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        _: u8,
    ) {
        let prev = prev.and_then(|prev| prev.as_any().downcast_ref::<Self>());
        if prev != Some(self) {
            self.0.write(tx, node);
        }
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, _: u8) {
        tx.detach::<T::Table>(node);
    }
}

fn pattern_mut(style: &mut TypedStyle) -> &mut BackgroundPatternValue {
    let absent = style
        .extension::<PaintStyle<BackgroundPatternValue>>()
        .is_none();
    let pattern = &mut style
        .extension_mut::<PaintStyle<BackgroundPatternValue>>()
        .0;
    if absent {
        pattern.mask_angle_deg = 180.0;
    }
    pattern
}

fn set_pattern(
    style: &mut TypedStyle,
    kind: PatternKind,
    spacing: f32,
    stroke: f32,
    color: ColorRgba,
) -> &mut BackgroundPatternValue {
    let pattern = pattern_mut(style);
    pattern.kind = kind;
    pattern.spacing = finite_or_zero(spacing).max(0.0);
    pattern.stroke = finite_or_zero(stroke).max(0.0);
    pattern.color = color.into();
    pattern
}

/// Module styles for CSS paint effects.
pub trait TypedStylePaintExt: Sized {
    /// Sets a CSS drop shadow. Non-finite offsets and negative blur become zero.
    fn drop_shadow(self, offset_x: f32, offset_y: f32, blur_radius: f32, color: ColorRgba) -> Self;

    /// Sets a repeating dot-grid background pattern (`spacing` px cell, `dot_radius` px dot).
    fn pattern_dots(self, spacing: f32, dot_radius: f32, color: ColorRgba) -> Self;

    /// Sets a repeating orthogonal line-grid background pattern (`spacing` px cell, `stroke` px line).
    fn pattern_grid(self, spacing: f32, stroke: f32, color: ColorRgba) -> Self;

    /// Sets a repeating diagonal stripe background pattern (`angle_deg`, `spacing` px repeat, `stroke` px line).
    fn pattern_stripes(self, angle_deg: f32, spacing: f32, stroke: f32, color: ColorRgba) -> Self;

    /// Sets a repeating concentric ring background pattern centered at `(center_x, center_y)` in `0.0..=1.0`.
    fn pattern_rings(
        self,
        center_x: f32,
        center_y: f32,
        spacing: f32,
        stroke: f32,
        color: ColorRgba,
    ) -> Self;

    /// Applies a linear gradient fade mask (`mask-image: linear-gradient(angle, transparent start%, #000 end%)`).
    fn mask_fade(self, angle_deg: f32, start: f32, end: f32) -> Self;

    /// Sets a backdrop Gaussian blur (`backdrop-filter: blur(<px>)`) for frosted-glass surfaces.
    fn backdrop_blur(self, blur_radius: f32) -> Self;

    /// Sets a backdrop blur and saturation multiplier (`backdrop-filter: blur(<px>) saturate(<pct>%)`).
    fn backdrop_filter(self, blur_radius: f32, saturate: f32) -> Self;
}

impl TypedStylePaintExt for TypedStyle {
    #[inline]
    fn drop_shadow(
        mut self,
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        color: ColorRgba,
    ) -> Self {
        self.extension_mut::<PaintStyle<DropShadowValue>>().0 =
            shadow_value(offset_x, offset_y, blur_radius, color.into());
        self
    }

    #[inline]
    fn pattern_dots(mut self, spacing: f32, dot_radius: f32, color: ColorRgba) -> Self {
        set_pattern(&mut self, PatternKind::Dots, spacing, dot_radius, color);
        self
    }

    #[inline]
    fn pattern_grid(mut self, spacing: f32, stroke: f32, color: ColorRgba) -> Self {
        set_pattern(&mut self, PatternKind::Grid, spacing, stroke, color);
        self
    }

    #[inline]
    fn pattern_stripes(
        mut self,
        angle_deg: f32,
        spacing: f32,
        stroke: f32,
        color: ColorRgba,
    ) -> Self {
        let pattern = set_pattern(&mut self, PatternKind::Stripes, spacing, stroke, color);
        pattern.angle_deg = if angle_deg.is_finite() {
            angle_deg
        } else {
            45.0
        };
        self
    }

    #[inline]
    fn pattern_rings(
        mut self,
        center_x: f32,
        center_y: f32,
        spacing: f32,
        stroke: f32,
        color: ColorRgba,
    ) -> Self {
        let pattern = set_pattern(&mut self, PatternKind::Rings, spacing, stroke, color);
        pattern.center_x = if center_x.is_finite() {
            center_x.clamp(0.0, 1.0)
        } else {
            0.5
        };
        pattern.center_y = if center_y.is_finite() {
            center_y.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self
    }

    #[inline]
    fn mask_fade(mut self, angle_deg: f32, start: f32, end: f32) -> Self {
        let p = pattern_mut(&mut self);
        p.mask_angle_deg = if angle_deg.is_finite() {
            angle_deg
        } else {
            180.0
        };
        p.mask_start = if start.is_finite() {
            start.clamp(0.0, 1.0)
        } else {
            0.0
        };
        p.mask_end = if end.is_finite() {
            end.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[inline]
    fn backdrop_blur(self, blur_radius: f32) -> Self {
        self.backdrop_filter(blur_radius, 1.0)
    }

    #[inline]
    fn backdrop_filter(mut self, blur_radius: f32, saturate: f32) -> Self {
        self.extension_mut::<PaintStyle<BackdropFilterValue>>().0 =
            backdrop_value(blur_radius, saturate);
        self
    }
}
