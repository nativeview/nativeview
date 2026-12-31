//! Per-side border overrides, per-corner/logical radii, composable `corner_shape`, and decoupled
//! focus ring builders on [`PendingStylePatch`].

use nativeview_abi::ColorRgba;
use nativeview_store::Rgba;
use nativeview_tables::shape::Corner;
use nativeview_tables::tables::{
    BorderCornerJoin, BorderStyle, BoxBorders, CornerCurve, CornerRadiusMode, CornerShapeKind,
    DashPattern, EdgeStripe, EdgeStripeSide, Visual,
};

use crate::builders::stripe::StripeEdit;
use crate::tokens::SemanticColor;

use super::shape::{RuleBase, ShapeEdit};
use super::PendingStylePatch;

impl PendingStylePatch {
    #[inline]
    pub(crate) fn box_borders_mut(&mut self) -> &mut BoxBorders {
        nativeview_tables::usage::BOX_BORDERS.mark();
        self.box_borders.get_or_insert(BoxBorders::EMPTY)
    }

    /// Stages a complete [`BoxBorders`] override on this patch.
    #[inline]
    pub fn box_borders(mut self, borders: BoxBorders) -> Self {
        nativeview_tables::usage::BOX_BORDERS.mark();
        self.box_borders = Some(borders);
        self.stripe_edit = None;
        self
    }

    /// Stages `Visual::border_corner_join` (`FlatClip` vs `FollowCurve`).
    #[inline]
    pub fn border_corner_join(mut self, join: BorderCornerJoin) -> Self {
        self.patch.set(Visual::BORDER_CORNER_JOIN, join);
        self
    }

    /// Stages `Visual::border_corner_join = BorderCornerJoin::FollowCurve` (`border-follow-curve`).
    #[inline]
    pub fn border_follow_curve(self) -> Self {
        self.border_corner_join(BorderCornerJoin::FollowCurve)
    }

    /// Stages `Visual::border_corner_join = BorderCornerJoin::FlatClip` (`border-flat-clip`).
    #[inline]
    pub fn border_flat_clip(self) -> Self {
        self.border_corner_join(BorderCornerJoin::FlatClip)
    }

    /// Stages uniform `Visual::corner_shape` (`Round`, `Squircle`, `Bevel`, `Scoop`, `Notch`,
    /// `Square`) without baking `BoxShape::Rect`.
    #[inline]
    pub fn corner_shape_kind(mut self, kind: CornerShapeKind) -> Self {
        if kind != CornerShapeKind::Round {
            nativeview_tables::usage::BOX_SHAPE.mark();
        }
        self.patch.set(Visual::CORNER_SHAPE, kind);
        if kind == CornerShapeKind::Round {
            self.patch.set(Visual::CORNER_CURVE, CornerCurve::Circular);
        }
        self
    }

    /// Shorthand for `corner_shape_kind(CornerShapeKind::Square)` (`corner-square`).
    #[inline]
    pub fn corner_square(self) -> Self {
        self.corner_shape_kind(CornerShapeKind::Square)
    }

    /// Stages `Visual::corner_radius_mode` (`Explicit` vs `Concentric`).
    #[inline]
    pub fn corner_radius_mode(mut self, mode: CornerRadiusMode) -> Self {
        if mode == CornerRadiusMode::Concentric {
            nativeview_tables::usage::CONCENTRIC_CORNERS.mark();
        }
        self.patch.set(Visual::CORNER_RADIUS_MODE, mode);
        self
    }

    /// Stages concentric corner radius propagation with a `0.0` minimum floor.
    #[inline]
    pub fn rounded_concentric(mut self) -> Self {
        self.patch.set(Visual::BORDER_RADIUS, 0.0f32);
        self.border_shape = None;
        self.shape_edits.clear();
        self.corner_radius_mode(CornerRadiusMode::Concentric)
    }

    /// Stages concentric corner radius propagation with minimum per-corner floor `min_radius`.
    #[inline]
    pub fn rounded_concentric_min(mut self, min_radius: f32) -> Self {
        let floor = if min_radius.is_finite() { min_radius.max(0.0) } else { 0.0 };
        self.patch.set(Visual::BORDER_RADIUS, floor);
        self.border_shape = None;
        self.shape_edits.clear();
        self.corner_radius_mode(CornerRadiusMode::Concentric)
    }

