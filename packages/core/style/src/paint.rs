//! Typed zero-serialization background gradient, corner-curve, clip-path, overflow-clip, and
//! scroll fading-edge builders on [`TypedStyle`].

use crate::origins;
use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, SemanticColorBindings, SemanticColorSlot, Transaction};
use nativeview_tables::font_settings::{FontTag, FontVariationAxis, FontVariations};
use nativeview_tables::paint::{
    BackgroundFill, ConicGradient, GradientStop, LinearGradient, RadialGradient,
};
use nativeview_engine::shape::{BoxShapeExt, Callout, Cutout, EdgeNotch};
use nativeview_tables::shape::{BoxShape, Corner, CornerKind, CornerSpec, DimCoord};
use crate::tokens::SemanticColor;
use nativeview_tables::tables::{
    ColorSchemeHint, CornerCurve, CornerRadiusMode, CornerShapeKind, Overflow, Scrollbars, Side,
};
use nativeview_tables::wide_color::WideColor;

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_COLOR_SCHEME, S_CORNERS_LOGICAL, S_CORNER_CURVE,
    S_CORNER_RADIUS_MODE, S_CORNER_SHAPE, S_OUTLINE_COLOR, S_TEXT_COLOR,
};
use crate::mask::overrides::StyleOverrideMask;
use crate::pending_patch::RuleBase;
use crate::TypedStyle;

