//! Per-side border overrides, border/outline stroke styles, per-corner/logical radii, and
//! decoupled layout-neutral focus ring builders on [`TypedStyle`].

use crate::origins;
use nativeview_abi::ColorRgba;
use nativeview_store::{Rgba, SemanticColorSlot};
use nativeview_tables::shape::{BoxShape, Corner, CornerKind, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    BorderCornerJoin, BorderStyle, BoxBorders, CornerCurve, CornerRadiusMode, CornerShapeKind,
    DashPattern,
};

use crate::mask::{
    S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_BORDER_STYLE, S_CORNERS_LOGICAL, S_CORNER_CURVE,
    S_CORNER_RADIUS_MODE, S_CORNER_SHAPE, S_OUTLINE_STYLE,
};
use crate::tokens::SemanticColor;
use crate::TypedStyle;

#[inline]
pub(crate) fn semantic_slot(role: SemanticColor, alpha: Option<f32>) -> SemanticColorSlot {
    match alpha {
        Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
        None => SemanticColorSlot::role(role.index() as u8),
    }
}

#[inline]
pub(crate) fn set_box_side_color(
    bb: &mut nativeview_tables::tables::BoxBorders,
    idx: usize,
    color: ColorRgba,
    logical_inline: bool,
) {
    if idx == 1 || idx == 3 {
        bb.logical_inline = logical_inline;
    }
    bb.set_side_color(idx, Rgba::from(color));
}

#[inline]
pub(crate) fn set_box_side_color_semantic(
    bb: &mut nativeview_tables::tables::BoxBorders,
    idx: usize,
    fallback: ColorRgba,
    role: SemanticColor,
    alpha: Option<f32>,
    logical_inline: bool,
) {
    if idx == 1 || idx == 3 {
        bb.logical_inline = logical_inline;
    }
    bb.set_side_color_semantic(idx, Rgba::from(fallback), semantic_slot(role, alpha));
}

#[inline]
pub(crate) fn set_box_side_style(
    bb: &mut nativeview_tables::tables::BoxBorders,
    idx: usize,
    style: BorderStyle,
    logical_inline: bool,
) {
    if idx == 1 || idx == 3 {
        bb.logical_inline = logical_inline;
    }
    bb.set_side_style(idx, style);
}

#[inline]
pub(crate) fn bind_box_ring_color_semantic(
    bb: &mut nativeview_tables::tables::BoxBorders,
    role: SemanticColor,
    alpha: Option<f32>,
) {
    let fallback = bb.ring_color;
    bb.set_ring_color_semantic(fallback, semantic_slot(role, alpha));
}

#[inline]
pub(crate) fn bind_box_ring_offset_color_semantic(
    bb: &mut nativeview_tables::tables::BoxBorders,
    role: SemanticColor,
    alpha: Option<f32>,
) {
    let fallback = bb.ring_offset_color;
    bb.set_ring_offset_color_semantic(fallback, semantic_slot(role, alpha));
}

#[inline]
pub(crate) fn clear_box_ring(bb: &mut nativeview_tables::tables::BoxBorders) {
    bb.set_ring_width(0.0);
    bb.set_ring_color(Rgba::TRANSPARENT);
    bb.set_ring_offset_width(0.0);
    bb.set_ring_offset_color(Rgba::TRANSPARENT);
    bb.set_ring_inset(false);
}

#[origins(writes)]
impl TypedStyle {
    #[inline]
    pub(crate) fn box_borders_mut(&mut self) -> &mut BoxBorders {
        nativeview_tables::usage::BOX_BORDERS.mark();
        self.extra_mut()
            .box_borders
            .get_or_insert(BoxBorders::EMPTY)
    }

    // --- Uniform border / outline styles ---

    /// Sets uniform `border-style` (`Solid`, `Dashed`, `Dotted`, `Double`, `None`), clearing any
    /// earlier per-side style overrides in `box_borders` (CSS last-writer-wins).
    #[inline]
    pub fn border_style(mut self, style: BorderStyle) -> Self {
        self.style.border_style = style;
        self.style_mask |= S_BORDER_STYLE;
        if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
            && let Some(ref mut bb) = self.extra_mut().box_borders
        {
            bb.clear_side_styles();
        }
        self
    }

