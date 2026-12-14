//! Typed zero-serialization background gradient, corner-curve, clip-path, overflow-clip, and
//! scroll fading-edge builders on [`TypedStyle`].

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, SemanticColorBindings, SemanticColorSlot, Transaction};
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::shape::{
    BoxShape, Callout, Corner, CornerKind, CornerSpec, Cutout, DimCoord, EdgeNotch,
};
use crate::tokens::SemanticColor;
use nativeview_tables::tables::{ColorSchemeHint, CornerCurve, Overflow, Side};
use nativeview_tables::wide_color::WideColor;

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_COLOR_SCHEME, S_CORNER_CURVE, S_OUTLINE_COLOR,
    S_TEXT_COLOR,
};
use crate::override_mask::StyleOverrideMask;
use crate::pending_patch::ShapeBase;
use crate::TypedStyle;

impl TypedStyle {
    /// Sets a typed [`BackgroundFill`] (`Solid`, `WideSolid`, `Linear`, or `Radial`) with zero CSS
    /// string serialization.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    /// Sets an alpha-channel drop shadow (`filter: drop-shadow(...)` on web; alpha-aware layer
    /// shadow on native hosts). Non-finite offsets become `0.0`; `blur_radius` is clamped `>= 0.0`.
    #[inline]
    pub fn drop_shadow(
        mut self,
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        color: ColorRgba,
    ) -> Self {
        let ox = if offset_x.is_finite() { offset_x } else { 0.0 };
        let oy = if offset_y.is_finite() { offset_y } else { 0.0 };
        let blur = if blur_radius.is_finite() { blur_radius.max(0.0) } else { 0.0 };
        self.drop_shadow = Some((ox, oy, blur, color));
        self
    }

    /// Sets a repeating dot-grid background pattern (`spacing` px cell, `dot_radius` px dot).
    #[inline]
    pub fn pattern_dots(mut self, spacing: f32, dot_radius: f32, color: ColorRgba) -> Self {
        let p = self.background_pattern.get_or_insert_default();
        p.kind = nativeview_tables::tables::PatternKind::Dots;
        p.spacing = if spacing.is_finite() { spacing.max(0.0) } else { 0.0 };
        p.stroke = if dot_radius.is_finite() { dot_radius.max(0.0) } else { 0.0 };
        p.color = color;
        self
    }

    /// Sets a repeating orthogonal line-grid background pattern (`spacing` px cell, `stroke` px line).
    #[inline]
    pub fn pattern_grid(mut self, spacing: f32, stroke: f32, color: ColorRgba) -> Self {
        let p = self.background_pattern.get_or_insert_default();
        p.kind = nativeview_tables::tables::PatternKind::Grid;
        p.spacing = if spacing.is_finite() { spacing.max(0.0) } else { 0.0 };
        p.stroke = if stroke.is_finite() { stroke.max(0.0) } else { 0.0 };
        p.color = color;
        self
    }

    /// Sets a repeating diagonal stripe background pattern (`angle_deg`, `spacing` px repeat, `stroke` px line).
    #[inline]
    pub fn pattern_stripes(
        mut self,
        angle_deg: f32,
        spacing: f32,
        stroke: f32,
        color: ColorRgba,
    ) -> Self {
        let p = self.background_pattern.get_or_insert_default();
        p.kind = nativeview_tables::tables::PatternKind::Stripes;
        p.angle_deg = if angle_deg.is_finite() { angle_deg } else { 45.0 };
        p.spacing = if spacing.is_finite() { spacing.max(0.0) } else { 0.0 };
        p.stroke = if stroke.is_finite() { stroke.max(0.0) } else { 0.0 };
        p.color = color;
        self
    }

    /// Sets a repeating concentric ring background pattern centered at `(center_x, center_y)` in `0.0..=1.0`.
    #[inline]
    pub fn pattern_rings(
        mut self,
        center_x: f32,
        center_y: f32,
        spacing: f32,
        stroke: f32,
        color: ColorRgba,
    ) -> Self {
        let p = self.background_pattern.get_or_insert_default();
        p.kind = nativeview_tables::tables::PatternKind::Rings;
        p.center_x = if center_x.is_finite() { center_x.clamp(0.0, 1.0) } else { 0.5 };
        p.center_y = if center_y.is_finite() { center_y.clamp(0.0, 1.0) } else { 0.5 };
        p.spacing = if spacing.is_finite() { spacing.max(0.0) } else { 0.0 };
        p.stroke = if stroke.is_finite() { stroke.max(0.0) } else { 0.0 };
        p.color = color;
        self
    }

