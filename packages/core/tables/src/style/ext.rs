//! Ergonomic style & layout builder extension ([`StylePatchExt`]) directly on
//! [`nativeview_store::RowPatch`] (and any wrapper exposing [`StylePatchExt::row_patch_mut`]).
//!
//! Every method writes typed masked word ops directly targeting core `tables::*` rows (`Layout`,
//! `Visual`, `Typography`, `Transform`, `Interaction`, `GridLayout`, `GridItem`) with zero
//! intermediate patch structs or codecs.

use nativeview_abi::{ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify};
use nativeview_store::{Length, ResourceId, Rgba, RowPatch};

use crate::style_layers::dim_to_length;
use crate::interaction::CursorKind;
use crate::layout_ext::{GridTrackPlacement, LayoutDirection, LayoutExt, PositionMode};
use crate::snapshots::{
    apply_patch_to_layout, apply_patch_to_layout_ext, apply_patch_to_visual, LayoutSnapshot,
    VisualSnapshot,
};
use crate::tables::{
    AlignItems, ContainerType, Direction, Display, FlexWrap, FontStyle, GridItem, GridLayout,
    Interaction, Isolation, JustifyContent, Layout, Overflow, TextAlign, TextDecoration,
    Transform, Typography, UserSelect, Visual,
};
use crate::transform::Transform2D;

use crate::layout_ext::sanitize;

/// Fluent core-table style & layout builders implemented directly on [`RowPatch`].
pub trait StylePatchExt: Sized {
    /// Borrows the underlying [`RowPatch`].
    fn row_patch(&self) -> &RowPatch;
    /// Mutably borrows the underlying [`RowPatch`].
    fn row_patch_mut(&mut self) -> &mut RowPatch;

    /// Sets `Layout::flex_direction`.
    #[inline]
    fn flex_direction(mut self, dir: FlexDirection) -> Self {
        self.row_patch_mut().set(Layout::FLEX_DIRECTION, dir);
        self
    }
    /// Sets `Layout::flex_direction` to [`FlexDirection::Row`].
    #[inline]
    fn flex_row(self) -> Self { self.flex_direction(FlexDirection::Row) }
    /// Sets `Layout::flex_direction` to [`FlexDirection::Column`].
    #[inline]
    fn flex_col(self) -> Self { self.flex_direction(FlexDirection::Column) }

    /// Sets `Layout::justify_content`.
    #[inline]
    fn justify_content(mut self, j: FlexJustify) -> Self {
        self.row_patch_mut()
            .set(Layout::JUSTIFY_CONTENT, JustifyContent::from(j));
        self
    }

    /// Sets `Layout::align_items`.
    #[inline]
    fn align_items(mut self, a: FlexAlign) -> Self {
        self.row_patch_mut()
            .set(Layout::ALIGN_ITEMS, AlignItems::from(a));
        self
    }

    /// Sets `Layout::flex_grow` (clamped `>= 0.0`).
    #[inline]
    fn flex_grow(mut self, v: f32) -> Self {
        self.row_patch_mut().set(Layout::FLEX_GROW, sanitize(v).max(0.0));
        self
    }
    /// Sets `Layout::flex_shrink` (clamped `>= 0.0`).
    #[inline]
    fn flex_shrink(mut self, v: f32) -> Self {
        self.row_patch_mut().set(Layout::FLEX_SHRINK, sanitize(v).max(0.0));
        self
    }
    /// Sets both `Layout::row_gap` and `Layout::column_gap` in logical points.
    #[inline]
    fn gap(mut self, v: f32) -> Self {
        let len = Length::points(sanitize(v).max(0.0));
        self.row_patch_mut()
            .set(Layout::ROW_GAP, len)
            .set(Layout::COLUMN_GAP, len);
        self
    }
    /// Sets `Layout::column_gap` in logical points.
    #[inline]
    fn column_gap(mut self, v: f32) -> Self {
        self.row_patch_mut()
            .set(Layout::COLUMN_GAP, Length::points(sanitize(v).max(0.0)));
        self
    }
    /// Sets `Layout::row_gap` in logical points.
    #[inline]
    fn row_gap(mut self, v: f32) -> Self {
        self.row_patch_mut()
            .set(Layout::ROW_GAP, Length::points(sanitize(v).max(0.0)));
        self
    }