#[origins(writes)]
impl TypedStyle {
    /// Sets a typed [`BackgroundFill`] (`Solid`, `WideSolid`, `Linear`, or `Radial`) with zero CSS
    /// string serialization.
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.extra_mut().background_fill = Some(fill);
        self
    }

    /// Sets a wide-gamut or HDR solid background fill (`Display P3`, `Rec.2020`, `Linear sRGB`,
    /// `Linear Display P3`) with zero dense-table word overhead.
    pub fn background_wide(mut self, color: WideColor) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.extra_mut().background_fill = Some(BackgroundFill::wide_solid(color));
        self
    }

    /// Sets a Display P3 wide-gamut solid background fill (`r, g, b` in Display P3, `a` in `0..=1`).
    pub fn background_display_p3(self, r: f32, g: f32, b: f32, a: f32) -> Self {
        self.background_wide(WideColor::display_p3_alpha(r, g, b, a))
    }

    /// Sets OpenType variable-font axis settings (`font-variation-settings`).
    pub fn font_variations(mut self, variations: FontVariations) -> Self {
        nativeview_tables::usage::FONT_SETTINGS.mark();
        self.extra_mut().font_variations = Some(variations);
        self
    }

    /// Sets or updates a single OpenType variable-font axis (e.g. `FontTag::WGHT`, `650.0`).
    pub fn font_variation(mut self, tag: FontTag, value: f32) -> Self {
        nativeview_tables::usage::FONT_SETTINGS.mark();
        upsert_font_variation(&mut self.extra_mut().font_variations, tag, value);
        self
    }

    /// Sets a typed CSS-aligned [`LinearGradient`] (`0°` = bottom->top, `90°` = left->right,
    /// `180°` = top->bottom).
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.extra_mut().background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    /// Sets a typed [`RadialGradient`] with normalized center (`0.0..=1.0`) and `radius`
    /// relative to box half-extent.
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.extra_mut().background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    /// Sets a typed CSS-aligned [`ConicGradient`] with normalized center (`0.0..=1.0`) and
    /// `start_angle_rad` in radians clockwise from 12 o'clock.
    pub fn conic_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        start_angle_rad: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.extra_mut().background_fill = Some(BackgroundFill::Conic(ConicGradient::new(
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

    /// Sets both `overflow-x` and `overflow-y` to CSS Overflow 3 [`Overflow::Clip`]
    /// (clips paint/hit-testing without creating a scroll container or zeroing flex auto min-size).
    #[inline]
    pub fn overflow_clip(self) -> Self {
        self.overflow(Overflow::Clip)
    }

    /// Sets corner rounding curve (`CornerCurve::Circular` vs `CornerCurve::Continuous` squircle).
    pub fn corner_curve(mut self, curve: CornerCurve) -> Self {
        if curve != CornerCurve::Circular {
            nativeview_tables::usage::BOX_SHAPE.mark();
        }
        self.style.corner_curve = curve;
        self.style.corner_shape = CornerShapeKind::Round;
        self.style_mask |= S_CORNER_CURVE | S_CORNER_SHAPE;
        if self
            .extra
            .as_deref()
            .is_some_and(|e| matches!(e.border_shape, Some(BoxShape::Rect { .. })))
            && let Some(BoxShape::Rect { ref mut corners }) = self.extra_mut().border_shape
        {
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
        let hint = scheme.into();
        if hint != ColorSchemeHint::Auto {
            nativeview_tables::usage::COLOR_SCHEME.mark();
        }
        self.style.color_scheme = hint;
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
    pub fn clip_path(mut self, shape: BoxShape) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        self.extra_mut().clip_path = Some(shape);
        self
    }

    /// Sets CSS `clip-path: path('<svg_d>')` from an SVG path data string.
    ///
    /// Empty or degenerate paths resolve to `BoxShape::None`.
    pub fn clip_path_svg(self, d: impl AsRef<str>) -> Self {
        self.clip_path(BoxShape::from_svg_path(d.as_ref()))
    }

    /// Explicitly clears CSS `clip-path` to `none` (`BoxShape::None`).
    pub fn clip_path_none(self) -> Self {
        self.clip_path(BoxShape::None)
    }

    /// Sets CSS `mask-image` + `mask-mode` (`Visual::mask_image`).
    pub fn mask_image(mut self, mask: nativeview_tables::tables::MaskImage) -> Self {
        nativeview_tables::usage::MASK_IMAGE.mark();
        self.extra_mut().mask_image = Some(Some(mask));
        self
    }

    /// Explicitly clears CSS `mask-image` to `none`.
    pub fn mask_none(mut self) -> Self {
        nativeview_tables::usage::MASK_IMAGE.mark();
        self.extra_mut().mask_image = Some(None);
        self
    }

    /// Sets a linear gradient CSS `mask-image` (`angle_deg` clockwise from 12 o'clock).
    pub fn mask_linear(
        self,
        angle_deg: f32,
        stops: impl Into<std::sync::Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::linear(angle_deg, stops))
    }

    /// Sets a radial gradient CSS `mask-image` with normalized center `(cx, cy)` and half-extent
    /// radii `(rx, ry)`.
    pub fn mask_radial(
        self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        stops: impl Into<std::sync::Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::radial(cx, cy, rx, ry, stops))
    }

    /// Sets a conic (sweep) gradient CSS `mask-image` (`start_angle_rad` clockwise from 12 o'clock).
    pub fn mask_conic(
        self,
        cx: f32,
        cy: f32,
        start_angle_rad: f32,
        stops: impl Into<std::sync::Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::conic(cx, cy, start_angle_rad, stops))
    }

    /// Sets a validated external/asset URI CSS `mask-image`.
    pub fn mask_url(self, uri: impl Into<std::sync::Arc<str>>) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::image(uri))
    }

    /// Punches transparent holes matching `shapes` out of this node and its descendants
    /// (`clip_to_box: false` — descendants overflowing the box stay visible outside holes).
    pub fn mask_cutout(self, shapes: impl Into<std::sync::Arc<[BoxShape]>>) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::cutout(shapes))
    }

    /// Punches transparent holes matching `shapes` and clips paint/hit-testing to the border box.
    pub fn mask_cutout_clipped(self, shapes: impl Into<std::sync::Arc<[BoxShape]>>) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::cutout_clipped(shapes))
    }

    /// Convenience for [`Self::mask_cutout`] with a single [`BoxShape`] hole.
    pub fn mask_cutout_one(self, shape: BoxShape) -> Self {
        self.mask_image(nativeview_tables::tables::MaskImage::cutout_one(shape))
    }

    /// Sets a unified [`BoxShape`] redefining fill, inner border, shadow, outline, overflow clip,
    /// and hit-testing geometry (resetting `corner_radius_mode` to `Explicit`).
    pub fn border_shape(mut self, shape: BoxShape) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        self.style.corner_radius_mode = CornerRadiusMode::Explicit;
        self.style_mask |= S_CORNER_RADIUS_MODE;
        self.extra_mut().border_shape = Some(shape);
        self
    }

    /// Sets the uniform [`CornerKind`] for all four corners.
    ///
    /// Named keyword kinds (`Round`, `Squircle`, `Bevel`, `Scoop`, `Notch`) write directly to
    /// `Visual::corner_shape` (0 heap allocations) and compose dynamically with per-corner
    /// `rounded-*` and independent conditional rules. Parameterized kinds (`Superellipse`,
    /// `Smooth`) promote `border_shape` to [`BoxShape::Rect`].
    pub fn corner_shape(mut self, kind: CornerKind) -> Self {
        if let Some(csk) = CornerShapeKind::from_corner_kind(kind) {
            return self.corner_shape_kind(csk);
        }
        nativeview_tables::usage::BOX_SHAPE.mark();
        let base = self.take_or_promote_border_shape();
        self.style.corner_shape = CornerShapeKind::Round;
        self.style_mask |= S_CORNER_SHAPE;
        self.extra_mut().border_shape = Some(base.corner_shape(kind));
        self
    }

    /// Sets explicit per-corner specifications `[TL, TR, BR, BL]` on `border_shape`.
    pub fn corners(
        mut self,
        tl: CornerSpec,
        tr: CornerSpec,
        br: CornerSpec,
        bl: CornerSpec,
    ) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        self.style.corner_shape = CornerShapeKind::Round;
        self.style.corners_logical = false;
        self.style.corner_radius_mode = CornerRadiusMode::Explicit;
        self.style_mask |= S_CORNER_SHAPE | S_CORNERS_LOGICAL | S_CORNER_RADIUS_MODE;
        self.extra_mut().border_shape = Some(BoxShape::corners(tl, tr, br, bl));
        self
    }

    /// Overrides the corner radius (logical px) of a single [`Corner`], promoting `border_shape`
    /// to a [`BoxShape::Rect`] while preserving existing radii and composable `corner_shape`.
    pub fn corner_radius(mut self, corner: Corner, radius: f32) -> Self {
        let base_r = if self.style_mask.bits() & S_BORDER_RADIUS != 0 {
            self.style.border_radius.max(0.0)
        } else {
            0.0
        };
        let shape = match self.extra.as_deref().and_then(|e| e.border_shape.as_ref()) {
            Some(s) if !s.is_none() => s.clone(),
            _ => BoxShape::Rect { corners: [CornerSpec::new(base_r, CornerKind::Round); 4] },
        };
        self.extra_mut().border_shape = Some(set_shape_corner_radius(shape, corner, radius));
        self.style.corners_logical = false;
        self.style.corner_radius_mode = CornerRadiusMode::Explicit;
        self.style_mask |= S_CORNERS_LOGICAL | S_CORNER_RADIUS_MODE;
        self
    }

    /// Overrides the [`CornerKind`] of a single [`Corner`], promoting `border_shape` to a
    /// [`BoxShape::Rect`] while preserving existing radii and other corners' kinds.
    pub fn corner_kind(mut self, corner: Corner, kind: CornerKind) -> Self {
        let shape = self.take_or_promote_border_shape();
        self.style.corner_shape = CornerShapeKind::Round;
        self.style_mask |= S_CORNER_SHAPE;
        self.extra_mut().border_shape = Some(set_shape_corner_kind(shape, corner, kind));
        self
    }

    /// Carves a concave [`Cutout`] out of one box [`Corner`], preserving existing corner radii.
    pub fn cutout(mut self, corner: Corner, cutout: Cutout) -> Self {
        let base = self.take_or_promote_border_shape();
        self.extra_mut().border_shape = Some(base.cutout(corner, cutout));
        self
    }

    /// Carves a concave [`EdgeNotch`] along one box [`Side`], preserving existing corner radii.
    pub fn edge_notch(mut self, side: Side, notch: EdgeNotch) -> Self {
        let base = self.take_or_promote_border_shape();
        self.extra_mut().border_shape = Some(base.edge_notch(side, notch));
        self
    }

    /// Adds a triangular [`Callout`] arrow along one box [`Side`], preserving existing corner radii.
    pub fn callout(mut self, side: Side, callout: Callout) -> Self {
        let base = self.take_or_promote_border_shape();
        self.extra_mut().border_shape = Some(base.callout(side, callout));
        self
    }

    fn take_or_promote_border_shape(&mut self) -> BoxShape {
        let shape = if self.extra.as_deref().is_some_and(|e| e.border_shape.is_some()) {
            self.extra_mut().border_shape.take()
        } else {
            None
        };
        RuleBase { shape: shape.as_ref(), ..self.rule_base() }.to_shape()
    }

    /// The base values state/conditional rule edits (`border_shape` corners, filter functions)
    /// start from.
    pub(crate) fn rule_base(&self) -> RuleBase<'_> {
        let mask = self.style_mask.bits();
        let ex = self.extra.as_deref();
        RuleBase {
            shape: ex.and_then(|e| e.border_shape.as_ref()),
            box_borders: ex.and_then(|e| e.box_borders.as_ref()),
            radius: if mask & S_BORDER_RADIUS != 0 { self.style.border_radius.max(0.0) } else { 0.0 },
            curve: if mask & S_CORNER_CURVE != 0 { self.style.corner_curve } else { CornerCurve::Circular },
            corner_shape: if mask & S_CORNER_SHAPE != 0 {
                self.style.corner_shape
            } else {
                CornerShapeKind::Round
            },
            filter: ex.and_then(|e| e.filter.as_deref()),
            backdrop_filter: ex.and_then(|e| e.backdrop_filter.as_deref()),
            extensions: &self.extension,
        }
    }

    /// Sets scroll container `fadingEdgeLength` in logical pixels (`0.0` disables fading edges).
    pub fn fading_edge_length(mut self, dp: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().fading_edge_length = Some(Self::sanitize(dp).max(0.0));
        self
    }

    /// Sets `Scroll::scrollbars` (`Auto`, `Always`, `Never`).
    pub fn scrollbars(mut self, mode: Scrollbars) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scrollbars = Some(mode);
        self
    }

    /// Hides scrollbars visually while keeping scrolling functional (`Scrollbars::Never`).
    pub fn scrollbar_none(self) -> Self {
        self.scrollbars(Scrollbars::Never)
    }

    /// Uses platform-default automatic scrollbars (`Scrollbars::Auto`).
    pub fn scrollbar_auto(self) -> Self {
        self.scrollbars(Scrollbars::Auto)
    }

    /// Always reserves or displays scrollbars (`Scrollbars::Always`).
    pub fn scrollbar_always(self) -> Self {
        self.scrollbars(Scrollbars::Always)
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
        if !nativeview_tables::usage::token_palette_used() {
            return;
        }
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
    tag: FontTag,
    value: f32,
) {
    if let Some(axis) = FontVariationAxis::new(tag, value) {
        let next = match slot {
            Some(prev) => prev.with(axis),
            None => FontVariations::new([axis]),
        };
        *slot = Some(next);
    }
}