    /// Applies a linear gradient fade mask (`mask-image: linear-gradient(angle, transparent start%, #000 end%)`).
    #[inline]
    pub fn mask_fade(mut self, angle_deg: f32, start: f32, end: f32) -> Self {
        let p = self.background_pattern.get_or_insert_default();
        p.mask_angle_deg = if angle_deg.is_finite() { angle_deg } else { 180.0 };
        p.mask_start = if start.is_finite() { start.clamp(0.0, 1.0) } else { 0.0 };
        p.mask_end = if end.is_finite() { end.clamp(0.0, 1.0) } else { 1.0 };
        self
    }

    /// Sets a backdrop Gaussian blur (`backdrop-filter: blur(<px>)`) for frosted-glass surfaces.
    #[inline]
    pub fn backdrop_blur(self, blur_radius: f32) -> Self {
        self.backdrop_filter(blur_radius, 1.0)
    }

    /// Sets a backdrop blur and saturation multiplier (`backdrop-filter: blur(<px>) saturate(<pct>%)`).
    #[inline]
    pub fn backdrop_filter(mut self, blur_radius: f32, saturate: f32) -> Self {
        let blur = if blur_radius.is_finite() { blur_radius.max(0.0) } else { 0.0 };
        let sat = if saturate.is_finite() { saturate.max(0.0) } else { 1.0 };
        self.backdrop_filter = Some((blur, sat));
        self
    }

    /// Sets a wide-gamut or HDR solid background fill (`Display P3`, `Rec.2020`, `Linear sRGB`,
    /// `Linear Display P3`) with zero dense-table word overhead.
    #[inline]
    pub fn background_wide(mut self, color: WideColor) -> Self {
        self.background_fill = Some(BackgroundFill::wide_solid(color));
        self
    }

    /// Sets a Display P3 wide-gamut solid background fill (`r, g, b` in Display P3, `a` in `0..=1`).
    #[inline]
    pub fn background_display_p3(self, r: f32, g: f32, b: f32, a: f32) -> Self {
        self.background_wide(WideColor::display_p3_alpha(r, g, b, a))
    }

    /// Sets OpenType variable-font axis settings (`font-variation-settings`).
    #[inline]
    pub fn font_variations(mut self, variations: FontVariations) -> Self {
        self.font_variations = Some(variations);
        self
    }

    /// Sets or updates a single OpenType variable-font axis (e.g. `FontAxisTag::WGHT`, `650.0`).
    #[inline]
    pub fn font_variation(mut self, tag: FontAxisTag, value: f32) -> Self {
        upsert_font_variation(&mut self.font_variations, tag, value);
        self
    }

    /// Sets a typed CSS-aligned [`LinearGradient`] (`0°` = bottom->top, `90°` = left->right,
    /// `180°` = top->bottom).
    #[inline]
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    /// Sets a typed [`RadialGradient`] with normalized center (`0.0..=1.0`) and `radius`
    /// relative to box half-extent.
    #[inline]
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    /// Sets both `overflow-x` and `overflow-y` to CSS Overflow 3 [`Overflow::Clip`]
    /// (clips paint/hit-testing without creating a scroll container or zeroing flex auto min-size).
    #[inline]
    pub fn overflow_clip(self) -> Self {
        self.overflow(Overflow::Clip)
    }

    /// Sets corner rounding curve (`CornerCurve::Circular` vs `CornerCurve::Continuous` squircle).
    #[inline]
    pub fn corner_curve(mut self, curve: CornerCurve) -> Self {
        self.style.corner_curve = curve;
        self.style_mask |= S_CORNER_CURVE;
        if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape {
            let kind = corner_kind_for_curve(curve);
            for c in corners.iter_mut() {
                c.kind = kind;
            }
        }
        self
    }