    /// Sets `Layout::width` from a [`Dimension`].
    #[inline]
    fn width(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::WIDTH, dim_to_length(d));
        self
    }
    /// Sets `Layout::width` in logical points (`px`).
    #[inline]
    fn width_px(self, v: f32) -> Self { self.width(Dimension::Points(sanitize(v).max(0.0))) }
    /// Sets `Layout::width` as a percentage (`0.0..=100.0`).
    #[inline]
    fn width_pct(self, v: f32) -> Self { self.width(Dimension::Percent(sanitize(v).clamp(0.0, 100.0))) }
    /// Sets `Layout::width` to `auto`.
    #[inline]
    fn width_auto(self) -> Self { self.width(Dimension::Auto) }

    /// Sets `Layout::height` from a [`Dimension`].
    #[inline]
    fn height(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::HEIGHT, dim_to_length(d));
        self
    }
    /// Sets `Layout::height` in logical points (`px`).
    #[inline]
    fn height_px(self, v: f32) -> Self { self.height(Dimension::Points(sanitize(v).max(0.0))) }
    /// Sets `Layout::height` as a percentage (`0.0..=100.0`).
    #[inline]
    fn height_pct(self, v: f32) -> Self { self.height(Dimension::Percent(sanitize(v).clamp(0.0, 100.0))) }
    /// Sets `Layout::height` to `auto`.
    #[inline]
    fn height_auto(self) -> Self { self.height(Dimension::Auto) }

    /// Sets `Layout::min_width` from a [`Dimension`].
    #[inline]
    fn min_width(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::MIN_WIDTH, dim_to_length(d));
        self
    }
    /// Sets `Layout::min_width` in logical points (`px`).
    #[inline]
    fn min_width_px(self, v: f32) -> Self { self.min_width(Dimension::Points(sanitize(v).max(0.0))) }
    /// Sets `Layout::max_width` from a [`Dimension`].
    #[inline]
    fn max_width(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::MAX_WIDTH, dim_to_length(d));
        self
    }
    /// Sets `Layout::max_width` in logical points (`px`).
    #[inline]
    fn max_width_px(self, v: f32) -> Self { self.max_width(Dimension::Points(sanitize(v).max(0.0))) }
    /// Sets `Layout::min_height` from a [`Dimension`].
    #[inline]
    fn min_height(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::MIN_HEIGHT, dim_to_length(d));
        self
    }
    /// Sets `Layout::min_height` in logical points (`px`).
    #[inline]
    fn min_height_px(self, v: f32) -> Self { self.min_height(Dimension::Points(sanitize(v).max(0.0))) }
    /// Sets `Layout::max_height` from a [`Dimension`].
    #[inline]
    fn max_height(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::MAX_HEIGHT, dim_to_length(d));
        self
    }
    /// Sets `Layout::max_height` in logical points (`px`).
    #[inline]
    fn max_height_px(self, v: f32) -> Self { self.max_height(Dimension::Points(sanitize(v).max(0.0))) }

    /// Sets uniform padding on all four edges in logical points.
    #[inline]
    fn padding(self, v: f32) -> Self { self.padding_insets(EdgeInsets::all(sanitize(v).max(0.0))) }
    /// Sets symmetric horizontal (`h`) and vertical (`v`) padding in logical points.
    #[inline]
    fn padding_xy(self, h: f32, v: f32) -> Self {
        self.padding_insets(EdgeInsets::symmetric(sanitize(v).max(0.0), sanitize(h).max(0.0)))
    }
    /// Sets physical top/right/bottom/left padding from [`EdgeInsets`].
    #[inline]
    fn padding_insets(mut self, insets: EdgeInsets) -> Self {
        self.row_patch_mut()
            .set(Layout::PADDING_TOP, Length::points(sanitize(insets.top).max(0.0)))
            .set(Layout::PADDING_RIGHT, Length::points(sanitize(insets.right).max(0.0)))
            .set(Layout::PADDING_BOTTOM, Length::points(sanitize(insets.bottom).max(0.0)))
            .set(Layout::PADDING_LEFT, Length::points(sanitize(insets.left).max(0.0)))
            .set(Layout::PADDING_INLINE_LOGICAL, false);
        self
    }

    /// Sets uniform margin on all four edges in logical points.
    #[inline]
    fn margin(self, v: f32) -> Self { self.margin_insets(EdgeInsets::all(sanitize(v))) }
    /// Sets symmetric horizontal (`h`) and vertical (`v`) margin in logical points.
    #[inline]
    fn margin_xy(self, h: f32, v: f32) -> Self {
        self.margin_insets(EdgeInsets::symmetric(sanitize(v), sanitize(h)))
    }
    /// Sets physical top/right/bottom/left margin from [`EdgeInsets`].
    #[inline]
    fn margin_insets(mut self, insets: EdgeInsets) -> Self {
        self.row_patch_mut()
            .set(Layout::MARGIN_TOP, Length::points(sanitize(insets.top)))
            .set(Layout::MARGIN_RIGHT, Length::points(sanitize(insets.right)))
            .set(Layout::MARGIN_BOTTOM, Length::points(sanitize(insets.bottom)))
            .set(Layout::MARGIN_LEFT, Length::points(sanitize(insets.left)))
            .set(Layout::MARGIN_INLINE_LOGICAL, false);
        self
    }

    /// Sets solid `Visual::background` color.
    #[inline]
    fn bg(mut self, c: ColorRgba) -> Self {
        self.row_patch_mut().set(Visual::BACKGROUND, Rgba::from(c));
        self
    }
    /// Alias for [`Self::bg`].
    #[inline]
    fn background(self, c: ColorRgba) -> Self { self.bg(c) }
    /// Sets `Visual::background_fill` to a pre-interned gradient [`ResourceId`].
    #[inline]
    fn background_fill_id(mut self, id: ResourceId) -> Self {
        self.row_patch_mut().set_res_id(Visual::BACKGROUND_FILL, id);
        self
    }

    /// Sets inherited `Typography::color`.
    #[inline]
    fn color(mut self, c: ColorRgba) -> Self {
        self.row_patch_mut().set(Typography::COLOR, Rgba::from(c));
        self
    }
    /// Alias for [`Self::color`].
    #[inline]
    fn text_color(self, c: ColorRgba) -> Self { self.color(c) }

    /// Sets both `Visual::border_width` and `Visual::border_color`.
    #[inline]
    fn border(mut self, w: f32, c: ColorRgba) -> Self {
        self.row_patch_mut()
            .set(Visual::BORDER_WIDTH, sanitize(w).max(0.0))
            .set(Visual::BORDER_COLOR, Rgba::from(c));
        self
    }
    /// Sets `Visual::border_width` in logical points.
    #[inline]
    fn border_width(mut self, w: f32) -> Self {
        self.row_patch_mut().set(Visual::BORDER_WIDTH, sanitize(w).max(0.0));
        self
    }
    /// Sets `Visual::border_color`.
    #[inline]
    fn border_color(mut self, c: ColorRgba) -> Self {
        self.row_patch_mut().set(Visual::BORDER_COLOR, Rgba::from(c));
        self
    }
    /// Sets both layout-neutral `Visual::outline_width` and `Visual::outline_color`.
    #[inline]
    fn outline(mut self, w: f32, c: ColorRgba) -> Self {
        self.row_patch_mut()
            .set(Visual::OUTLINE_WIDTH, sanitize(w).max(0.0))
            .set(Visual::OUTLINE_COLOR, Rgba::from(c));
        self
    }
    /// Sets layout-neutral `Visual::outline_width` in logical points.
    #[inline]
    fn outline_width(mut self, w: f32) -> Self {
        self.row_patch_mut().set(Visual::OUTLINE_WIDTH, sanitize(w).max(0.0));
        self
    }
    /// Sets layout-neutral `Visual::outline_color`.
    #[inline]
    fn outline_color(mut self, c: ColorRgba) -> Self {
        self.row_patch_mut().set(Visual::OUTLINE_COLOR, Rgba::from(c));
        self
    }
    /// Sets layout-neutral `Visual::outline_offset` in logical points.
    #[inline]
    fn outline_offset(mut self, offset: f32) -> Self {
        self.row_patch_mut().set(Visual::OUTLINE_OFFSET, sanitize(offset));
        self
    }
    /// Sets uniform `Visual::border_radius` in logical points.
    #[inline]
    fn radius(mut self, r: f32) -> Self {
        self.row_patch_mut().set(Visual::BORDER_RADIUS, sanitize(r).max(0.0));
        self
    }
    /// Alias for [`Self::radius`].
    #[inline]
    fn border_radius(self, r: f32) -> Self { self.radius(r) }
    /// Sets `Visual::corner_curve` (`Circular` vs `Continuous` G2 squircle).
    #[inline]
    fn corner_curve(mut self, curve: crate::tables::CornerCurve) -> Self {
        self.row_patch_mut().set(Visual::CORNER_CURVE, curve);
        self
    }
    /// Sets `Visual::color_scheme` (`Auto`, `Light`, or `Dark`) for native controls & scrollbars.
    #[inline]
    fn color_scheme(mut self, scheme: impl Into<crate::tables::ColorSchemeHint>) -> Self {
        self.row_patch_mut().set(Visual::COLOR_SCHEME, scheme.into());
        self
    }
    /// Alias for [`Self::corner_curve`] (`border-curve: continuous`).
    #[inline]
    fn border_curve(self, curve: crate::tables::CornerCurve) -> Self {
        self.corner_curve(curve)
    }
    /// Shorthand for [`Self::corner_curve`] with [`crate::tables::CornerCurve::Continuous`].
    #[inline]
    fn squircle(self) -> Self {
        self.corner_curve(crate::tables::CornerCurve::Continuous)
    }
    /// Sets `Visual::clip_path` to a pre-interned [`crate::ClipShapeRes`] [`ResourceId`].
    #[inline]
    fn clip_path_id(mut self, id: ResourceId) -> Self { self.row_patch_mut().set_res_id(Visual::CLIP_PATH, id); self }
    /// Sets `Visual::border_shape` to a pre-interned [`crate::BoxShapeRes`] [`ResourceId`].
    #[inline]
    fn border_shape_id(mut self, id: ResourceId) -> Self { self.row_patch_mut().set_res_id(Visual::BORDER_SHAPE, id); self }
    /// Sets `Typography::font_variations` to a pre-interned [`crate::FontVariations`] [`ResourceId`].
    #[inline]
    fn font_variations_id(mut self, id: ResourceId) -> Self { self.row_patch_mut().set_res_id(Typography::FONT_VARIATIONS, id); self }
    /// Sets `Visual::opacity` clamped to `0.0..=1.0`.
    #[inline]
    fn opacity(mut self, o: f32) -> Self {
        self.row_patch_mut().set(Visual::OPACITY, sanitize(o).clamp(0.0, 1.0));
        self
    }
    /// Sets `Typography::font_size` in logical points (`>= 1.0`).
    #[inline]
    fn font_size(mut self, px: f32) -> Self {
        self.row_patch_mut().set(Typography::FONT_SIZE, sanitize(px).max(1.0));
        self
    }
    /// Sets an explicit `Visual::z_index`.
    #[inline]
    fn z_index(mut self, z: i32) -> Self {
        self.row_patch_mut().set(Visual::Z_INDEX, Some(z));
        self
    }
    /// Clears `Visual::z_index` back to CSS `auto`.
    #[inline]
    fn z_index_auto(mut self) -> Self {
        self.row_patch_mut().set(Visual::Z_INDEX, None);
        self
    }
    /// Sets `Visual::isolation`.
    #[inline]
    fn isolation(mut self, isolation: Isolation) -> Self {
        self.row_patch_mut().set(Visual::ISOLATION, isolation);
        self
    }
    /// Sets `Layout::flex_wrap`.
    #[inline]
    fn flex_wrap(mut self, wrap: FlexWrap) -> Self {
        self.row_patch_mut().set(Layout::FLEX_WRAP, wrap);
        self
    }
    /// Sets both `Visual::overflow_x` and `Visual::overflow_y`.
    #[inline]
    fn overflow(mut self, ov: Overflow) -> Self {
        self.row_patch_mut()
            .set(Visual::OVERFLOW_X, ov)
            .set(Visual::OVERFLOW_Y, ov);
        self
    }
    /// Sets `Visual::overflow_x`.
    #[inline]
    fn overflow_x(mut self, ov: Overflow) -> Self {
        self.row_patch_mut().set(Visual::OVERFLOW_X, ov);
        self
    }
    /// Sets `Visual::overflow_y`.
    #[inline]
    fn overflow_y(mut self, ov: Overflow) -> Self {
        self.row_patch_mut().set(Visual::OVERFLOW_Y, ov);
        self
    }
    /// Sets both `Visual::overflow_x` and `Visual::overflow_y` to [`Overflow::Clip`].
    #[inline]
    fn overflow_clip(self) -> Self {
        self.overflow(Overflow::Clip)
    }
    /// Sets `Scroll::fading_edge_length` in logical pixels (`>= 0.0`).
    #[inline]
    fn fading_edge_length(mut self, dp: f32) -> Self {
        self.row_patch_mut()
            .set(crate::tables::Scroll::FADING_EDGE_LENGTH, sanitize(dp).max(0.0));
        self
    }
    /// Sets `Typography::text_align`.
    #[inline]
    fn text_align(mut self, align: TextAlign) -> Self {
        self.row_patch_mut().set(Typography::TEXT_ALIGN, align);
        self
    }
    /// Sets `Typography::user_select`.
    #[inline]
    fn user_select(mut self, mode: UserSelect) -> Self {
        self.row_patch_mut().set(Typography::USER_SELECT, mode);
        self
    }
    /// Sets `Typography::font_weight` clamped to `1..=1000`.
    #[inline]
    fn font_weight(mut self, weight: u16) -> Self {
        self.row_patch_mut().set(Typography::FONT_WEIGHT, weight.clamp(1, 1000));
        self
    }
    /// Sets `Typography::font_style`.
    #[inline]
    fn font_style(mut self, style: FontStyle) -> Self {
        self.row_patch_mut().set(Typography::FONT_STYLE, style);
        self
    }
    /// Sets CSS `letter-spacing` in logical pixels (px).
    #[inline]
    fn letter_spacing(mut self, px: f32) -> Self {
        self.row_patch_mut()
            .set(Typography::LETTER_SPACING, sanitize(px));
        self
    }
    /// Sets `Typography::text_decoration`.
    #[inline]
    fn text_decoration(mut self, decoration: TextDecoration) -> Self { self.row_patch_mut().set(Typography::TEXT_DECORATION, decoration); self }
    /// Sets `Typography::text_transform`.
    #[inline]
    fn text_transform(mut self, transform: crate::tables::TextTransform) -> Self { self.row_patch_mut().set(Typography::TEXT_TRANSFORM, transform); self }
    /// Sets `Layout::display`.
    #[inline]
    fn display(mut self, display: Display) -> Self {
        self.row_patch_mut().set(Layout::DISPLAY, display);
        self
    }
    /// Sets `Layout::display` to [`Display::Grid`].
    #[inline]
    fn display_grid(self) -> Self { self.display(Display::Grid) }
    /// Sets `Layout::container_type`.
    #[inline]
    fn container_type(mut self, ct: ContainerType) -> Self {
        self.row_patch_mut().set(Layout::CONTAINER_TYPE, ct);
        self
    }
    /// Sets `Layout::container_type` to [`ContainerType::InlineSize`].
    #[inline]
    fn container_inline_size(self) -> Self { self.container_type(ContainerType::InlineSize) }
    /// Sets `Layout::container_type` to [`ContainerType::Size`].
    #[inline]
    fn container_size(self) -> Self { self.container_type(ContainerType::Size) }
    /// Sets `Interaction::cursor`.
    #[inline]
    fn cursor(mut self, cursor: CursorKind) -> Self {
        self.row_patch_mut().set(Interaction::CURSOR, cursor);
        self
    }
    /// Sets `Layout::flex_basis` from a [`Dimension`].
    #[inline]
    fn flex_basis(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::FLEX_BASIS, dim_to_length(d));
        self
    }
    /// Sets `Layout::flex_basis` in logical points (`px`).
    #[inline]
    fn flex_basis_px(self, v: f32) -> Self { self.flex_basis(Dimension::Points(sanitize(v).max(0.0))) }
    /// Sets `Layout::flex_basis` as a percentage (`0.0..=100.0`).
    #[inline]
    fn flex_basis_pct(self, v: f32) -> Self {
        self.flex_basis(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)))
    }
    /// Sets `Layout::aspect_ratio` when `ratio` is finite and positive.
    #[inline]
    fn aspect_ratio(mut self, ratio: f32) -> Self {
        if ratio.is_finite() && ratio > 0.0 {
            self.row_patch_mut().set(Layout::ASPECT_RATIO, Some(ratio));
        }
        self
    }
    /// Sets `Layout::position`.
    #[inline]
    fn position(mut self, mode: PositionMode) -> Self {
        self.row_patch_mut().set(Layout::POSITION, mode);
        self
    }
    /// Sets `Layout::inset_top` from a [`Dimension`].
    #[inline]
    fn inset_top(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::INSET_TOP, dim_to_length(d));
        self
    }
    /// Sets `Layout::inset_right` from a [`Dimension`].
    #[inline]
    fn inset_right(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::INSET_RIGHT, dim_to_length(d));
        self
    }
    /// Sets `Layout::inset_bottom` from a [`Dimension`].
    #[inline]
    fn inset_bottom(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::INSET_BOTTOM, dim_to_length(d));
        self
    }
    /// Sets `Layout::inset_left` from a [`Dimension`].
    #[inline]
    fn inset_left(mut self, d: Dimension) -> Self {
        self.row_patch_mut().set(Layout::INSET_LEFT, dim_to_length(d));
        self
    }
    /// Sets `GridLayout::template_columns` to a pre-interned [`ResourceId`].
    #[inline]
    fn grid_cols_id(mut self, id: ResourceId) -> Self {
        self.row_patch_mut().set_res_id(GridLayout::TEMPLATE_COLUMNS, id);
        self
    }
    /// Sets `GridLayout::template_rows` to a pre-interned [`ResourceId`].
    #[inline]
    fn grid_rows_id(mut self, id: ResourceId) -> Self {
        self.row_patch_mut().set_res_id(GridLayout::TEMPLATE_ROWS, id);
        self
    }
    /// Sets `GridItem::column_start` and `GridItem::column_end`.
    #[inline]
    fn grid_column(mut self, p: GridTrackPlacement) -> Self {
        self.row_patch_mut()
            .set(GridItem::COLUMN_START, p.start)
            .set(GridItem::COLUMN_END, p.end);
        self
    }
    /// Sets `GridItem::row_start` and `GridItem::row_end`.
    #[inline]
    fn grid_row(mut self, p: GridTrackPlacement) -> Self {
        self.row_patch_mut()
            .set(GridItem::ROW_START, p.start)
            .set(GridItem::ROW_END, p.end);
        self
    }
    /// Spans `span` grid columns starting from auto placement.
    #[inline]
    fn grid_column_span(self, span: u16) -> Self { self.grid_column(GridTrackPlacement::span(span)) }
    /// Spans `span` grid rows starting from auto placement.
    #[inline]
    fn grid_row_span(self, span: u16) -> Self { self.grid_row(GridTrackPlacement::span(span)) }
    /// Sets `Layout::direction` (`Ltr` or `Rtl`).
    #[inline]
    fn direction(mut self, dir: LayoutDirection) -> Self {
        let d = match dir {
            LayoutDirection::Ltr => Direction::Ltr,
            LayoutDirection::Rtl => Direction::Rtl,
        };
        self.row_patch_mut().set(Layout::DIRECTION, d);
        self
    }
    /// Sets logical inline-start padding in logical points.
    #[inline]
    fn padding_inline_start(mut self, v: f32) -> Self {
        self.row_patch_mut()
            .set(Layout::PADDING_INLINE_LOGICAL, true)
            .set(Layout::PADDING_LEFT, Length::points(sanitize(v).max(0.0)));
        self
    }
    /// Sets logical inline-end padding in logical points.
    #[inline]
    fn padding_inline_end(mut self, v: f32) -> Self {
        self.row_patch_mut()
            .set(Layout::PADDING_INLINE_LOGICAL, true)
            .set(Layout::PADDING_RIGHT, Length::points(sanitize(v).max(0.0)));
        self
    }
    /// Sets logical inline-start margin in logical points.
    #[inline]
    fn margin_inline_start(mut self, v: f32) -> Self {
        self.row_patch_mut()
            .set(Layout::MARGIN_INLINE_LOGICAL, true)
            .set(Layout::MARGIN_LEFT, Length::points(sanitize(v)));
        self
    }
    /// Sets logical inline-end margin in logical points.
    #[inline]
    fn margin_inline_end(mut self, v: f32) -> Self {
        self.row_patch_mut()
            .set(Layout::MARGIN_INLINE_LOGICAL, true)
            .set(Layout::MARGIN_RIGHT, Length::points(sanitize(v)));
        self
    }
    /// Sets all fields of `Transform` from a [`Transform2D`].
    #[inline]
    fn transform(mut self, tf: Transform2D) -> Self {
        self.row_patch_mut()
            .set(Transform::TRANSLATE_X, tf.translate_x)
            .set(Transform::TRANSLATE_Y, tf.translate_y)
            .set(Transform::SCALE_X, tf.scale_x)
            .set(Transform::SCALE_Y, tf.scale_y)
            .set(Transform::ROTATE_DEG, tf.rotate_deg)
            .set(Transform::ORIGIN_X, tf.origin_x)
            .set(Transform::ORIGIN_Y, tf.origin_y);
        self
    }
    /// Sets `Transform::translate_x` and `Transform::translate_y` in logical points.
    #[inline]
    fn translate(mut self, x: f32, y: f32) -> Self {
        self.row_patch_mut()
            .set(Transform::TRANSLATE_X, sanitize(x))
            .set(Transform::TRANSLATE_Y, sanitize(y));
        self
    }
    /// Sets uniform `Transform::scale_x` and `Transform::scale_y`.
    #[inline]
    fn scale(mut self, s: f32) -> Self {
        let s = if s.is_finite() { s } else { 1.0 };
        self.row_patch_mut()
            .set(Transform::SCALE_X, s)
            .set(Transform::SCALE_Y, s);
        self
    }
    /// Sets `Transform::rotate_deg` in degrees.
    #[inline]
    fn rotate(mut self, deg: f32) -> Self {
        self.row_patch_mut().set(Transform::ROTATE_DEG, sanitize(deg));
        self
    }

    /// Overlays visual and typography patches onto `style`.
    #[inline]
    fn apply_style_to(&self, style: &mut VisualSnapshot) {
        apply_patch_to_visual(self.row_patch(), style);
    }
    /// Overlays core layout patches onto `layout`.
    #[inline]
    fn apply_layout_to(&self, layout: &mut LayoutSnapshot) {
        apply_patch_to_layout(self.row_patch(), layout);
    }
    /// Overlays extended layout patches onto `ext`.
    #[inline]
    fn apply_layout_ext_to(&self, ext: &mut LayoutExt) {
        apply_patch_to_layout_ext(self.row_patch(), ext);
    }
    /// Overlays both layout and visual patches onto `layout` and `style`.
    #[inline]
    fn apply_to(&self, layout: &mut LayoutSnapshot, style: &mut VisualSnapshot) {
        self.apply_layout_to(layout);
        self.apply_style_to(style);
    }
}

impl StylePatchExt for RowPatch {
    #[inline(always)]
    fn row_patch(&self) -> &RowPatch { self }
    #[inline(always)]
    fn row_patch_mut(&mut self) -> &mut RowPatch { self }
}
