//! Extended layout (`flex-basis`, `aspect-ratio`, `position`, CSS Grid, RTL logical layout)
//! and 2D [`Transform2D`] builders on [`TypedStyle`].

use crate::origins;
use nativeview_abi::Dimension;
use nativeview_tables::layout_ext::{
    GridLine, GridSingleTrack, GridTrack, GridTrackPlacement, LayoutDirection, LogicalInlineEdges,
    PositionMode,
};
use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, ContainerType, Display, GridAutoFlow,
};

use crate::mask::{
    E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION, E_DISPLAY, E_FLEX_BASIS,
    E_GRID_AUTO_COLS, E_GRID_AUTO_FLOW, E_GRID_AUTO_ROWS, E_GRID_COLS, E_GRID_COL_ITEM,
    E_GRID_ROWS, E_GRID_ROW_ITEM,
    E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP, E_MAR_INLINE_END,
    E_MAR_INLINE_START, E_ORDER, E_PAD_INLINE_ANY, E_PAD_INLINE_END, E_PAD_INLINE_START,
    E_PAD_PHYS_X, E_POSITION, E_ROW_GAP, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_X,
};
use crate::TypedStyle;

#[origins(writes)]
impl TypedStyle {
    // --- Extended Flexbox & Sizing ---

    /// Sets CSS Flex/Grid item visual & paint order (`order`; default `0`, negative allowed).
    #[inline]
    pub fn order(mut self, order: i32) -> Self {
        self.ext_mut().order = order;
        self.layout_ext_mask |= E_ORDER;
        self
    }

    /// Sets `flex-basis`.
    #[inline]
    pub fn flex_basis(mut self, dim: Dimension) -> Self {
        self.ext_mut().flex_basis = Self::sanitize_dim(dim);
        self.layout_ext_mask |= E_FLEX_BASIS;
        self
    }

    /// Sets `flex-basis` in logical points.
    #[inline]
    pub fn flex_basis_px(self, v: f32) -> Self {
        self.flex_basis(Dimension::Points(Self::sanitize(v).max(0.0)))
    }

    /// Sets `flex-basis` as a percentage (`0.0..=100.0`).
    #[inline]
    pub fn flex_basis_pct(self, v: f32) -> Self {
        self.flex_basis(Dimension::Percent(Self::sanitize(v).clamp(0.0, 100.0)))
    }