    /// Sets per-subtree color-scheme hint for native OS controls and scrollbars (`color-scheme`).
    #[inline]
    pub fn color_scheme(mut self, scheme: impl Into<ColorSchemeHint>) -> Self {
        self.style.color_scheme = scheme.into();
        self.style_mask |= S_COLOR_SCHEME;
        self
    }

    /// Alias for [`Self::corner_curve`] (`border-curve: continuous`).
    #[inline]
    pub fn border_curve(self, curve: CornerCurve) -> Self {
        self.corner_curve(curve)
    }

    /// Shorthand for [`Self::corner_curve`] with [`CornerCurve::Continuous`] (Apple-style G2 squircle).
    #[inline]
    pub fn squircle(self) -> Self {
        self.corner_curve(CornerCurve::Continuous)
    }

    /// Sets a typed CSS `clip-path` basic shape ([`BoxShape`]) with zero string serialization.
    #[inline]
    pub fn clip_path(mut self, shape: BoxShape) -> Self {
        self.clip_path = Some(shape);
        self
    }

    /// Sets a unified [`BoxShape`] redefining fill, inner border, shadow, outline, overflow clip,
    /// and hit-testing geometry.
    #[inline]
    pub fn border_shape(mut self, shape: BoxShape) -> Self {
        self.border_shape = Some(shape);
        self
    }

