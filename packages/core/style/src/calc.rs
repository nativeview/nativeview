//! Fluent `calc()` / `min()` / `max()` / `clamp()` builders for [`TypedStyle`] and
//! [`PendingStylePatch`], storing compact RPN programs in `Layout::calc_exprs` (`nv.res.calc_table`).

use crate::origins;
use nativeview_abi::Dimension;
use nativeview_store::Length;
use nativeview_tables::tables::{calc_field, CalcExpr, CalcTable, Layout};

use crate::mask::{
    E_CALC_EXPRS, E_COL_GAP, E_COL_GAP_CALC, E_ROW_GAP, E_ROW_GAP_CALC, L_MAR_BOTTOM, L_MAR_LEFT,
    L_MAR_RIGHT, L_MAR_TOP, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP,
};
use crate::{PendingStylePatch, TypedStyle};

pub(crate) const PAD_ALL_CALC: &[u16] = &[
    calc_field::PADDING_TOP,
    calc_field::PADDING_RIGHT,
    calc_field::PADDING_BOTTOM,
    calc_field::PADDING_LEFT,
];
pub(crate) const MAR_ALL_CALC: &[u16] = &[
    calc_field::MARGIN_TOP,
    calc_field::MARGIN_RIGHT,
    calc_field::MARGIN_BOTTOM,
    calc_field::MARGIN_LEFT,
];

#[origins(writes)]
impl TypedStyle {
    /// Removes a superseded `calc()` slot when a scalar setter overwrites the same property.
    #[inline]
    pub(crate) fn clear_calc_slot(&mut self, slot: u16) {
        if slot == calc_field::ROW_GAP {
            self.layout_ext_mask &= !E_ROW_GAP_CALC;
        } else if slot == calc_field::COLUMN_GAP {
            self.layout_ext_mask &= !E_COL_GAP_CALC;
        }
        if (self.layout_ext_mask.bits() & E_CALC_EXPRS) == 0 {
            return;
        }
        let has_slot = self
            .extra
            .as_deref()
            .and_then(|e| e.calc_exprs.as_ref())
            .is_some_and(|ct| ct.get(slot).is_some());
        if !has_slot {
            return;
        }
        let ex = self.extra_mut();
        if let Some(ct) = ex.calc_exprs.as_mut() {
            ct.remove(slot);
            if ct.is_empty() {
                ex.calc_exprs = None;
                self.layout_ext_mask &= !E_CALC_EXPRS;
            }
        }
    }

    /// Removes multiple superseded `calc()` slots when a shorthand scalar setter overwrites them.
    #[inline]
    pub(crate) fn clear_calc_slots(&mut self, slots: &[u16]) {
        if (self.layout_ext_mask.bits() & (E_CALC_EXPRS | E_ROW_GAP_CALC | E_COL_GAP_CALC)) == 0 {
            return;
        }
        for &slot in slots {
            self.clear_calc_slot(slot);
        }
    }

    /// Registers a `CalcExpr` in `Layout::calc_exprs` at `slot`.
    #[inline]
    pub fn calc_expr(mut self, slot: u16, expr: CalcExpr) -> Self {
        nativeview_tables::usage::CALC_EXPRS.mark();
        self.extra_mut()
            .calc_exprs
            .get_or_insert_with(CalcTable::new)
            .set(slot, expr);
        self.layout_ext_mask |= E_CALC_EXPRS;
        self
    }

    /// Sets `width` to a `calc()` / `min()` / `max()` / `clamp()` expression.
    #[inline]
    pub fn width_calc(self, expr: CalcExpr) -> Self {
        self.width(Dimension::Calc(calc_field::WIDTH))
            .calc_expr(calc_field::WIDTH, expr)
    }

    /// Sets `height` to a `calc()` / `min()` / `max()` / `clamp()` expression.
    #[inline]
    pub fn height_calc(self, expr: CalcExpr) -> Self {
        self.height(Dimension::Calc(calc_field::HEIGHT))
            .calc_expr(calc_field::HEIGHT, expr)
    }