    /// Sets `outline-style` (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
    #[inline]
    pub fn outline_style(mut self, style: BorderStyle) -> Self {
        self.style.outline_style = style;
        self.style_mask |= S_OUTLINE_STYLE;
        self
    }

    /// Sets composable uniform `Visual::corner_shape` (`Round`, `Squircle`, `Bevel`, `Scoop`,
    /// `Notch`, `Square`) without allocating or baking `BoxShape::Rect`.
    #[inline]
    pub fn corner_shape_kind(mut self, kind: CornerShapeKind) -> Self {
        if kind != CornerShapeKind::Round {
            nativeview_tables::usage::BOX_SHAPE.mark();
        }
        self.style.corner_shape = kind;
        self.style_mask |= S_CORNER_SHAPE;
        if kind == CornerShapeKind::Round {
            self.style.corner_curve = CornerCurve::Circular;
            self.style_mask |= S_CORNER_CURVE;
        }
        self
    }

    /// Shorthand for `corner_shape_kind(CornerShapeKind::Square)` (`corner-square`).
    #[inline]
    pub fn corner_square(self) -> Self {
        self.corner_shape_kind(CornerShapeKind::Square)
    }

    /// Sets `Visual::corner_radius_mode` (`Explicit` vs `Concentric`).
    #[inline]
    pub fn corner_radius_mode(mut self, mode: CornerRadiusMode) -> Self {
        if mode == CornerRadiusMode::Concentric {
            nativeview_tables::usage::CONCENTRIC_CORNERS.mark();
        }
        self.style.corner_radius_mode = mode;
        self.style_mask |= S_CORNER_RADIUS_MODE;
        self
    }

    /// Computes per-corner radii concentrically from the nearest rounded ancestor (or display
    /// corner radii), with a `0.0` minimum floor (`rounded-concentric`).
    #[inline]
    pub fn rounded_concentric(mut self) -> Self {
        self.style.border_radius = 0.0;
        self.style_mask |= S_BORDER_RADIUS;
        if self.extra.as_deref().is_some_and(|e| e.border_shape.is_some()) {
            self.extra_mut().border_shape = None;
        }
        self.corner_radius_mode(CornerRadiusMode::Concentric)
    }

    /// Computes per-corner radii concentrically from the nearest rounded ancestor (or display
    /// corner radii), clamping each corner below at `min_radius` (`rounded-concentric-[<len>]`).
    #[inline]
    pub fn rounded_concentric_min(mut self, min_radius: f32) -> Self {
        self.style.border_radius = if min_radius.is_finite() { min_radius.max(0.0) } else { 0.0 };
        self.style_mask |= S_BORDER_RADIUS;
        if self.extra.as_deref().is_some_and(|e| e.border_shape.is_some()) {
            self.extra_mut().border_shape = None;
        }
        self.corner_radius_mode(CornerRadiusMode::Concentric)
    }

    /// Sets `Visual::border_corner_join` (`FlatClip` vs `FollowCurve`).
    #[inline]
    pub fn border_corner_join(mut self, join: BorderCornerJoin) -> Self {
        self.style.border_corner_join = join;
        self.style_mask |= S_BORDER_CORNER_JOIN;
        self
    }

    /// Opts isolated 1-sided / opposite-sided solid borders into raw CSS inner-arc curving (`border-follow-curve`).
    #[inline]
    pub fn border_follow_curve(self) -> Self {
        self.border_corner_join(BorderCornerJoin::FollowCurve)
    }

    /// Clips isolated 1-sided / opposite-sided solid borders flat and flush to the outer contour (`border-flat-clip`, default).
    #[inline]
    pub fn border_flat_clip(self) -> Self {
        self.border_corner_join(BorderCornerJoin::FlatClip)
    }

    /// Sets custom dashed border geometry (`on`, `off`, `cap`, `align`) on `Visual::box_borders`.
    #[inline]
    pub fn border_dash(mut self, pattern: DashPattern) -> Self {
        self.box_borders_mut().set_dash(pattern);
        self
    }

    // --- Per-corner / per-side / logical border radii ---

