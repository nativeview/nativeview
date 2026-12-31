//! Layout-neutral accent edge stripe (`stripe-*` / `accent_edge`) builders and cascade-safe
//! partial stripe edit merging for [`TypedStyle`] and [`crate::PendingStylePatch`].

use crate::origins;
use nativeview_abi::ColorRgba;
use nativeview_store::Rgba;
use nativeview_tables::tables::{BoxBorders, EdgeStripe, EdgeStripeSide};

use crate::tokens::SemanticColor;
use crate::TypedStyle;

/// Default semantic role applied when a stripe side/width (`stripe-s-4`) is authored without an
/// explicit `stripe-<color>`.
pub(crate) const DEFAULT_STRIPE_ROLE: u8 = SemanticColor::Primary.index() as u8;

/// Staged partial accent edge stripe edit allowing order-independent authoring (`stripe-primary
/// stripe-s-4` or `stripe-s-4 stripe-primary`), color-only state overrides
/// (`hover:stripe-destructive`), and explicit clearing (`stripe-none` / `stripe-s-0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StripeEdit {
    /// Explicit `(side, width_px)` override (`None` when only color was specified).
    pub side_width: Option<(EdgeStripeSide, f32)>,
    /// Explicit `(fallback_rgba, semantic_role)` override (`None` when only side/width was set).
    pub color: Option<(Rgba, Option<u8>)>,
    /// `true` when `stripe-none` or `stripe-*-0` explicitly cleared any inherited stripe.
    pub clear: bool,
}

impl StripeEdit {
    #[inline]
    pub(crate) fn from_stripe(stripe: EdgeStripe) -> Self {
        Self {
            side_width: Some((stripe.side, stripe.width)),
            color: Some((stripe.color, stripe.semantic_role)),
            clear: false,
        }
    }

    #[inline]
    pub(crate) fn set_side_width(&mut self, side: EdgeStripeSide, width_px: f32) {
        let w = TypedStyle::sanitize(width_px);
        if !w.is_finite() || w <= 0.0 {
            self.set_clear();
            return;
        }
        self.clear = false;
        self.side_width = Some((side, w));
    }

    #[inline]
    pub(crate) fn set_full(
        &mut self,
        side: EdgeStripeSide,
        width_px: f32,
        color: Rgba,
        semantic_role: Option<u8>,
    ) {
        let w = TypedStyle::sanitize(width_px);
        if !w.is_finite() || w <= 0.0 {
            self.set_clear();
            return;
        }
        self.clear = false;
        self.side_width = Some((side, w));
        self.color = Some((color, semantic_role));
    }

    #[inline]
    pub(crate) fn set_color(&mut self, color: Rgba, semantic_role: Option<u8>) {
        self.clear = false;
        self.color = Some((color, semantic_role));
    }

    #[inline]
    pub(crate) fn set_clear(&mut self) {
        self.side_width = None;
        self.color = None;
        self.clear = true;
    }

    /// Merges `other` on top of `self` (last-writer-wins per channel, `clear` resets prior state).
    #[inline]
    pub(crate) fn merge_from(&mut self, other: Self) {
        if other.clear {
            self.set_clear();
            return;
        }
        self.clear = false;
        if let Some(sw) = other.side_width {
            self.side_width = Some(sw);
        }
        if let Some(c) = other.color {
            self.color = Some(c);
        }
    }

    /// Materializes `self` onto `existing` (if any), returning the updated `Option<EdgeStripe>`.
    #[inline]
    pub(crate) fn apply_to(self, existing: Option<EdgeStripe>) -> Option<EdgeStripe> {
        if self.clear {
            return None;
        }
        let (side, width) = self
            .side_width
            .or_else(|| existing.map(|s| (s.side, s.width)))?;
        if !width.is_finite() || width <= 0.0 {
            return None;
        }
        let (color, semantic_role) = self
            .color
            .or_else(|| existing.map(|s| (s.color, s.semantic_role)))
            .unwrap_or((BoxBorders::DEFAULT_STRIPE_COLOR, Some(DEFAULT_STRIPE_ROLE)));
        let candidate = EdgeStripe { side, width, color, semantic_role };
        candidate.is_wire_valid().then_some(candidate)
    }
}

impl TypedStyle {
    #[inline]
    pub(crate) fn apply_stripe_edit(&mut self, f: impl FnOnce(&mut StripeEdit)) {
        nativeview_tables::usage::BOX_BORDERS.mark();
        let ex = self.extra_mut();
        let existing_stripe = ex.box_borders.and_then(|b| b.stripe);
        let edit = ex.stripe_edit.get_or_insert_with(|| {
            existing_stripe.map_or(
                StripeEdit { side_width: None, color: None, clear: false },
                StripeEdit::from_stripe,
            )
        });
        f(edit);
        let next = edit.apply_to(existing_stripe);
        if let Some(s) = next {
            ex.box_borders.get_or_insert(BoxBorders::EMPTY).set_stripe(s);
        } else if let Some(ref mut bb) = ex.box_borders {
            bb.clear_stripe();
            if bb.is_empty() {
                ex.box_borders = None;
            }
        }
    }
}