    /// Sets `min-width` to a `calc()` expression.
    #[inline]
    pub fn min_width_calc(self, expr: CalcExpr) -> Self {
        self.min_width(Dimension::Calc(calc_field::MIN_WIDTH))
            .calc_expr(calc_field::MIN_WIDTH, expr)
    }

    /// Sets `max-width` to a `calc()` expression.
    #[inline]
    pub fn max_width_calc(self, expr: CalcExpr) -> Self {
        self.max_width(Dimension::Calc(calc_field::MAX_WIDTH))
            .calc_expr(calc_field::MAX_WIDTH, expr)
    }

    /// Sets `min-height` to a `calc()` expression.
    #[inline]
    pub fn min_height_calc(self, expr: CalcExpr) -> Self {
        self.min_height(Dimension::Calc(calc_field::MIN_HEIGHT))
            .calc_expr(calc_field::MIN_HEIGHT, expr)
    }

    /// Sets `max-height` to a `calc()` expression.
    #[inline]
    pub fn max_height_calc(self, expr: CalcExpr) -> Self {
        self.max_height(Dimension::Calc(calc_field::MAX_HEIGHT))
            .calc_expr(calc_field::MAX_HEIGHT, expr)
    }

    /// Sets `flex-basis` to a `calc()` expression.
    #[inline]
    pub fn flex_basis_calc(self, expr: CalcExpr) -> Self {
        self.flex_basis(Dimension::Calc(calc_field::FLEX_BASIS))
            .calc_expr(calc_field::FLEX_BASIS, expr)
    }

    /// Sets `top` inset to a `calc()` expression.
    #[inline]
    pub fn inset_top_calc(self, expr: CalcExpr) -> Self {
        self.inset_top(Dimension::Calc(calc_field::INSET_TOP))
            .calc_expr(calc_field::INSET_TOP, expr)
    }

    /// Sets `right` inset to a `calc()` expression.
    #[inline]
    pub fn inset_right_calc(self, expr: CalcExpr) -> Self {
        self.inset_right(Dimension::Calc(calc_field::INSET_RIGHT))
            .calc_expr(calc_field::INSET_RIGHT, expr)
    }

    /// Sets `bottom` inset to a `calc()` expression.
    #[inline]
    pub fn inset_bottom_calc(self, expr: CalcExpr) -> Self {
        self.inset_bottom(Dimension::Calc(calc_field::INSET_BOTTOM))
            .calc_expr(calc_field::INSET_BOTTOM, expr)
    }

    /// Sets `left` inset to a `calc()` expression.
    #[inline]
    pub fn inset_left_calc(self, expr: CalcExpr) -> Self {
        self.inset_left(Dimension::Calc(calc_field::INSET_LEFT))
            .calc_expr(calc_field::INSET_LEFT, expr)
    }