    /// Stages custom dashed border geometry (`on`, `off`, `cap`, `align`) on `Visual::box_borders`.
    #[inline]
    pub fn border_dash(mut self, pattern: DashPattern) -> Self {
        self.box_borders_mut().set_dash(pattern);
        self
    }

    // --- Per-corner / per-side / logical border radii ---

    fn stage_side_radius(mut self, corner_mask: u8, radius: f32, logical: bool) -> Self {
        let r = crate::TypedStyle::sanitize(radius).max(0.0);
        self.patch.set(Visual::CORNERS_LOGICAL, logical);
        self.patch.set(Visual::CORNER_RADIUS_MODE, CornerRadiusMode::Explicit);
        self.edit_shape(ShapeEdit::SideRadius(corner_mask, r))
    }

    /// Stages top-left and top-right corner radii (`rounded-t-*`).
    #[inline]
    pub fn rounded_top(self, radius: f32) -> Self {
        self.stage_side_radius(0b0011, radius, false)
    }

    /// Stages top-right and bottom-right corner radii (`rounded-r-*`).
    #[inline]
    pub fn rounded_right(self, radius: f32) -> Self {
        self.stage_side_radius(0b0110, radius, false)
    }

    /// Stages bottom-right and bottom-left corner radii (`rounded-b-*`).
    #[inline]
    pub fn rounded_bottom(self, radius: f32) -> Self {
        self.stage_side_radius(0b1100, radius, false)
    }

    /// Stages top-left and bottom-left corner radii (`rounded-l-*`).
    #[inline]
    pub fn rounded_left(self, radius: f32) -> Self {
        self.stage_side_radius(0b1001, radius, false)
    }

    /// Stages logical inline-start corner radii (`rounded-s-*`).
    #[inline]
    pub fn rounded_start(self, radius: f32) -> Self {
        self.stage_side_radius(0b1001, radius, true)
    }

    /// Stages logical inline-end corner radii (`rounded-e-*`).
    #[inline]
    pub fn rounded_end(self, radius: f32) -> Self {
        self.stage_side_radius(0b0110, radius, true)
    }

    /// Stages logical start-start corner radius (`rounded-ss-*`).
    #[inline]
    pub fn rounded_ss(self, radius: f32) -> Self {
        self.stage_side_radius(1 << (Corner::TopLeft as u8), radius, true)
    }

    /// Stages logical start-end corner radius (`rounded-se-*`).
    #[inline]
    pub fn rounded_se(self, radius: f32) -> Self {
        self.stage_side_radius(1 << (Corner::TopRight as u8), radius, true)
    }

    /// Stages logical end-end corner radius (`rounded-ee-*`).
    #[inline]
    pub fn rounded_ee(self, radius: f32) -> Self {
        self.stage_side_radius(1 << (Corner::BottomRight as u8), radius, true)
    }

    /// Stages logical end-start corner radius (`rounded-es-*`).
    #[inline]
    pub fn rounded_es(self, radius: f32) -> Self {
        self.stage_side_radius(1 << (Corner::BottomLeft as u8), radius, true)
    }

    // --- Per-side border overrides ---

    /// Stages per-side border width for side `idx` (`0=Top, 1=Right/End, 2=Bottom, 3=Left/Start`).
    #[inline]
    pub fn border_side_width(mut self, idx: usize, width: f32, logical_inline: bool) -> Self {
        let w = crate::TypedStyle::sanitize(width).max(0.0);
        let bb = self.box_borders_mut();
        if idx == 1 || idx == 3 {
            bb.logical_inline = logical_inline;
        }
        bb.set_side_width(idx, w);
        self
    }

    /// Stages per-side border color for side `idx`.
    #[inline]
    pub fn border_side_color(mut self, idx: usize, color: ColorRgba, logical_inline: bool) -> Self {
        crate::builders::borders::set_box_side_color(self.box_borders_mut(), idx, color, logical_inline);
        self
    }

    /// Stages per-side border semantic color binding for side `idx`.
    #[inline]
    pub fn border_side_color_semantic(
        mut self,
        idx: usize,
        fallback: ColorRgba,
        role: SemanticColor,
        alpha: Option<f32>,
        logical_inline: bool,
    ) -> Self {
        crate::builders::borders::set_box_side_color_semantic(
            self.box_borders_mut(),
            idx,
            fallback,
            role,
            alpha,
            logical_inline,
        );
        self
    }

    /// Stages per-side border style for side `idx`.
    #[inline]
    pub fn border_side_style(
        mut self,
        idx: usize,
        style: BorderStyle,
        logical_inline: bool,
    ) -> Self {
        crate::builders::borders::set_box_side_style(self.box_borders_mut(), idx, style, logical_inline);
        self
    }

