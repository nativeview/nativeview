//! Core flexbox, sizing, and box-spacing (`width`, `height`, `padding`, `margin`, `gap`)
//! builders on [`TypedStyle`].

use crate::origins;
use nativeview_abi::{Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify};
use nativeview_tables::layout_ext::{LayoutDirection, LogicalInlineEdges};
use nativeview_tables::tables::FlexWrap;

use crate::builders::{parse_flex_align, parse_flex_direction, parse_flex_justify};
use crate::mask::{
    E_PAD_INLINE_ANY, E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, L_ALIGN_ITEMS,
    L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT, L_JUSTIFY, L_MAR_ALL,
    L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAR_X, L_MAR_Y, L_MAX_HEIGHT, L_MAX_WIDTH,
    L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_ALL, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP,
    L_PAD_X, L_PAD_Y, L_WIDTH,
};
use crate::TypedStyle;

#[origins(writes)]
impl TypedStyle {
    // --- Layout dimensions ---

    /// Sets box `width`.
    #[inline]
    pub fn width(mut self, dim: Dimension) -> Self {
        self.layout.width = Self::sanitize_dim(dim);
        self.layout_mask |= L_WIDTH;
        self
    }

    /// Sets box `width` in logical points.
    #[inline]
    pub fn width_px(self, v: f32) -> Self {
        self.width(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets box `width` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn width_pct(self, v: f32) -> Self {
        self.width(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    /// Sets box `width` to `auto`.
    #[inline]
    pub fn width_auto(self) -> Self {
        self.width(Dimension::Auto)
    }

    /// Sets box `height`.
    #[inline]
    pub fn height(mut self, dim: Dimension) -> Self {
        self.layout.height = Self::sanitize_dim(dim);
        self.layout_mask |= L_HEIGHT;
        self
    }

    /// Sets box `height` in logical points.
    #[inline]
    pub fn height_px(self, v: f32) -> Self {
        self.height(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets box `height` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn height_pct(self, v: f32) -> Self {
        self.height(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    /// Sets box `height` to `auto`.
    #[inline]
    pub fn height_auto(self) -> Self {
        self.height(Dimension::Auto)
    }

    /// Returns explicit pixel `(width, height)` when set via `width_px` / `height_px`.
    #[inline]
    pub fn explicit_points_size(&self) -> (Option<f32>, Option<f32>) {
        let mask = self.layout_mask.bits();
        let w = if (mask & L_WIDTH) != 0
            && let Dimension::Points(v) = self.layout.width
            && v.is_finite()
            && v > 1.0
        {
            Some(v)
        } else {
            None
        };
        let h = if (mask & L_HEIGHT) != 0
            && let Dimension::Points(v) = self.layout.height
            && v.is_finite()
            && v > 1.0
        {
            Some(v)
        } else {
            None
        };
        (w, h)
    }

    /// Sets `min-width`.
    #[inline]
    pub fn min_width(mut self, dim: Dimension) -> Self {
        self.layout.min_width = Self::sanitize_dim(dim);
        self.layout_mask |= L_MIN_WIDTH;
        self
    }

    /// Sets `min-width` in logical points.
    #[inline]
    pub fn min_width_px(self, v: f32) -> Self {
        self.min_width(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets `min-width` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn min_width_pct(self, v: f32) -> Self {
        self.min_width(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    /// Sets `min-height`.
    #[inline]
    pub fn min_height(mut self, dim: Dimension) -> Self {
        self.layout.min_height = Self::sanitize_dim(dim);
        self.layout_mask |= L_MIN_HEIGHT;
        self
    }

    /// Sets `min-height` in logical points.
    #[inline]
    pub fn min_height_px(self, v: f32) -> Self {
        self.min_height(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets `min-height` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn min_height_pct(self, v: f32) -> Self {
        self.min_height(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    /// Sets `max-width`.
    #[inline]
    pub fn max_width(mut self, dim: Dimension) -> Self {
        self.layout.max_width = Self::sanitize_dim(dim);
        self.layout_mask |= L_MAX_WIDTH;
        self
    }

    /// Sets `max-width` in logical points.
    #[inline]
    pub fn max_width_px(self, v: f32) -> Self {
        self.max_width(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets `max-width` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn max_width_pct(self, v: f32) -> Self {
        self.max_width(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    /// Sets `max-height`.
    #[inline]
    pub fn max_height(mut self, dim: Dimension) -> Self {
        self.layout.max_height = Self::sanitize_dim(dim);
        self.layout_mask |= L_MAX_HEIGHT;
        self
    }

    /// Sets `max-height` in logical points.
    #[inline]
    pub fn max_height_px(self, v: f32) -> Self {
        self.max_height(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets `max-height` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn max_height_pct(self, v: f32) -> Self {
        self.max_height(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    // --- Flexbox layout ---

    /// Sets `flex-direction`.
    #[inline]
    pub fn flex_direction(mut self, dir: FlexDirection) -> Self {
        self.layout.flex_direction = dir;
        self.layout_mask |= L_FLEX_DIR;
        self
    }

    /// Parses and sets `flex-direction` from a CSS string (`"row"`, `"column"`, etc.).
    #[inline]
    pub fn flex_direction_str(self, dir: &str) -> Self {
        self.flex_direction(parse_flex_direction(dir))
    }

    /// Sets `flex-direction: row`.
    #[inline]
    pub fn flex_row(self) -> Self {
        self.flex_direction(FlexDirection::Row)
    }

    /// Sets `flex-direction: column`.
    #[inline]
    pub fn flex_col(self) -> Self {
        self.flex_direction(FlexDirection::Column)
    }

    /// Sets `flex-direction: row-reverse`.
    #[inline]
    pub fn flex_row_reverse(self) -> Self {
        self.flex_direction(FlexDirection::RowReverse)
    }

    /// Sets `flex-direction: column-reverse`.
    #[inline]
    pub fn flex_col_reverse(self) -> Self {
        self.flex_direction(FlexDirection::ColumnReverse)
    }

    /// Sets `flex-wrap`.
    #[inline]
    pub fn flex_wrap(mut self, wrap: FlexWrap) -> Self {
        self.flex_wrap = Some(wrap);
        self
    }

    /// Sets `justify-content` along the main axis.
    #[inline]
    pub fn justify_content(mut self, justify: FlexJustify) -> Self {
        self.layout.justify_content = justify;
        self.layout_mask |= L_JUSTIFY;
        self
    }

    /// Shorthand for [`Self::justify_content`].
    #[inline]
    pub fn justify(self, justify: FlexJustify) -> Self {
        self.justify_content(justify)
    }

    /// Parses and sets `justify-content` from a CSS string.
    #[inline]
    pub fn justify_content_str(self, justify: &str) -> Self {
        self.justify_content(parse_flex_justify(justify))
    }

    /// Sets `align-self` overriding the parent's `align-items`.
    #[inline]
    pub fn align_self(mut self, align: nativeview_tables::tables::AlignSelf) -> Self {
        self.layout.align_self = align;
        self.layout_mask |= L_ALIGN_SELF;
        self
    }

    /// Sets `align-items` along the cross axis.
    #[inline]
    pub fn align_items(mut self, align: FlexAlign) -> Self {
        self.layout.align_items = align;
        self.layout_mask |= L_ALIGN_ITEMS;
        self
    }

    /// Shorthand for [`Self::align_items`].
    #[inline]
    pub fn align(self, align: FlexAlign) -> Self {
        self.align_items(align)
    }

    /// Parses and sets `align-items` from a CSS string.
    #[inline]
    pub fn align_items_str(self, align: &str) -> Self {
        self.align_items(parse_flex_align(align))
    }

    /// CSS `flex: <grow>` shorthand (`flex-grow: grow; flex-shrink: 1; flex-basis: 0%`).
    #[inline]
    pub fn flex(self, grow: f32) -> Self {
        self.flex_grow(grow).flex_shrink(1.0).flex_basis_pct(0.0)
    }

    /// Shorthand for `flex(1.0)` (`flex-grow: 1; flex-shrink: 1; flex-basis: 0%`).
    #[inline]
    pub fn flex_1(self) -> Self {
        self.flex(1.0)
    }

    /// Sets `flex-grow`.
    #[inline]
    pub fn flex_grow(mut self, v: f32) -> Self {
        self.layout.flex_grow = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_FLEX_GROW;
        self
    }

    /// Sets `flex-shrink`.
    #[inline]
    pub fn flex_shrink(mut self, v: f32) -> Self {
        self.layout.flex_shrink = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_FLEX_SHRINK;
        self
    }

    /// Sets uniform flex/grid `gap` in logical points.
    #[inline]
    pub fn gap(mut self, v: f32) -> Self {
        use nativeview_tables::tables::calc_field as cf;
        self.layout.gap = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_GAP;
        self.clear_calc_slots(&[cf::ROW_GAP, cf::COLUMN_GAP]);
        self
    }

    // --- Box spacing ---

    /// Sets uniform padding on all four edges in logical points.
    #[inline]
    pub fn padding(mut self, v: f32) -> Self {
        self.layout.padding = EdgeInsets::all(Self::sanitize(v).max(0.0));
        self.layout_mask |= L_PAD_ALL;
        self.clear_horizontal_padding_ext(true, true, self.direction_value());
        self.clear_calc_slots(crate::calc::PAD_ALL_CALC);
        self
    }

    /// Sets symmetric horizontal and vertical padding in logical points.
    #[inline]
    pub fn padding_xy(mut self, horizontal: f32, vertical: f32) -> Self {
        self.layout.padding = EdgeInsets::symmetric(
            Self::sanitize(vertical).max(0.0),
            Self::sanitize(horizontal).max(0.0),
        );
        self.layout_mask |= L_PAD_ALL;
        self.clear_horizontal_padding_ext(true, true, self.direction_value());
        self.clear_calc_slots(crate::calc::PAD_ALL_CALC);
        self
    }

    /// Sets left and right padding in logical points.
    #[inline]
    pub fn padding_x(mut self, v: f32) -> Self {
        use nativeview_tables::tables::calc_field as cf;
        let p = Self::sanitize(v).max(0.0);
        self.layout.padding.left = p;
        self.layout.padding.right = p;
        self.layout_mask |= L_PAD_X;
        self.clear_horizontal_padding_ext(true, true, self.direction_value());
        self.clear_calc_slots(&[cf::PADDING_LEFT, cf::PADDING_RIGHT]);
        self
    }

    /// Sets top and bottom padding in logical points.
    #[inline]
    pub fn padding_y(mut self, v: f32) -> Self {
        use nativeview_tables::tables::calc_field as cf;
        let p = Self::sanitize(v).max(0.0);
        self.layout.padding.top = p;
        self.layout.padding.bottom = p;
        self.layout_mask |= L_PAD_Y;
        self.clear_calc_slots(&[cf::PADDING_TOP, cf::PADDING_BOTTOM]);
        self
    }

    /// Sets top padding in logical points.
    #[inline]
    pub fn padding_top(mut self, v: f32) -> Self {
        self.layout.padding.top = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_PAD_TOP;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::PADDING_TOP);
        self
    }

    /// Sets right padding in logical points.
    #[inline]
    pub fn padding_right(mut self, v: f32) -> Self {
        self.clear_horizontal_padding_ext(false, true, self.direction_value());
        self.layout.padding.right = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_PAD_RIGHT;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::PADDING_RIGHT);
        self
    }

    /// Sets bottom padding in logical points.
    #[inline]
    pub fn padding_bottom(mut self, v: f32) -> Self {
        self.layout.padding.bottom = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_PAD_BOTTOM;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::PADDING_BOTTOM);
        self
    }

    /// Sets left padding in logical points.
    #[inline]
    pub fn padding_left(mut self, v: f32) -> Self {
        self.clear_horizontal_padding_ext(true, false, self.direction_value());
        self.layout.padding.left = Self::sanitize(v).max(0.0);
        self.layout_mask |= L_PAD_LEFT;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::PADDING_LEFT);
        self
    }

    /// Sets all four padding edges from [`EdgeInsets`].
    #[inline]
    pub fn padding_insets(mut self, insets: EdgeInsets) -> Self {
        self.layout.padding = EdgeInsets {
            top: Self::sanitize(insets.top).max(0.0),
            right: Self::sanitize(insets.right).max(0.0),
            bottom: Self::sanitize(insets.bottom).max(0.0),
            left: Self::sanitize(insets.left).max(0.0),
        };
        self.layout_mask |= L_PAD_ALL;
        self.clear_horizontal_padding_ext(true, true, self.direction_value());
        self.clear_calc_slots(crate::calc::PAD_ALL_CALC);
        self
    }

    /// Adds `insets` (clamped to finite non-negative points) onto this style's current padding on
    /// all four edges, setting `L_PAD_ALL` so previously unset edges start from `0.0` and dynamic
    /// inset reductions (such as device rotation) update every edge.
    ///
    /// Handles logical `padding_inline_start` / `padding_inline_end` across all writing-direction
    /// modes without dropping or flipping physical insets:
    /// - Explicit [`LayoutDirection::Ltr`] / [`LayoutDirection::Rtl`]: resolves both inline edges
    ///   against physical `left`/`right` + `insets` into physical `layout.padding` and clears
    ///   logical inline flags.
    /// - Inherited direction (`None`): promotes any unset inline edge from base horizontal padding;
    ///   folds symmetric horizontal insets directly into both logical edges, folds symmetric
    ///   logical edges into physical padding, and preserves asymmetric logical + asymmetric
    ///   physical horizontal insets via the sparse `PaddingInsets` overlay so Taffy and Web CSS
    ///   both honor inherited RTL dynamically.
    #[inline]
    pub fn add_padding_insets(mut self, insets: EdgeInsets) -> Self {
        let add_top = Self::sanitize(insets.top).max(0.0);
        let add_right = Self::sanitize(insets.right).max(0.0);
        let add_bottom = Self::sanitize(insets.bottom).max(0.0);
        let add_left = Self::sanitize(insets.left).max(0.0);
        let m = self.layout_mask.bits();
        let cur_top = if (m & L_PAD_TOP) != 0 { self.layout.padding.top } else { 0.0 };
        let cur_right = if (m & L_PAD_RIGHT) != 0 { self.layout.padding.right } else { 0.0 };
        let cur_bottom = if (m & L_PAD_BOTTOM) != 0 { self.layout.padding.bottom } else { 0.0 };
        let cur_left = if (m & L_PAD_LEFT) != 0 { self.layout.padding.left } else { 0.0 };

        let new_top = Self::sanitize(cur_top + add_top).max(0.0);
        let new_bottom = Self::sanitize(cur_bottom + add_bottom).max(0.0);
        let em = self.layout_ext_mask.bits();

        if (em & E_PAD_INLINE_ANY) == 0 {
            let (prev_l, prev_r) = if (em & E_PAD_PHYS_X) != 0 {
                self.layout_ext().map_or((0.0, 0.0), |e| e.padding_phys_x)
            } else {
                (0.0, 0.0)
            };
            self.layout.padding = EdgeInsets {
                top: new_top,
                right: Self::sanitize(cur_right + prev_r + add_right).max(0.0),
                bottom: new_bottom,
                left: Self::sanitize(cur_left + prev_l + add_left).max(0.0),
            };
            self.layout_mask |= L_PAD_ALL;
            if (em & E_PAD_PHYS_X) != 0 {
                self.ext_mut().padding_phys_x = (0.0, 0.0);
                self.layout_ext_mask &= !E_PAD_PHYS_X;
            }
            return self;
        }

        let (pad_start, pad_end, prev_l, prev_r) = match self.layout_ext() {
            Some(ext) => (
                ((em & E_PAD_INLINE_START) != 0).then_some(ext.padding_inline.start).flatten(),
                ((em & E_PAD_INLINE_END) != 0).then_some(ext.padding_inline.end).flatten(),
                if (em & E_PAD_PHYS_X) != 0 { ext.padding_phys_x.0 } else { 0.0 },
                if (em & E_PAD_PHYS_X) != 0 { ext.padding_phys_x.1 } else { 0.0 },
            ),
            None => (None, None, 0.0, 0.0),
        };
        let total_l = Self::sanitize(prev_l + add_left).max(0.0);
        let total_r = Self::sanitize(prev_r + add_right).max(0.0);

        match self.direction_value() {
            Some(dir) => {
                let (base_l, base_r) = match dir {
                    LayoutDirection::Ltr => (pad_start.unwrap_or(cur_left), pad_end.unwrap_or(cur_right)),
                    LayoutDirection::Rtl => (pad_end.unwrap_or(cur_left), pad_start.unwrap_or(cur_right)),
                };
                self.layout.padding = EdgeInsets {
                    top: new_top,
                    right: Self::sanitize(base_r + total_r).max(0.0),
                    bottom: new_bottom,
                    left: Self::sanitize(base_l + total_l).max(0.0),
                };
                self.layout_mask |= L_PAD_ALL;
                let ext = self.ext_mut();
                ext.padding_inline = LogicalInlineEdges::default();
                ext.padding_phys_x = (0.0, 0.0);
                self.layout_ext_mask &= !(E_PAD_INLINE_ANY | E_PAD_PHYS_X);
            }
            None => {
                let base_start = pad_start.unwrap_or(cur_left);
                let base_end = pad_end.unwrap_or(cur_right);
                if total_l == total_r {
                    let s = Self::sanitize(base_start + total_l).max(0.0);
                    let e = Self::sanitize(base_end + total_r).max(0.0);
                    self.layout.padding = EdgeInsets {
                        top: new_top,
                        right: Self::sanitize(cur_right + total_r).max(0.0),
                        bottom: new_bottom,
                        left: Self::sanitize(cur_left + total_l).max(0.0),
                    };
                    self.layout_mask |= L_PAD_ALL;
                    let ext = self.ext_mut();
                    ext.padding_inline.start = Some(s);
                    ext.padding_inline.end = Some(e);
                    ext.padding_phys_x = (0.0, 0.0);
                    self.layout_ext_mask |= E_PAD_INLINE_START | E_PAD_INLINE_END;
                    self.layout_ext_mask &= !E_PAD_PHYS_X;
                } else if base_start == base_end {
                    self.layout.padding = EdgeInsets {
                        top: new_top,
                        right: Self::sanitize(base_end + total_r).max(0.0),
                        bottom: new_bottom,
                        left: Self::sanitize(base_start + total_l).max(0.0),
                    };
                    self.layout_mask |= L_PAD_ALL;
                    let ext = self.ext_mut();
                    ext.padding_inline = LogicalInlineEdges::default();
                    ext.padding_phys_x = (0.0, 0.0);
                    self.layout_ext_mask &= !(E_PAD_INLINE_ANY | E_PAD_PHYS_X);
                } else {
                    self.layout.padding = EdgeInsets {
                        top: new_top,
                        right: cur_right,
                        bottom: new_bottom,
                        left: cur_left,
                    };
                    self.layout_mask |= L_PAD_ALL;
                    let ext = self.ext_mut();
                    ext.padding_inline.start = Some(base_start);
                    ext.padding_inline.end = Some(base_end);
                    ext.padding_phys_x = (total_l, total_r);
                    self.layout_ext_mask |= E_PAD_INLINE_START | E_PAD_INLINE_END | E_PAD_PHYS_X;
                }
            }
        }
        self
    }

    /// Sets uniform margin on all four edges in logical points.
    #[inline]
    pub fn margin(mut self, v: f32) -> Self {
        self.layout.margin = EdgeInsets::all(Self::sanitize(v));
        self.layout_mask |= L_MAR_ALL;
        self.clear_calc_slots(crate::calc::MAR_ALL_CALC);
        self
    }

    /// Sets symmetric horizontal and vertical margin in logical points.
    #[inline]
    pub fn margin_xy(mut self, horizontal: f32, vertical: f32) -> Self {
        self.layout.margin =
            EdgeInsets::symmetric(Self::sanitize(vertical), Self::sanitize(horizontal));
        self.layout_mask |= L_MAR_ALL;
        self.clear_calc_slots(crate::calc::MAR_ALL_CALC);
        self
    }

    /// Sets left and right margin in logical points.
    #[inline]
    pub fn margin_x(mut self, v: f32) -> Self {
        use nativeview_tables::tables::calc_field as cf;
        let m = Self::sanitize(v);
        self.layout.margin.left = m;
        self.layout.margin.right = m;
        self.layout_mask |= L_MAR_X;
        self.clear_calc_slots(&[cf::MARGIN_LEFT, cf::MARGIN_RIGHT]);
        self
    }

    /// Sets top and bottom margin in logical points.
    #[inline]
    pub fn margin_y(mut self, v: f32) -> Self {
        use nativeview_tables::tables::calc_field as cf;
        let m = Self::sanitize(v);
        self.layout.margin.top = m;
        self.layout.margin.bottom = m;
        self.layout_mask |= L_MAR_Y;
        self.clear_calc_slots(&[cf::MARGIN_TOP, cf::MARGIN_BOTTOM]);
        self
    }

    /// Sets top margin in logical points.
    #[inline]
    pub fn margin_top(mut self, v: f32) -> Self {
        self.layout.margin.top = Self::sanitize(v);
        self.layout_mask |= L_MAR_TOP;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::MARGIN_TOP);
        self
    }

    /// Sets right margin in logical points.
    #[inline]
    pub fn margin_right(mut self, v: f32) -> Self {
        self.layout.margin.right = Self::sanitize(v);
        self.layout_mask |= L_MAR_RIGHT;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::MARGIN_RIGHT);
        self
    }

    /// Sets bottom margin in logical points.
    #[inline]
    pub fn margin_bottom(mut self, v: f32) -> Self {
        self.layout.margin.bottom = Self::sanitize(v);
        self.layout_mask |= L_MAR_BOTTOM;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::MARGIN_BOTTOM);
        self
    }

    /// Sets left margin in logical points.
    #[inline]
    pub fn margin_left(mut self, v: f32) -> Self {
        self.layout.margin.left = Self::sanitize(v);
        self.layout_mask |= L_MAR_LEFT;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::MARGIN_LEFT);
        self
    }

    /// Sets all four margin edges from [`EdgeInsets`].
    #[inline]
    pub fn margin_insets(mut self, insets: EdgeInsets) -> Self {
        self.layout.margin = EdgeInsets {
            top: Self::sanitize(insets.top),
            right: Self::sanitize(insets.right),
            bottom: Self::sanitize(insets.bottom),
            left: Self::sanitize(insets.left),
        };
        self.layout_mask |= L_MAR_ALL;
        self.clear_calc_slots(crate::calc::MAR_ALL_CALC);
        self
    }
}