    /// Sets `row-gap` to a `calc()` expression.
    #[inline]
    pub fn row_gap_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_ext_mask &= !E_ROW_GAP;
        self.layout_ext_mask |= E_ROW_GAP_CALC;
        self.calc_expr(calc_field::ROW_GAP, expr)
    }

    /// Sets `column-gap` to a `calc()` expression.
    #[inline]
    pub fn column_gap_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_ext_mask &= !E_COL_GAP;
        self.layout_ext_mask |= E_COL_GAP_CALC;
        self.calc_expr(calc_field::COLUMN_GAP, expr)
    }

    /// Sets both `row-gap` and `column-gap` to a `calc()` expression.
    #[inline]
    pub fn gap_calc(self, expr: CalcExpr) -> Self {
        self.row_gap_calc(expr.clone()).column_gap_calc(expr)
    }

    /// Sets `padding-top` to a `calc()` expression.
    #[inline]
    pub fn padding_top_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_PAD_TOP;
        self.calc_expr(calc_field::PADDING_TOP, expr)
    }

    /// Sets `padding-right` to a `calc()` expression.
    #[inline]
    pub fn padding_right_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_PAD_RIGHT;
        self.calc_expr(calc_field::PADDING_RIGHT, expr)
    }

    /// Sets `padding-bottom` to a `calc()` expression.
    #[inline]
    pub fn padding_bottom_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_PAD_BOTTOM;
        self.calc_expr(calc_field::PADDING_BOTTOM, expr)
    }

    /// Sets `padding-left` to a `calc()` expression.
    #[inline]
    pub fn padding_left_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_PAD_LEFT;
        self.calc_expr(calc_field::PADDING_LEFT, expr)
    }

    /// Sets `margin-top` to a `calc()` expression.
    #[inline]
    pub fn margin_top_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_MAR_TOP;
        self.calc_expr(calc_field::MARGIN_TOP, expr)
    }

    /// Sets `margin-right` to a `calc()` expression.
    #[inline]
    pub fn margin_right_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_MAR_RIGHT;
        self.calc_expr(calc_field::MARGIN_RIGHT, expr)
    }

    /// Sets `margin-bottom` to a `calc()` expression.
    #[inline]
    pub fn margin_bottom_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_MAR_BOTTOM;
        self.calc_expr(calc_field::MARGIN_BOTTOM, expr)
    }

    /// Sets `margin-left` to a `calc()` expression.
    #[inline]
    pub fn margin_left_calc(mut self, expr: CalcExpr) -> Self {
        self.layout_mask |= L_MAR_LEFT;
        self.calc_expr(calc_field::MARGIN_LEFT, expr)
    }
}

impl PendingStylePatch {
    /// Stages a `CalcExpr` in `Layout::calc_exprs` at `slot`, merging with any existing staged
    /// expressions by `field_id`.
    #[inline]
    pub fn calc_expr(mut self, slot: u16, expr: CalcExpr) -> Self {
        nativeview_tables::usage::CALC_EXPRS.mark();
        self.calc_exprs
            .get_or_insert_with(CalcTable::new)
            .set(slot, expr);
        self
    }