    /// Stages top border width (`border-t-*`).
    #[inline]
    pub fn border_top_width(self, width: f32) -> Self { self.border_side_width(0, width, false) }
    /// Stages right border width (`border-r-*`).
    #[inline]
    pub fn border_right_width(self, width: f32) -> Self { self.border_side_width(1, width, false) }
    /// Stages bottom border width (`border-b-*`).
    #[inline]
    pub fn border_bottom_width(self, width: f32) -> Self { self.border_side_width(2, width, false) }
    /// Stages left border width (`border-l-*`).
    #[inline]
    pub fn border_left_width(self, width: f32) -> Self { self.border_side_width(3, width, false) }
    /// Stages logical inline-start border width (`border-s-*`).
    #[inline]
    pub fn border_start_width(self, width: f32) -> Self { self.border_side_width(3, width, true) }
    /// Stages logical inline-end border width (`border-e-*`).
    #[inline]
    pub fn border_end_width(self, width: f32) -> Self { self.border_side_width(1, width, true) }

    // --- Decoupled focus rings ---

    /// Stages a decoupled layout-neutral focus ring (`ring_width` + `ring_color`).
    #[inline]
    pub fn ring(mut self, width: f32, color: ColorRgba) -> Self {
        let w = crate::TypedStyle::sanitize(width).max(0.0);
        let bb = self.box_borders_mut();
        bb.set_ring_width(w);
        bb.set_ring_color(Rgba::from(color));
        self
    }

    /// Stages decoupled focus ring width (`ring-*`).
    #[inline]
    pub fn ring_width(mut self, width: f32) -> Self {
        let w = crate::TypedStyle::sanitize(width).max(0.0);
        self.box_borders_mut().set_ring_width(w);
        self
    }

    /// Stages decoupled focus ring color (`ring-<color>`).
    #[inline]
    pub fn ring_color(mut self, color: ColorRgba) -> Self {
        self.box_borders_mut().set_ring_color(Rgba::from(color));
        self
    }

    /// Stages a semantic color binding on decoupled focus ring color.
    #[inline]
    pub fn bind_ring_color_semantic(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
        crate::builders::borders::bind_box_ring_color_semantic(self.box_borders_mut(), role, alpha);
        self
    }

    /// Stages decoupled focus ring offset width (`ring-offset-*`).
    #[inline]
    pub fn ring_offset(mut self, px: f32) -> Self {
        let o = crate::TypedStyle::sanitize(px).max(0.0);
        self.box_borders_mut().set_ring_offset_width(o);
        self
    }

    /// Stages decoupled focus ring offset band color (`ring-offset-<color>`).
    #[inline]
    pub fn ring_offset_color(mut self, color: ColorRgba) -> Self {
        self.box_borders_mut().set_ring_offset_color(Rgba::from(color));
        self
    }

    /// Stages a semantic color binding on decoupled focus ring offset color.
    #[inline]
    pub fn bind_ring_offset_color_semantic(
        mut self,
        role: SemanticColor,
        alpha: Option<f32>,
    ) -> Self {
        crate::builders::borders::bind_box_ring_offset_color_semantic(self.box_borders_mut(), role, alpha);
        self
    }

    /// Stages `ring-inset` on the decoupled focus ring.
    #[inline]
    pub fn ring_inset(mut self, inset: bool) -> Self {
        self.box_borders_mut().set_ring_inset(inset);
        self
    }

    /// Stages explicit removal of any decoupled focus ring (`ring-0`).
    #[inline]
    pub fn ring_none(mut self) -> Self {
        crate::builders::borders::clear_box_ring(self.box_borders_mut());
        self
    }

    // --- Accent edge stripe ---

    #[inline]
    fn edit_stripe(&mut self, f: impl FnOnce(&mut StripeEdit)) {
        nativeview_tables::usage::BOX_BORDERS.mark();
        let existing = self.box_borders.and_then(|b| b.stripe);
        let edit = self.stripe_edit.get_or_insert_with(|| {
            existing.map_or(
                StripeEdit { side_width: None, color: None, clear: false },
                StripeEdit::from_stripe,
            )
        });
        f(edit);
    }