#[origins(writes)]
impl TypedStyle {
    /// Sets a layout-neutral accent edge stripe on `side` with thickness `width_px` and concrete `color`.
    /// Passing `width_px <= 0.0` (or non-finite) clears the stripe.
    #[inline]
    pub fn accent_edge(mut self, side: EdgeStripeSide, width_px: f32, color: ColorRgba) -> Self {
        self.apply_stripe_edit(|e| e.set_full(side, width_px, Rgba::from(color), None));
        self
    }

    /// Sets a layout-neutral accent edge stripe on `side` bound to a live [`SemanticColor`] `role`.
    /// Passing `width_px <= 0.0` (or non-finite) clears the stripe.
    #[inline]
    pub fn accent_edge_semantic(
        mut self,
        side: EdgeStripeSide,
        width_px: f32,
        role: SemanticColor,
    ) -> Self {
        self.apply_stripe_edit(|e| {
            e.set_full(side, width_px, BoxBorders::DEFAULT_STRIPE_COLOR, Some(role.index() as u8))
        });
        self
    }

    /// Sets an accent stripe side and width (preserving any explicit stripe color, or defaulting to
    /// [`SemanticColor::Primary`]). Passing `width_px <= 0.0` clears the stripe.
    #[inline]
    pub fn stripe_side_width(mut self, side: EdgeStripeSide, width_px: f32) -> Self {
        self.apply_stripe_edit(|e| e.set_side_width(side, width_px));
        self
    }

    /// Sets a top accent edge stripe (`stripe-t-*`).
    #[inline]
    pub fn stripe_top(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Top, width_px, color)
    }

    /// Sets a right accent edge stripe (`stripe-r-*`).
    #[inline]
    pub fn stripe_right(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Right, width_px, color)
    }

    /// Sets a bottom accent edge stripe (`stripe-b-*`).
    #[inline]
    pub fn stripe_bottom(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Bottom, width_px, color)
    }

    /// Sets a left accent edge stripe (`stripe-l-*`).
    #[inline]
    pub fn stripe_left(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Left, width_px, color)
    }

    /// Sets a logical inline-start accent edge stripe (`stripe-s-*`: Left in LTR, Right in RTL).
    #[inline]
    pub fn stripe_start(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::Start, width_px, color)
    }

    /// Sets a logical inline-end accent edge stripe (`stripe-e-*`: Right in LTR, Left in RTL).
    #[inline]
    pub fn stripe_end(self, width_px: f32, color: ColorRgba) -> Self {
        self.accent_edge(EdgeStripeSide::End, width_px, color)
    }

    /// Sets a top accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_top_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Top, width_px, role)
    }

    /// Sets a right accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_right_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Right, width_px, role)
    }

    /// Sets a bottom accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_bottom_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Bottom, width_px, role)
    }

    /// Sets a left accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_left_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Left, width_px, role)
    }

    /// Sets a logical inline-start accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_start_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::Start, width_px, role)
    }

    /// Sets a logical inline-end accent edge stripe bound to a live [`SemanticColor`].
    #[inline]
    pub fn stripe_end_semantic(self, width_px: f32, role: SemanticColor) -> Self {
        self.accent_edge_semantic(EdgeStripeSide::End, width_px, role)
    }

    /// Overrides the concrete color of the accent edge stripe (`stripe-<color>`).
    #[inline]
    pub fn stripe_color(mut self, color: ColorRgba) -> Self {
        self.apply_stripe_edit(|e| e.set_color(Rgba::from(color), None));
        self
    }

    /// Binds the accent edge stripe color to a live [`SemanticColor`] role (`stripe-<token>`).
    #[inline]
    pub fn stripe_color_semantic(mut self, role: SemanticColor) -> Self {
        self.apply_stripe_edit(|e| {
            e.set_color(BoxBorders::DEFAULT_STRIPE_COLOR, Some(role.index() as u8))
        });
        self
    }

    /// Binds the accent edge stripe color to a live [`SemanticColor`] role while keeping a concrete
    /// theme-resolved fallback color (used by `tw!` lowering).
    #[inline]
    pub fn bind_stripe_color_semantic(mut self, fallback: ColorRgba, role: SemanticColor) -> Self {
        self.apply_stripe_edit(|e| e.set_color(Rgba::from(fallback), Some(role.index() as u8)));
        self
    }

    /// Explicitly removes any accent edge stripe (`stripe-none`).
    #[inline]
    pub fn stripe_none(mut self) -> Self {
        self.apply_stripe_edit(StripeEdit::set_clear);
        self
    }
}
