//! Typed zero-serialization background gradient, corner-curve, clip-path, overflow-clip, and
//! scroll fading-edge builders on [`TypedStyle`].

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, SemanticColorBindings, SemanticColorSlot, Transaction};
use nativeview_tables::clip::ClipShape;
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use crate::tokens::SemanticColor;
use nativeview_tables::tables::{ColorSchemeHint, CornerCurve, Overflow};
use nativeview_tables::wide_color::WideColor;

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    S_BG, S_BORDER_COLOR, S_COLOR_SCHEME, S_CORNER_CURVE, S_OUTLINE_COLOR, S_TEXT_COLOR,
};
use crate::override_mask::StyleOverrideMask;
use crate::TypedStyle;

impl TypedStyle {
    /// Sets a typed [`BackgroundFill`] (`Solid`, `WideSolid`, `Linear`, or `Radial`) with zero CSS
    /// string serialization.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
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

    /// Sets a typed CSS `clip-path` basic shape ([`ClipShape`]) with zero string serialization.
    #[inline]
    pub fn clip_path(mut self, shape: ClipShape) -> Self {
        self.clip_path = Some(shape);
        self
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