    /// Stages a layout-neutral accent edge stripe with concrete `color`.
    #[inline]
    pub fn accent_edge(mut self, side: EdgeStripeSide, width_px: f32, color: ColorRgba) -> Self {
        self.edit_stripe(|e| e.set_full(side, width_px, Rgba::from(color), None));
        self
    }

    /// Stages a layout-neutral accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn accent_edge_semantic(
        mut self,
        side: EdgeStripeSide,
        width_px: f32,
        role: SemanticColor,
    ) -> Self {
        self.edit_stripe(|e| {
            e.set_full(side, width_px, BoxBorders::DEFAULT_STRIPE_COLOR, Some(role.index() as u8))
        });
        self
    }

    /// Stages an accent edge stripe side and thickness (`stripe-{t,r,b,l,s,e}-*`).
    #[inline]
    pub fn stripe_side_width(mut self, side: EdgeStripeSide, width_px: f32) -> Self {
        self.edit_stripe(|e| e.set_side_width(side, width_px));
        self
    }

    /// Stages a top accent edge stripe (`stripe-t-*`).
    #[inline]
    pub fn stripe_top(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Top, width_px, color)
    }
    /// Stages a right accent edge stripe (`stripe-r-*`).
    #[inline]
    pub fn stripe_right(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Right, width_px, color)
    }
    /// Stages a bottom accent edge stripe (`stripe-b-*`).
    #[inline]
    pub fn stripe_bottom(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Bottom, width_px, color)
    }
    /// Stages a left accent edge stripe (`stripe-l-*`).
    #[inline]
    pub fn stripe_left(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Left, width_px, color)
    }
    /// Stages a logical inline-start accent edge stripe (`stripe-s-*`).
    #[inline]
    pub fn stripe_start(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Start, width_px, color)
    }
    /// Stages a logical inline-end accent edge stripe (`stripe-e-*`).
    #[inline]
    pub fn stripe_end(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::End, width_px, color)
    }
    /// Stages a top accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_top_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Top, width_px, role)
    }
    /// Stages a right accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_right_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Right, width_px, role)
    }
    /// Stages a bottom accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_bottom_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Bottom, width_px, role)
    }
    /// Stages a left accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_left_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Left, width_px, role)
    }
    /// Stages a logical inline-start accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_start_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Start, width_px, role)
    }
    /// Stages a logical inline-end accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_end_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::End, width_px, role)
    }

    /// Stages a concrete accent edge stripe color override (`hover:stripe-red-500`).
    #[inline]
    pub fn stripe_color(mut self, color: ColorRgba) -> Self {
        self.edit_stripe(|e| e.set_color(Rgba::from(color), None));
        self
    }

    /// Stages a live semantic accent edge stripe color override (`hover:stripe-destructive`).
    #[inline]
    pub fn stripe_color_semantic(mut self, role: SemanticColor) -> Self {
        self.edit_stripe(|e| {
            e.set_color(BoxBorders::DEFAULT_STRIPE_COLOR, Some(role.index() as u8))
        });
        self
    }

    /// Stages a live semantic accent edge stripe color with a concrete theme fallback (`tw!`).
    #[inline]
    pub fn bind_stripe_color_semantic(mut self, fallback: ColorRgba, role: SemanticColor) -> Self {
        self.edit_stripe(|e| e.set_color(Rgba::from(fallback), Some(role.index() as u8)));
        self
    }

    /// Stages explicit removal of any inherited accent edge stripe (`hover:stripe-none`).
    #[inline]
    pub fn stripe_none(mut self) -> Self {
        self.edit_stripe(StripeEdit::set_clear);
        self
    }

    pub(crate) fn resolve_box_borders(&self, base: RuleBase<'_>) -> Option<BoxBorders> {
        let Some(edit) = self.stripe_edit else {
            return self.box_borders;
        };
        let mut bb = self.box_borders.unwrap_or(BoxBorders::EMPTY);
        if edit.clear {
            // Transparent 0.01 px sentinel clears any inherited stripe in `StyleCascade` without
            // clobbering sibling `border-*`, `divide-*`, `ring-*`, or `border-dash` fields.
            bb.set_stripe(EdgeStripe::new(EdgeStripeSide::Top, 0.01, Rgba::TRANSPARENT));
            return Some(bb);
        }
        let existing = bb
            .stripe
            .or_else(|| base.box_borders.and_then(|b| b.stripe));
        if let Some(resolved) = edit.apply_to(existing) {
            bb.set_stripe(resolved);
        }
        (!bb.is_empty() || self.box_borders.is_some()).then_some(bb)
    }
}