    fn set_corners_radius(mut self, corner_mask: u8, radius: f32, logical: bool) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        let r = Self::sanitize(radius).max(0.0);
        let base_r = if self.style_mask.bits() & crate::mask::S_BORDER_RADIUS != 0 {
            self.style.border_radius.max(0.0)
        } else {
            0.0
        };
        let mut shape = match self.extra.as_deref().and_then(|e| e.border_shape.as_ref()) {
            Some(s) if !s.is_none() => s.clone(),
            _ => BoxShape::Rect { corners: [CornerSpec::new(base_r, CornerKind::Round); 4] },
        };
        if let BoxShape::Rect { ref mut corners } | BoxShape::Inset { ref mut corners, .. } = shape {
            for (i, corner) in corners.iter_mut().enumerate() {
                if (corner_mask & (1u8 << i)) != 0 {
                    corner.radius = DimCoord::px(r);
                }
            }
        }
        self.extra_mut().border_shape = Some(shape);
        self.style.corners_logical = logical;
        self.style.corner_radius_mode = CornerRadiusMode::Explicit;
        self.style_mask |= S_CORNERS_LOGICAL | S_CORNER_RADIUS_MODE;
        self
    }

    /// Sets top-left and top-right corner radii (`rounded-t-*`).
    #[inline]
    pub fn rounded_top(self, radius: f32) -> Self {
        self.set_corners_radius(0b0011, radius, false)
    }

    /// Sets top-right and bottom-right corner radii (`rounded-r-*`).
    #[inline]
    pub fn rounded_right(self, radius: f32) -> Self {
        self.set_corners_radius(0b0110, radius, false)
    }

    /// Sets bottom-right and bottom-left corner radii (`rounded-b-*`).
    #[inline]
    pub fn rounded_bottom(self, radius: f32) -> Self {
        self.set_corners_radius(0b1100, radius, false)
    }

    /// Sets top-left and bottom-left corner radii (`rounded-l-*`).
    #[inline]
    pub fn rounded_left(self, radius: f32) -> Self {
        self.set_corners_radius(0b1001, radius, false)
    }

    /// Sets logical inline-start corner radii (`rounded-s-*`: TL+BL in LTR, TR+BR in RTL).
    #[inline]
    pub fn rounded_start(self, radius: f32) -> Self {
        self.set_corners_radius(0b1001, radius, true)
    }

    /// Sets logical inline-end corner radii (`rounded-e-*`: TR+BR in LTR, TL+BL in RTL).
    #[inline]
    pub fn rounded_end(self, radius: f32) -> Self {
        self.set_corners_radius(0b0110, radius, true)
    }

    /// Sets logical start-start corner radius (`rounded-ss-*`).
    #[inline]
    pub fn rounded_ss(self, radius: f32) -> Self {
        self.set_corners_radius(1 << (Corner::TopLeft as u8), radius, true)
    }

    /// Sets logical start-end corner radius (`rounded-se-*`).
    #[inline]
    pub fn rounded_se(self, radius: f32) -> Self {
        self.set_corners_radius(1 << (Corner::TopRight as u8), radius, true)
    }

    /// Sets logical end-end corner radius (`rounded-ee-*`).
    #[inline]
    pub fn rounded_ee(self, radius: f32) -> Self {
        self.set_corners_radius(1 << (Corner::BottomRight as u8), radius, true)
    }

    /// Sets logical end-start corner radius (`rounded-es-*`).
    #[inline]
    pub fn rounded_es(self, radius: f32) -> Self {
        self.set_corners_radius(1 << (Corner::BottomLeft as u8), radius, true)
    }

    // --- Per-side border overrides ---

    /// Replaces the style's [`BoxBorders`] resource directly.
    #[inline]
    pub fn box_borders(mut self, borders: BoxBorders) -> Self {
        nativeview_tables::usage::BOX_BORDERS.mark();
        let ex = self.extra_mut();
        ex.box_borders = Some(borders);
        ex.stripe_edit = None;
        self
    }

    /// Sets per-side border width for side `idx` (`0=Top, 1=Right/End, 2=Bottom, 3=Left/Start`).
    #[inline]
    pub fn border_side_width(mut self, idx: usize, width: f32, logical_inline: bool) -> Self {
        let w = Self::sanitize(width).max(0.0);
        let bb = self.box_borders_mut();
        if idx == 1 || idx == 3 {
            bb.logical_inline = logical_inline;
        }
        bb.set_side_width(idx, w);
        self
    }

    /// Sets per-side border color for side `idx` (`0=Top, 1=Right/End, 2=Bottom, 3=Left/Start`).
    #[inline]
    pub fn border_side_color(mut self, idx: usize, color: ColorRgba, logical_inline: bool) -> Self {
        set_box_side_color(self.box_borders_mut(), idx, color, logical_inline);
        self
    }

    /// Sets per-side border semantic color binding for side `idx` (`0=Top, 1=Right/End, 2=Bottom, 3=Left/Start`).
    #[inline]
    pub fn border_side_color_semantic(
        mut self,
        idx: usize,
        fallback: ColorRgba,
        role: SemanticColor,
        alpha: Option<f32>,
        logical_inline: bool,
    ) -> Self {
        set_box_side_color_semantic(self.box_borders_mut(), idx, fallback, role, alpha, logical_inline);
        self
    }

    /// Sets per-side border style for side `idx` (`0=Top, 1=Right/End, 2=Bottom, 3=Left/Start`).
    #[inline]
    pub fn border_side_style(
        mut self,
        idx: usize,
        style: BorderStyle,
        logical_inline: bool,
    ) -> Self {
        set_box_side_style(self.box_borders_mut(), idx, style, logical_inline);
        self
    }

    /// Sets top border width in logical points (`border-t-*`).
    #[inline]
    pub fn border_top_width(self, width: f32) -> Self { self.border_side_width(0, width, false) }
    /// Sets right border width in logical points (`border-r-*`).
    #[inline]
    pub fn border_right_width(self, width: f32) -> Self { self.border_side_width(1, width, false) }
    /// Sets bottom border width in logical points (`border-b-*`).
    #[inline]
    pub fn border_bottom_width(self, width: f32) -> Self { self.border_side_width(2, width, false) }
    /// Sets left border width in logical points (`border-l-*`).
    #[inline]
    pub fn border_left_width(self, width: f32) -> Self { self.border_side_width(3, width, false) }
    /// Sets horizontal (`left` and `right`) border widths (`border-x-*`).
    #[inline]
    pub fn border_x_width(self, width: f32) -> Self {
        self.border_side_width(3, width, false).border_side_width(1, width, false)
    }
    /// Sets vertical (`top` and `bottom`) border widths (`border-y-*`).
    #[inline]
    pub fn border_y_width(self, width: f32) -> Self {
        self.border_side_width(0, width, false).border_side_width(2, width, false)
    }
    /// Sets logical inline-start border width (`border-s-*`).
    #[inline]
    pub fn border_start_width(self, width: f32) -> Self { self.border_side_width(3, width, true) }
    /// Sets logical inline-end border width (`border-e-*`).
    #[inline]
    pub fn border_end_width(self, width: f32) -> Self { self.border_side_width(1, width, true) }

    /// Sets top border color (`border-t-<color>`).
    #[inline]
    pub fn border_top_color(self, color: ColorRgba) -> Self { self.border_side_color(0, color, false) }
    /// Sets right border color (`border-r-<color>`).
    #[inline]
    pub fn border_right_color(self, color: ColorRgba) -> Self { self.border_side_color(1, color, false) }
    /// Sets bottom border color (`border-b-<color>`).
    #[inline]
    pub fn border_bottom_color(self, color: ColorRgba) -> Self { self.border_side_color(2, color, false) }
    /// Sets left border color (`border-l-<color>`).
    #[inline]
    pub fn border_left_color(self, color: ColorRgba) -> Self { self.border_side_color(3, color, false) }
    /// Sets horizontal (`left` and `right`) border colors (`border-x-<color>`).
    #[inline]
    pub fn border_x_color(self, color: ColorRgba) -> Self {
        self.border_side_color(3, color, false).border_side_color(1, color, false)
    }
    /// Sets vertical (`top` and `bottom`) border colors (`border-y-<color>`).
    #[inline]
    pub fn border_y_color(self, color: ColorRgba) -> Self {
        self.border_side_color(0, color, false).border_side_color(2, color, false)
    }
    /// Sets logical inline-start border color (`border-s-<color>`).
    #[inline]
    pub fn border_start_color(self, color: ColorRgba) -> Self { self.border_side_color(3, color, true) }
    /// Sets logical inline-end border color (`border-e-<color>`).
    #[inline]
    pub fn border_end_color(self, color: ColorRgba) -> Self { self.border_side_color(1, color, true) }

    // --- Decoupled layout-neutral focus / accent rings (`Visual::box_borders`) ---

    /// Sets a decoupled layout-neutral focus ring (`ring_width` + `ring_color`) without touching
    /// `Visual::outline_*` (`[INV:ui-focus-ring-outline]`).
    #[inline]
    pub fn ring(mut self, width: f32, color: ColorRgba) -> Self {
        let w = Self::sanitize(width).max(0.0);
        let bb = self.box_borders_mut();
        bb.set_ring_width(w);
        bb.set_ring_color(Rgba::from(color));
        self
    }

    /// Sets decoupled focus ring width in logical points (`ring-*`).
    #[inline]
    pub fn ring_width(mut self, width: f32) -> Self {
        let w = Self::sanitize(width).max(0.0);
        self.box_borders_mut().set_ring_width(w);
        self
    }

    /// Sets decoupled focus ring color (`ring-<color>`).
    #[inline]
    pub fn ring_color(mut self, color: ColorRgba) -> Self {
        self.box_borders_mut().set_ring_color(Rgba::from(color));
        self
    }

    /// Binds decoupled focus ring color to a store-native [`SemanticColor`] role.
    #[inline]
    pub fn ring_color_semantic(mut self, role: SemanticColor) -> Self {
        self.box_borders_mut().set_ring_color_semantic(
            Rgba::BLACK,
            SemanticColorSlot::role(role.index() as u8),
        );
        self
    }

    /// Binds decoupled focus ring color to a store-native [`SemanticColor`] role with alpha.
    #[inline]
    pub fn ring_color_semantic_alpha(mut self, role: SemanticColor, alpha: f32) -> Self {
        self.box_borders_mut().set_ring_color_semantic(
            Rgba::BLACK,
            SemanticColorSlot::role_alpha(role.index() as u8, alpha),
        );
        self
    }

    /// Attaches a [`SemanticColor`] binding to decoupled focus ring color while keeping fallback
    /// `ring_color` (used by `tw!` lowering).
    #[inline]
    pub fn bind_ring_color_semantic(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
        bind_box_ring_color_semantic(self.box_borders_mut(), role, alpha);
        self
    }

    /// Sets the offset gap width between the border edge and the decoupled focus ring (`ring-offset-*`).
    #[inline]
    pub fn ring_offset(mut self, px: f32) -> Self {
        let o = Self::sanitize(px).max(0.0);
        self.box_borders_mut().set_ring_offset_width(o);
        self
    }

    /// Sets the offset band fill color (`ring-offset-<color>`).
    #[inline]
    pub fn ring_offset_color(mut self, color: ColorRgba) -> Self {
        self.box_borders_mut().set_ring_offset_color(Rgba::from(color));
        self
    }

    /// Binds focus ring offset band color to a store-native [`SemanticColor`] role.
    #[inline]
    pub fn ring_offset_color_semantic(mut self, role: SemanticColor) -> Self {
        self.box_borders_mut().set_ring_offset_color_semantic(
            Rgba::TRANSPARENT,
            SemanticColorSlot::role(role.index() as u8),
        );
        self
    }

    /// Attaches a [`SemanticColor`] binding to focus ring offset color while keeping fallback
    /// `ring_offset_color` (used by `tw!` lowering).
    #[inline]
    pub fn bind_ring_offset_color_semantic(
        mut self,
        role: SemanticColor,
        alpha: Option<f32>,
    ) -> Self {
        bind_box_ring_offset_color_semantic(self.box_borders_mut(), role, alpha);
        self
    }

    /// Marks the decoupled focus ring as painting inset (`ring-inset`).
    #[inline]
    pub fn ring_inset(mut self, inset: bool) -> Self {
        self.box_borders_mut().set_ring_inset(inset);
        self
    }

    /// Explicitly removes any decoupled focus ring (`ring_width = 0, ring_offset_width = 0, inset = false`).
    #[inline]
    pub fn ring_none(mut self) -> Self {
        clear_box_ring(self.box_borders_mut());
        self
    }
}