    /// Sets the [`CornerKind`] for all four corners, promoting `border_shape` to a
    /// [`BoxShape::Rect`] while preserving any previously configured `border_radius`.
    #[inline]
    pub fn corner_shape(mut self, kind: CornerKind) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.corner_shape(kind));
        self
    }

    /// Sets explicit per-corner specifications `[TL, TR, BR, BL]` on `border_shape`.
    #[inline]
    pub fn corners(
        mut self,
        tl: CornerSpec,
        tr: CornerSpec,
        br: CornerSpec,
        bl: CornerSpec,
    ) -> Self {
        self.border_shape = Some(BoxShape::corners(tl, tr, br, bl));
        self
    }

    /// Overrides the corner radius (logical px) of a single [`Corner`], promoting `border_shape`
    /// to a [`BoxShape::Rect`] while preserving existing radii and corner kinds.
    #[inline]
    pub fn corner_radius(mut self, corner: Corner, radius: f32) -> Self {
        let shape = self.take_or_promote_border_shape();
        self.border_shape = Some(set_shape_corner_radius(shape, corner, radius));
        self
    }

    /// Overrides the [`CornerKind`] of a single [`Corner`], promoting `border_shape` to a
    /// [`BoxShape::Rect`] while preserving existing radii and other corners' kinds.
    #[inline]
    pub fn corner_kind(mut self, corner: Corner, kind: CornerKind) -> Self {
        let shape = self.take_or_promote_border_shape();
        self.border_shape = Some(set_shape_corner_kind(shape, corner, kind));
        self
    }

    /// Carves a concave [`Cutout`] out of one box [`Corner`], preserving existing corner radii.
    #[inline]
    pub fn cutout(mut self, corner: Corner, cutout: Cutout) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.cutout(corner, cutout));
        self
    }

    /// Carves a concave [`EdgeNotch`] along one box [`Side`], preserving existing corner radii.
    #[inline]
    pub fn edge_notch(mut self, side: Side, notch: EdgeNotch) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.edge_notch(side, notch));
        self
    }

    /// Adds a triangular [`Callout`] arrow along one box [`Side`], preserving existing corner radii.
    #[inline]
    pub fn callout(mut self, side: Side, callout: Callout) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.callout(side, callout));
        self
    }

    #[inline]
    fn take_or_promote_border_shape(&mut self) -> BoxShape {
        let shape = self.border_shape.take();
        ShapeBase { shape: shape.as_ref(), ..self.shape_base() }.to_shape()
    }

    /// The base shape state/conditional rule `border_shape` edits start from.
    #[inline]
    pub(crate) fn shape_base(&self) -> ShapeBase<'_> {
        let mask = self.style_mask.bits();
        ShapeBase {
            shape: self.border_shape.as_ref(),
            radius: if mask & S_BORDER_RADIUS != 0 { self.style.border_radius.max(0.0) } else { 0.0 },
            curve: if mask & S_CORNER_CURVE != 0 { self.style.corner_curve } else { CornerCurve::Circular },
        }
    }

    /// Sets scroll container `fadingEdgeLength` in logical pixels (`0.0` disables fading edges).
    #[inline]
    pub fn fading_edge_length(mut self, dp: f32) -> Self {
        self.fading_edge_length = Some(Self::sanitize(dp).max(0.0));
        self
    }

    /// Binds `Visual::background` to a store-native [`SemanticColor`] role.
    #[inline]
    pub fn bg_semantic(mut self, role: SemanticColor) -> Self {
        if self.style_mask.bits() & S_BG == 0 {
            self.style.background = ColorRgba::WHITE;
            self.style_mask |= S_BG;
        }
        self.semantic_colors.background = SemanticColorSlot::role(role.index() as u8);
        self.clear_extension_color_channels(STYLE_COLOR_BG);
        self
    }

    /// Binds `Visual::background` to a store-native [`SemanticColor`] role with alpha (`0.0..=1.0`).
    #[inline]
    pub fn bg_semantic_alpha(mut self, role: SemanticColor, alpha: f32) -> Self {
        if self.style_mask.bits() & S_BG == 0 {
            self.style.background = ColorRgba::WHITE;
            self.style_mask |= S_BG;
        }
        self.semantic_colors.background = SemanticColorSlot::role_alpha(role.index() as u8, alpha);
        self.clear_extension_color_channels(STYLE_COLOR_BG);
        self
    }

    /// Attaches a [`SemanticColor`] binding to `Visual::background` while keeping the concrete
    /// fallback color (used by `tw!` lowering).
    #[inline]
    pub fn bind_bg_semantic(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
        self.semantic_colors.background = match alpha {
            Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
            None => SemanticColorSlot::role(role.index() as u8),
        };
        self
    }

    /// Binds `Typography::color` to a store-native [`SemanticColor`] role.
    #[inline]
    pub fn color_semantic(mut self, role: SemanticColor) -> Self {
        if self.style_mask.bits() & S_TEXT_COLOR == 0 {
            self.style.text_color = ColorRgba::BLACK;
            self.style_mask |= S_TEXT_COLOR;
        }
        self.semantic_colors.text_color = SemanticColorSlot::role(role.index() as u8);
        self.clear_extension_color_channels(STYLE_COLOR_TEXT);
        self
    }

    /// Binds `Typography::color` to a store-native [`SemanticColor`] role with alpha (`0.0..=1.0`).
    #[inline]
    pub fn color_semantic_alpha(mut self, role: SemanticColor, alpha: f32) -> Self {
        if self.style_mask.bits() & S_TEXT_COLOR == 0 {
            self.style.text_color = ColorRgba::BLACK;
            self.style_mask |= S_TEXT_COLOR;
        }
        self.semantic_colors.text_color = SemanticColorSlot::role_alpha(role.index() as u8, alpha);
        self.clear_extension_color_channels(STYLE_COLOR_TEXT);
        self
    }

    /// Attaches a [`SemanticColor`] binding to `Typography::color` while keeping the concrete
    /// fallback color (used by `tw!` lowering).
    #[inline]
    pub fn bind_color_semantic(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
        self.semantic_colors.text_color = match alpha {
            Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
            None => SemanticColorSlot::role(role.index() as u8),
        };
        self
    }

    /// Binds `Visual::border_color` to a store-native [`SemanticColor`] role.
    #[inline]
    pub fn border_color_semantic(mut self, role: SemanticColor) -> Self {
        if self.style_mask.bits() & S_BORDER_COLOR == 0 {
            self.style.border_color = ColorRgba::BLACK;
            self.style_mask |= S_BORDER_COLOR;
        }
        self.semantic_colors.border_color = SemanticColorSlot::role(role.index() as u8);
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        self
    }

    /// Binds `Visual::border_color` to a store-native [`SemanticColor`] role with alpha (`0.0..=1.0`).
    #[inline]
    pub fn border_color_semantic_alpha(mut self, role: SemanticColor, alpha: f32) -> Self {
        if self.style_mask.bits() & S_BORDER_COLOR == 0 {
            self.style.border_color = ColorRgba::BLACK;
            self.style_mask |= S_BORDER_COLOR;
        }
        self.semantic_colors.border_color = SemanticColorSlot::role_alpha(role.index() as u8, alpha);
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        self
    }

    /// Attaches a [`SemanticColor`] binding to `Visual::border_color` while keeping the concrete
    /// fallback color (used by `tw!` lowering).
    #[inline]
    pub fn bind_border_color_semantic(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
        self.semantic_colors.border_color = match alpha {
            Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
            None => SemanticColorSlot::role(role.index() as u8),
        };
        self
    }

    /// Binds `Visual::outline_color` to a store-native [`SemanticColor`] role.
    #[inline]
    pub fn outline_color_semantic(mut self, role: SemanticColor) -> Self {
        if self.style_mask.bits() & S_OUTLINE_COLOR == 0 {
            self.style.outline_color = ColorRgba::BLACK;
            self.style_mask |= S_OUTLINE_COLOR;
        }
        self.semantic_colors.outline_color = SemanticColorSlot::role(role.index() as u8);
        self
    }

    /// Binds `Visual::outline_color` to a store-native [`SemanticColor`] role with alpha (`0.0..=1.0`).
    #[inline]
    pub fn outline_color_semantic_alpha(mut self, role: SemanticColor, alpha: f32) -> Self {
        if self.style_mask.bits() & S_OUTLINE_COLOR == 0 {
            self.style.outline_color = ColorRgba::BLACK;
            self.style_mask |= S_OUTLINE_COLOR;
        }
        self.semantic_colors.outline_color =
            SemanticColorSlot::role_alpha(role.index() as u8, alpha);
        self
    }

    /// Attaches a [`SemanticColor`] binding to `Visual::outline_color` while keeping the concrete
    /// fallback color (used by `tw!` lowering).
    #[inline]
    pub fn bind_outline_color_semantic(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
        self.semantic_colors.outline_color = match alpha {
            Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
            None => SemanticColorSlot::role(role.index() as u8),
        };
        self
    }

    pub(crate) fn apply_semantic_colors_layer(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let sm = self.style_mask.bits();
        if self.semantic_colors.is_empty() && tx.store().semantic_color_bindings(node).is_none() {
            return;
        }
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let mut next = tx
            .store()
            .semantic_color_bindings(node)
            .unwrap_or(SemanticColorBindings::EMPTY);
        if sm & S_BG != 0 && ov_sm & S_BG == 0 {
            next.background = self.semantic_colors.background;
        }
        if sm & S_TEXT_COLOR != 0 && ov_sm & S_TEXT_COLOR == 0 {
            next.text_color = self.semantic_colors.text_color;
        }
        if sm & S_BORDER_COLOR != 0 && ov_sm & S_BORDER_COLOR == 0 {
            next.border_color = self.semantic_colors.border_color;
        }
        if sm & S_OUTLINE_COLOR != 0 && ov_sm & S_OUTLINE_COLOR == 0 {
            next.outline_color = self.semantic_colors.outline_color;
        }
        tx.set_semantic_colors(node, next);
    }
}