    /// Sets preferred `aspect-ratio` (`width / height`, finite positive values only).
    #[inline]
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        if ratio.is_finite() && ratio > 0.0 {
            self.ext_mut().aspect_ratio = Some(ratio);
            self.layout_ext_mask |= E_ASPECT_RATIO;
        }
        self
    }

    // --- Positioning & Edge Insets ---

    /// Sets CSS `position` mode.
    #[inline]
    pub fn position(mut self, mode: PositionMode) -> Self {
        self.ext_mut().position = mode;
        self.layout_ext_mask |= E_POSITION;
        self
    }

    /// Sets `position: static`.
    #[inline]
    pub fn position_static(self) -> Self {
        self.position(PositionMode::Static)
    }

    /// Sets `position: relative`.
    #[inline]
    pub fn position_relative(self) -> Self {
        self.position(PositionMode::Relative)
    }

    /// Sets `position: absolute`.
    #[inline]
    pub fn position_absolute(self) -> Self {
        self.position(PositionMode::Absolute)
    }

    /// Sets `position: sticky`.
    #[inline]
    pub fn position_sticky(self) -> Self {
        self.position(PositionMode::Sticky)
    }

    /// Sets `position: fixed`.
    #[inline]
    pub fn position_fixed(self) -> Self {
        self.position(PositionMode::Fixed)
    }

    /// Sets positioned `top` inset.
    #[inline]
    pub fn inset_top(mut self, dim: Dimension) -> Self {
        self.ext_mut().insets.top = Self::sanitize_dim(dim);
        self.layout_ext_mask |= E_INSET_TOP;
        self
    }

    /// Sets positioned `top` inset in logical points.
    #[inline]
    pub fn inset_top_px(self, v: f32) -> Self {
        self.inset_top(Dimension::Points(Self::sanitize(v)))
    }

    /// Sets positioned `right` inset.
    #[inline]
    pub fn inset_right(mut self, dim: Dimension) -> Self {
        self.ext_mut().insets.right = Self::sanitize_dim(dim);
        self.layout_ext_mask |= E_INSET_RIGHT;
        self
    }

    /// Sets positioned `right` inset in logical points.
    #[inline]
    pub fn inset_right_px(self, v: f32) -> Self {
        self.inset_right(Dimension::Points(Self::sanitize(v)))
    }

    /// Sets positioned `bottom` inset.
    #[inline]
    pub fn inset_bottom(mut self, dim: Dimension) -> Self {
        self.ext_mut().insets.bottom = Self::sanitize_dim(dim);
        self.layout_ext_mask |= E_INSET_BOTTOM;
        self
    }

    /// Sets positioned `bottom` inset in logical points.
    #[inline]
    pub fn inset_bottom_px(self, v: f32) -> Self {
        self.inset_bottom(Dimension::Points(Self::sanitize(v)))
    }

    /// Sets positioned `left` inset.
    #[inline]
    pub fn inset_left(mut self, dim: Dimension) -> Self {
        self.ext_mut().insets.left = Self::sanitize_dim(dim);
        self.layout_ext_mask |= E_INSET_LEFT;
        self
    }

    /// Sets positioned `left` inset in logical points.
    #[inline]
    pub fn inset_left_px(self, v: f32) -> Self {
        self.inset_left(Dimension::Points(Self::sanitize(v)))
    }

    // --- CSS container queries ---

    /// CSS `container-type`: makes this box a query container for its descendants' `@container`
    /// rules ([`TypedStyle::at_container`]), with size containment on the queried axes.
    #[inline]
    pub fn container_type(mut self, container_type: ContainerType) -> Self {
        self.ext_mut().container_type = container_type;
        self.layout_ext_mask |= E_CONTAINER_TYPE;
        self
    }

    /// `container-type: inline-size` (width queries; height stays content-sized).
    #[inline]
    pub fn container_inline_size(self) -> Self {
        self.container_type(ContainerType::InlineSize)
    }

    /// `container-type: size` (width + height queries; both axes are size-contained).
    #[inline]
    pub fn container_size(self) -> Self {
        self.container_type(ContainerType::Size)
    }

    /// CSS `container-name`: names this query container for `@container <name> (...)` rules.
    pub fn container_name(mut self, name: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.extra_mut().container_name = Some(name.into());
        self
    }

    // --- Element anchoring, subtree `anchor_scope`, `anchor-fill`, & fallback queries ---

    fn anchor_mut(&mut self) -> &mut crate::AnchorStyle {
        nativeview_tables::usage::ANCHOR.mark();
        self.extra_mut()
            .anchor
            .get_or_insert_with(|| Box::new(crate::AnchorStyle::default()))
    }

    /// Declares a CSS `anchor-name` on this element so positioned nodes or overlays can anchor to it.
    #[inline]
    pub fn anchor_name(mut self, name: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.anchor_mut().anchor_name = Some(name.into());
        self
    }

    /// Establishes a subtree anchor scope (`anchor-scope: all`), isolating local anchor names inside
    /// repeated rows/cards without global ID collisions.
    #[inline]
    pub fn anchor_scope_all(mut self) -> Self {
        self.anchor_mut().anchor_scope_all = Some(true);
        self
    }

    /// Controls whether this node establishes `anchor-scope: all`.
    #[inline]
    pub fn anchor_scope(mut self, all: bool) -> Self {
        self.anchor_mut().anchor_scope_all = Some(all);
        self
    }

    /// Targets a named anchor (`position-anchor`) for in-tree element anchoring.
    #[inline]
    pub fn anchor_target(mut self, name: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.anchor_mut().anchor_target = Some(name.into());
        self
    }

    /// Sets how this anchored node matches its target anchor's laid-out dimensions (`anchor-size()` / `anchor-fill`).
    #[inline]
    pub fn anchor_fill(mut self, mode: AnchorSizeMatch) -> Self {
        self.anchor_mut().anchor_size_match = Some(mode);
        self
    }

    /// Matches both width and height of the target anchor (`anchor-fill`).
    #[inline]
    pub fn anchor_fill_both(self) -> Self {
        self.anchor_fill(AnchorSizeMatch::Both)
    }

    /// Matches the target anchor's laid-out width (`width: anchor-size(width)`).
    #[inline]
    pub fn anchor_fill_width(self) -> Self {
        self.anchor_fill(AnchorSizeMatch::Width)
    }

    /// Matches the target anchor's laid-out height (`height: anchor-size(height)`).
    #[inline]
    pub fn anchor_fill_height(self) -> Self {
        self.anchor_fill(AnchorSizeMatch::Height)
    }

    /// Sets the placement area relative to the target anchor (`Inset` or adjacent side/alignment).
    #[inline]
    pub fn anchor_placement(mut self, placement: AnchorPlacement) -> Self {
        self.anchor_mut().anchor_placement = Some(placement);
        self
    }

    /// Sets the main-axis gap in logical points for adjacent in-tree anchor placements.
    #[inline]
    pub fn anchor_offset(mut self, px: f32) -> Self {
        self.anchor_mut().anchor_offset_px = Some(Self::sanitize(px));
        self
    }

    /// Enables or disables collision flipping (`position-try-fallbacks`) on an adjacent in-tree anchored node.
    #[inline]
    pub fn anchor_flip(mut self, flip: bool) -> Self {
        self.anchor_mut().anchor_flip = Some(flip);
        self
    }

    /// Enables or disables viewport-clamping shift on an adjacent in-tree anchored node.
    #[inline]
    pub fn anchor_shift(mut self, shift: bool) -> Self {
        self.anchor_mut().anchor_shift = Some(shift);
        self
    }

    /// Attaches an `@container anchored(fallback: ...)` style rule evaluated against the nearest
    /// ancestor anchored element's resolved collision fallback.
    #[inline]
    pub fn on_anchor_fallback(
        self,
        query: AnchoredFallbackQuery,
        patch: impl Into<crate::PendingStylePatch>,
    ) -> Self {
        self.at_container(ContainerQuery::anchored_fallback(query), patch)
    }

    /// Fluent builder variant of [`Self::on_anchor_fallback`].
    #[inline]
    pub fn on_anchor_fallback_with(
        self,
        query: AnchoredFallbackQuery,
        build: impl FnOnce(crate::PendingStylePatch) -> crate::PendingStylePatch,
    ) -> Self {
        self.on_anchor_fallback(query, build(crate::PendingStylePatch::new()))
    }

    // --- CSS Grid ---

    /// Sets CSS `display` mode (`Flex`, `Grid`, `Block`, `None`).
    #[inline]
    pub fn display(mut self, display: Display) -> Self {
        self.ext_mut().display = display;
        self.layout_ext_mask |= E_DISPLAY;
        self
    }

    /// Shorthand for `display(Display::Grid)`.
    #[inline]
    pub fn display_grid(self) -> Self {
        self.display(Display::Grid)
    }

    /// Sets `grid-template-columns` tracks.
    #[inline]
    pub fn grid_cols(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        let g = self.ext_mut().grid_mut();
        g.template_columns_subgrid = false;
        g.template_columns = tracks.into();
        self.layout_ext_mask |= E_GRID_COLS;
        self
    }

    /// Sets `grid-template-rows` tracks.
    #[inline]
    pub fn grid_rows(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        let g = self.ext_mut().grid_mut();
        g.template_rows_subgrid = false;
        g.template_rows = tracks.into();
        self.layout_ext_mask |= E_GRID_ROWS;
        self
    }

    /// Sets `grid-template-columns: subgrid`.
    #[inline]
    pub fn grid_cols_subgrid(mut self) -> Self {
        let g = self.ext_mut().grid_mut();
        g.template_columns.clear();
        g.template_columns_subgrid = true;
        self.layout_ext_mask |= E_GRID_COLS;
        self
    }

    /// Sets `grid-template-rows: subgrid`.
    #[inline]
    pub fn grid_rows_subgrid(mut self) -> Self {
        let g = self.ext_mut().grid_mut();
        g.template_rows.clear();
        g.template_rows_subgrid = true;
        self.layout_ext_mask |= E_GRID_ROWS;
        self
    }

    /// Sets `grid-auto-columns` track sizing definitions.
    #[inline]
    pub fn grid_auto_cols(mut self, tracks: impl Into<Vec<GridSingleTrack>>) -> Self {
        self.ext_mut().grid_mut().auto_columns = tracks.into();
        self.layout_ext_mask |= E_GRID_AUTO_COLS;
        self
    }

    /// Sets `grid-auto-rows` track sizing definitions.
    #[inline]
    pub fn grid_auto_rows(mut self, tracks: impl Into<Vec<GridSingleTrack>>) -> Self {
        self.ext_mut().grid_mut().auto_rows = tracks.into();
        self.layout_ext_mask |= E_GRID_AUTO_ROWS;
        self
    }

    /// Sets `grid-auto-flow` placement mode.
    #[inline]
    pub fn grid_auto_flow(mut self, flow: GridAutoFlow) -> Self {
        self.ext_mut().grid_mut().auto_flow = flow;
        self.layout_ext_mask |= E_GRID_AUTO_FLOW;
        self
    }

    /// Sets CSS Grid / Flexbox `column-gap` in logical points.
    #[inline]
    pub fn column_gap(mut self, v: f32) -> Self {
        self.ext_mut().grid_mut().column_gap = Some(Self::sanitize(v).max(0.0));
        self.layout_ext_mask |= E_COL_GAP;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::COLUMN_GAP);
        self
    }

    /// Sets CSS Grid / Flexbox `row-gap` in logical points.
    #[inline]
    pub fn row_gap(mut self, v: f32) -> Self {
        self.ext_mut().grid_mut().row_gap = Some(Self::sanitize(v).max(0.0));
        self.layout_ext_mask |= E_ROW_GAP;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::ROW_GAP);
        self
    }

    /// Sets `grid-column` item placement.
    #[inline]
    pub fn grid_column(mut self, placement: GridTrackPlacement) -> Self {
        self.ext_mut().grid_item.column = placement;
        self.layout_ext_mask |= E_GRID_COL_ITEM;
        self
    }

    /// Sets `grid-row` item placement.
    #[inline]
    pub fn grid_row(mut self, placement: GridTrackPlacement) -> Self {
        self.ext_mut().grid_item.row = placement;
        self.layout_ext_mask |= E_GRID_ROW_ITEM;
        self
    }

    /// Sets `grid-column-start` while preserving `grid-column-end`.
    #[inline]
    pub fn grid_column_start(mut self, start: GridLine) -> Self {
        self.ext_mut().grid_item.column.start = start;
        self.layout_ext_mask |= E_GRID_COL_ITEM;
        self
    }

    /// Sets `grid-column-end` while preserving `grid-column-start`.
    #[inline]
    pub fn grid_column_end(mut self, end: GridLine) -> Self {
        self.ext_mut().grid_item.column.end = end;
        self.layout_ext_mask |= E_GRID_COL_ITEM;
        self
    }

    /// Sets `grid-row-start` while preserving `grid-row-end`.
    #[inline]
    pub fn grid_row_start(mut self, start: GridLine) -> Self {
        self.ext_mut().grid_item.row.start = start;
        self.layout_ext_mask |= E_GRID_ROW_ITEM;
        self
    }

    /// Sets `grid-row-end` while preserving `grid-row-start`.
    #[inline]
    pub fn grid_row_end(mut self, end: GridLine) -> Self {
        self.ext_mut().grid_item.row.end = end;
        self.layout_ext_mask |= E_GRID_ROW_ITEM;
        self
    }

    /// Sets `grid-column: span <span`>.
    #[inline]
    pub fn grid_column_span(self, span: u16) -> Self {
        self.grid_column(GridTrackPlacement::span(span))
    }

    /// Sets `grid-row: span <span`>.
    #[inline]
    pub fn grid_row_span(self, span: u16) -> Self {
        self.grid_row(GridTrackPlacement::span(span))
    }

    // --- RTL Logical Layout ---

    /// Sets layout writing direction (`Ltr` or `Rtl`).
    #[inline]
    pub fn direction(mut self, dir: LayoutDirection) -> Self {
        self.ext_mut().direction = Some(dir);
        self.layout_ext_mask |= E_DIRECTION;
        self
    }

    /// Returns the explicit layout writing direction set on this style, if any.
    #[inline]
    pub fn direction_value(&self) -> Option<LayoutDirection> {
        if self.layout_ext_mask.contains(E_DIRECTION) {
            self.layout_ext().and_then(|e| e.direction)
        } else {
            None
        }
    }

    /// Shorthand for `direction(LayoutDirection::Rtl)`.
    #[inline]
    pub fn rtl(self) -> Self {
        self.direction(LayoutDirection::Rtl)
    }

    /// Shorthand for `direction(LayoutDirection::Ltr)`.
    #[inline]
    pub fn ltr(self) -> Self {
        self.direction(LayoutDirection::Ltr)
    }

    /// Clears horizontal logical-inline and additive physical-overlay padding state when physical
    /// horizontal padding edges are overwritten by a setter or [`TypedStyle::merge`].
    ///
    /// Clears `padding_phys_x` per-edge (`clear_left` -> `.0`, `clear_right` -> `.1`), dropping
    /// `E_PAD_PHYS_X` once both edges reach `0.0`. Also clears `E_PAD_INLINE_ANY` (promoting the
    /// untouched inline edge into `layout.padding` on single-edge overrides, respecting `Rtl`) so
    /// stale logical inline edges cannot shadow newly written physical edges.
    pub(crate) fn clear_horizontal_padding_ext(
        &mut self,
        clear_left: bool,
        clear_right: bool,
        dir: Option<LayoutDirection>,
    ) {
        let em = self.layout_ext_mask.bits();
        if (em & (E_PAD_INLINE_ANY | E_PAD_PHYS_X)) == 0 {
            return;
        }
        if (em & E_PAD_INLINE_ANY) != 0 {
            if clear_left != clear_right {
                let lm = self.layout_mask.bits();
                let (pad_start, pad_end) = self.layout_ext().map_or((None, None), |e| {
                    (
                        ((em & E_PAD_INLINE_START) != 0).then_some(e.padding_inline.start).flatten(),
                        ((em & E_PAD_INLINE_END) != 0).then_some(e.padding_inline.end).flatten(),
                    )
                });
                let pad_start = pad_start
                    .or_else(|| (lm & L_PAD_LEFT != 0).then_some(self.layout.padding.left));
                let pad_end = pad_end
                    .or_else(|| (lm & L_PAD_RIGHT != 0).then_some(self.layout.padding.right));
                let is_rtl = dir == Some(LayoutDirection::Rtl);
                if clear_left {
                    if let Some(v) = if is_rtl { pad_start } else { pad_end } {
                        self.layout.padding.right = v;
                        self.layout_mask |= L_PAD_RIGHT;
                    } else {
                        self.layout_mask &= !L_PAD_RIGHT;
                    }
                } else if let Some(v) = if is_rtl { pad_end } else { pad_start } {
                    self.layout.padding.left = v;
                    self.layout_mask |= L_PAD_LEFT;
                } else {
                    self.layout_mask &= !L_PAD_LEFT;
                }
            }
            self.ext_mut().padding_inline = LogicalInlineEdges::default();
            self.layout_ext_mask &= !E_PAD_INLINE_ANY;
        }
        if (em & E_PAD_PHYS_X) != 0 {
            let ext = self.ext_mut();
            if clear_left {
                ext.padding_phys_x.0 = 0.0;
            }
            if clear_right {
                ext.padding_phys_x.1 = 0.0;
            }
            if ext.padding_phys_x == (0.0, 0.0) {
                self.layout_ext_mask &= !E_PAD_PHYS_X;
            }
        }
    }

    /// Clears conflicting physical horizontal padding bits and stale `padding_phys_x` overlay
    /// when logical `padding_inline_start` / `padding_inline_end` is set or merged.
    pub(crate) fn prepare_inline_padding(
        &mut self,
        set_start: bool,
        set_end: bool,
        dir: Option<LayoutDirection>,
        clear_phys: bool,
    ) {
        if clear_phys && (self.layout_ext_mask.bits() & E_PAD_PHYS_X) != 0 {
            let ext = self.ext_mut();
            match dir {
                Some(LayoutDirection::Ltr) => {
                    if set_start { ext.padding_phys_x.0 = 0.0; }
                    if set_end { ext.padding_phys_x.1 = 0.0; }
                }
                Some(LayoutDirection::Rtl) => {
                    if set_start { ext.padding_phys_x.1 = 0.0; }
                    if set_end { ext.padding_phys_x.0 = 0.0; }
                }
                None => ext.padding_phys_x = (0.0, 0.0),
            }
            if ext.padding_phys_x == (0.0, 0.0) {
                self.layout_ext_mask &= !E_PAD_PHYS_X;
            }
        }
        let lm = self.layout_mask.bits();
        if (lm & L_PAD_X) == 0 {
            return;
        }
        let em = self.layout_ext_mask.bits();
        // If inline padding is already active, `L_PAD_LEFT`/`L_PAD_RIGHT` hold logical start/end;
        // otherwise they are physical left/right and map swapped in explicit RTL.
        let swap_rtl = dir == Some(LayoutDirection::Rtl) && (em & E_PAD_INLINE_ANY) == 0;
        let (start_bit, start_val, end_bit, end_val) = if swap_rtl {
            (L_PAD_RIGHT, self.layout.padding.right, L_PAD_LEFT, self.layout.padding.left)
        } else {
            (L_PAD_LEFT, self.layout.padding.left, L_PAD_RIGHT, self.layout.padding.right)
        };
        if !set_start && (lm & start_bit) != 0 && (em & E_PAD_INLINE_START) == 0 {
            self.ext_mut().padding_inline.start = Some(start_val);
            self.layout_ext_mask |= E_PAD_INLINE_START;
        }
        if !set_end && (lm & end_bit) != 0 && (em & E_PAD_INLINE_END) == 0 {
            self.ext_mut().padding_inline.end = Some(end_val);
            self.layout_ext_mask |= E_PAD_INLINE_END;
        }
        self.layout_mask &= !L_PAD_X;
    }

    /// Sets logical `padding-inline-start` in points (maps to left in LTR, right in RTL).
    #[inline]
    pub fn padding_inline_start(mut self, v: f32) -> Self {
        let dir = self.direction_value();
        self.prepare_inline_padding(true, false, dir, true);
        self.ext_mut().padding_inline.start = Some(Self::sanitize(v).max(0.0));
        self.layout_ext_mask |= E_PAD_INLINE_START;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::PADDING_LEFT);
        self
    }

    /// Sets logical `padding-inline-end` in points (maps to right in LTR, left in RTL).
    #[inline]
    pub fn padding_inline_end(mut self, v: f32) -> Self {
        let dir = self.direction_value();
        self.prepare_inline_padding(false, true, dir, true);
        self.ext_mut().padding_inline.end = Some(Self::sanitize(v).max(0.0));
        self.layout_ext_mask |= E_PAD_INLINE_END;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::PADDING_RIGHT);
        self
    }

    /// Sets logical `margin-inline-start` in points.
    #[inline]
    pub fn margin_inline_start(mut self, v: f32) -> Self {
        self.ext_mut().margin_inline.start = Some(Self::sanitize(v));
        self.layout_ext_mask |= E_MAR_INLINE_START;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::MARGIN_LEFT);
        self
    }

    /// Sets logical `margin-inline-end` in points.
    #[inline]
    pub fn margin_inline_end(mut self, v: f32) -> Self {
        self.ext_mut().margin_inline.end = Some(Self::sanitize(v));
        self.layout_ext_mask |= E_MAR_INLINE_END;
        self.clear_calc_slot(nativeview_tables::tables::calc_field::MARGIN_RIGHT);
        self
    }
}