    /// Stages `width: calc(...)` on this patch.
    #[inline]
    pub fn width_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::WIDTH, Length::calc(calc_field::WIDTH));
        self.calc_expr(calc_field::WIDTH, expr)
    }

    /// Stages `height: calc(...)` on this patch.
    #[inline]
    pub fn height_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::HEIGHT, Length::calc(calc_field::HEIGHT));
        self.calc_expr(calc_field::HEIGHT, expr)
    }

    /// Stages `min-width: calc(...)` on this patch.
    #[inline]
    pub fn min_width_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MIN_WIDTH, Length::calc(calc_field::MIN_WIDTH));
        self.calc_expr(calc_field::MIN_WIDTH, expr)
    }

    /// Stages `max-width: calc(...)` on this patch.
    #[inline]
    pub fn max_width_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MAX_WIDTH, Length::calc(calc_field::MAX_WIDTH));
        self.calc_expr(calc_field::MAX_WIDTH, expr)
    }

    /// Stages `min-height: calc(...)` on this patch.
    #[inline]
    pub fn min_height_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MIN_HEIGHT, Length::calc(calc_field::MIN_HEIGHT));
        self.calc_expr(calc_field::MIN_HEIGHT, expr)
    }

    /// Stages `max-height: calc(...)` on this patch.
    #[inline]
    pub fn max_height_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MAX_HEIGHT, Length::calc(calc_field::MAX_HEIGHT));
        self.calc_expr(calc_field::MAX_HEIGHT, expr)
    }

    /// Stages `flex-basis: calc(...)` on this patch.
    #[inline]
    pub fn flex_basis_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::FLEX_BASIS, Length::calc(calc_field::FLEX_BASIS));
        self.calc_expr(calc_field::FLEX_BASIS, expr)
    }

    /// Stages `top: calc(...)` on this patch.
    #[inline]
    pub fn inset_top_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::INSET_TOP, Length::calc(calc_field::INSET_TOP));
        self.calc_expr(calc_field::INSET_TOP, expr)
    }

    /// Stages `right: calc(...)` on this patch.
    #[inline]
    pub fn inset_right_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::INSET_RIGHT, Length::calc(calc_field::INSET_RIGHT));
        self.calc_expr(calc_field::INSET_RIGHT, expr)
    }

    /// Stages `bottom: calc(...)` on this patch.
    #[inline]
    pub fn inset_bottom_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::INSET_BOTTOM, Length::calc(calc_field::INSET_BOTTOM));
        self.calc_expr(calc_field::INSET_BOTTOM, expr)
    }

    /// Stages `left: calc(...)` on this patch.
    #[inline]
    pub fn inset_left_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::INSET_LEFT, Length::calc(calc_field::INSET_LEFT));
        self.calc_expr(calc_field::INSET_LEFT, expr)
    }

    /// Stages `row-gap: calc(...)` on this patch.
    #[inline]
    pub fn row_gap_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::ROW_GAP, Length::calc(calc_field::ROW_GAP));
        self.calc_expr(calc_field::ROW_GAP, expr)
    }

    /// Stages `column-gap: calc(...)` on this patch.
    #[inline]
    pub fn column_gap_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::COLUMN_GAP, Length::calc(calc_field::COLUMN_GAP));
        self.calc_expr(calc_field::COLUMN_GAP, expr)
    }

    /// Stages both `row-gap` and `column-gap` to a `calc()` expression on this patch.
    #[inline]
    pub fn gap_calc(self, expr: CalcExpr) -> Self {
        self.row_gap_calc(expr.clone()).column_gap_calc(expr)
    }

    /// Stages `padding-top: calc(...)` on this patch.
    #[inline]
    pub fn padding_top_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::PADDING_TOP, Length::calc(calc_field::PADDING_TOP));
        self.calc_expr(calc_field::PADDING_TOP, expr)
    }

    /// Stages `padding-right: calc(...)` on this patch.
    #[inline]
    pub fn padding_right_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::PADDING_RIGHT, Length::calc(calc_field::PADDING_RIGHT));
        self.calc_expr(calc_field::PADDING_RIGHT, expr)
    }

    /// Stages `padding-bottom: calc(...)` on this patch.
    #[inline]
    pub fn padding_bottom_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::PADDING_BOTTOM, Length::calc(calc_field::PADDING_BOTTOM));
        self.calc_expr(calc_field::PADDING_BOTTOM, expr)
    }

    /// Stages `padding-left: calc(...)` on this patch.
    #[inline]
    pub fn padding_left_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::PADDING_LEFT, Length::calc(calc_field::PADDING_LEFT));
        self.calc_expr(calc_field::PADDING_LEFT, expr)
    }

    /// Stages `margin-top: calc(...)` on this patch.
    #[inline]
    pub fn margin_top_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MARGIN_TOP, Length::calc(calc_field::MARGIN_TOP));
        self.calc_expr(calc_field::MARGIN_TOP, expr)
    }

    /// Stages `margin-right: calc(...)` on this patch.
    #[inline]
    pub fn margin_right_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MARGIN_RIGHT, Length::calc(calc_field::MARGIN_RIGHT));
        self.calc_expr(calc_field::MARGIN_RIGHT, expr)
    }

    /// Stages `margin-bottom: calc(...)` on this patch.
    #[inline]
    pub fn margin_bottom_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MARGIN_BOTTOM, Length::calc(calc_field::MARGIN_BOTTOM));
        self.calc_expr(calc_field::MARGIN_BOTTOM, expr)
    }

    /// Stages `margin-left: calc(...)` on this patch.
    #[inline]
    pub fn margin_left_calc(mut self, expr: CalcExpr) -> Self {
        self.patch.set(Layout::MARGIN_LEFT, Length::calc(calc_field::MARGIN_LEFT));
        self.calc_expr(calc_field::MARGIN_LEFT, expr)
    }
}