#[inline]
pub(crate) const fn corner_kind_for_curve(curve: CornerCurve) -> CornerKind {
    match curve {
        CornerCurve::Circular => CornerKind::Round,
        CornerCurve::Continuous => CornerKind::Squircle,
    }
}

#[inline]
pub(crate) fn set_shape_corner_radius(mut shape: BoxShape, corner: Corner, radius: f32) -> BoxShape {
    let r = TypedStyle::sanitize(radius).max(0.0);
    if let BoxShape::Rect { ref mut corners } | BoxShape::Inset { ref mut corners, .. } = shape {
        corners[corner as usize].radius = DimCoord::px(r);
    }
    shape
}

#[inline]
pub(crate) fn set_shape_corner_kind(
    mut shape: BoxShape,
    corner: Corner,
    kind: CornerKind,
) -> BoxShape {
    if let BoxShape::Rect { ref mut corners } | BoxShape::Inset { ref mut corners, .. } = shape {
        corners[corner as usize].kind = kind;
    }
    shape
}

#[inline]
pub(crate) fn upsert_font_variation(
    slot: &mut Option<FontVariations>,
    tag: FontAxisTag,
    value: f32,
) {
    if let Some(axis) = FontVariationAxis::new(tag, value) {
        let next = match slot {
            Some(prev) => prev.with_axis(axis),
            None => FontVariations::from_axes([axis]),
        };
        *slot = Some(next);
    }
}
