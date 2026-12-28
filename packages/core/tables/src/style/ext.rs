//! Ergonomic style & layout builder extension ([`StylePatchExt`]) directly on
//! [`nativeview_store::RowPatch`] (and any wrapper exposing [`StylePatchExt::row_patch_mut`]).
//!
//! Every method writes typed masked word ops directly targeting core `tables::*` rows (`Layout`,
//! `Visual`, `Typography`, `Transform`, `Interaction`, `Scroll`, `GridLayout`, `GridItem`) with
//! zero intermediate patch structs or codecs.

use nativeview_abi::{
    ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify, SemanticColor,
};
use nativeview_store::{GridLine, Length, ResourceId, Rgba, RowPatch, SemanticColorSlot};

use crate::interaction::CursorKind;
use crate::layout_ext::{sanitize, GridTrackPlacement, LayoutDirection, PositionMode};
use crate::style_layers::dim_to_length;
use crate::tables::{
    AlignSelf, BackfaceVisibility, BlendMode, BorderStyle, ColorSchemeHint, ContainerType,
    CornerCurve, CornerRadiusMode, CornerShapeKind, Direction, Display, FlexWrap, FontStyle, GridItem, GridLayout, Interaction,
    Isolation, Layout, ListStylePosition, ListStyleType, Overflow, OverflowAnchor, OverflowWrap,
    OverscrollBehavior, HitOutset, PointerCaptureMode, PointerEvents, Scroll, ScrollSnapAlign,
    ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, Scrollbars, TextAlign, TextDecoration,
    TextDecorationStyle, TextOverflow, TextTransform, TouchAction, Transform, TransformStyle,
    Typography, UserSelect, VerticalAlign, Visibility, Visual, WhiteSpace,
};
use crate::transform::Transform2D;

macro_rules! patch_set {
    ($($(#[$doc:meta])* $name:ident($arg:ident: $ty:ty) => $prop:expr, $val:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, $arg: $ty) -> Self { self.row_patch_mut().set($prop, $val); self }
        )+
    };
}

macro_rules! patch_res {
    ($($(#[$doc:meta])* $name:ident => $prop:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, id: ResourceId) -> Self { self.row_patch_mut().set_res_id($prop, id); self }
        )+
    };
}

macro_rules! patch_semantic_color {
    ($($(#[$doc:meta])* $name:ident => $prop:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
                let slot = match alpha {
                    Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
                    None => SemanticColorSlot::role(role.index() as u8),
                };
                self.row_patch_mut().set_semantic_color($prop, slot);
                self
            }
        )+
    };
}

macro_rules! patch_const {
    ($($(#[$doc:meta])* $name:ident => $prop:expr, $val:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self) -> Self { self.row_patch_mut().set($prop, $val); self }
        )+
    };
}

macro_rules! patch_multi {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => |$p:ident| $body:block;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, $($arg: $ty),*) -> Self { let $p = self.row_patch_mut(); $body; self }
        )+
    };
}

macro_rules! patch_alias {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => $target:ident($($val:expr),*);)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(self, $($arg: $ty),*) -> Self { self.$target($($val),*) }
        )+
    };
}

/// Fluent core-table style & layout builders implemented directly on [`RowPatch`].
pub trait StylePatchExt: Sized {
    /// Borrows the underlying [`RowPatch`].
    fn row_patch(&self) -> &RowPatch;
    /// Mutably borrows the underlying [`RowPatch`].
    fn row_patch_mut(&mut self) -> &mut RowPatch;

    // --- Flexbox, sizing, display, positioning & grid ---

    patch_set! {
        /// Sets `Layout::flex_direction`.
        flex_direction(dir: FlexDirection) => Layout::FLEX_DIRECTION, dir;
        /// Sets `Layout::flex_wrap`.
        flex_wrap(wrap: FlexWrap) => Layout::FLEX_WRAP, wrap;
        /// Sets `Layout::justify_content`.
        justify_content(j: FlexJustify) => Layout::JUSTIFY_CONTENT, j;
        /// Sets `Layout::align_items`.
        align_items(a: FlexAlign) => Layout::ALIGN_ITEMS, a;
        /// Sets `Layout::align_self`.
        align_self(align: AlignSelf) => Layout::ALIGN_SELF, align;
        /// Sets `Layout::flex_grow` (clamped `>= 0.0`).
        flex_grow(v: f32) => Layout::FLEX_GROW, sanitize(v).max(0.0);
        /// Sets `Layout::flex_shrink` (clamped `>= 0.0`).
        flex_shrink(v: f32) => Layout::FLEX_SHRINK, sanitize(v).max(0.0);
        /// Sets `Layout::flex_basis` from a [`Dimension`].
        flex_basis(d: Dimension) => Layout::FLEX_BASIS, dim_to_length(d);
        /// Sets `Layout::column_gap` in logical points.
        column_gap(v: f32) => Layout::COLUMN_GAP, Length::points(sanitize(v).max(0.0));
        /// Sets `Layout::row_gap` in logical points.
        row_gap(v: f32) => Layout::ROW_GAP, Length::points(sanitize(v).max(0.0));
        /// Sets `Layout::width` from a [`Dimension`].
        width(d: Dimension) => Layout::WIDTH, dim_to_length(d);
        /// Sets `Layout::height` from a [`Dimension`].
        height(d: Dimension) => Layout::HEIGHT, dim_to_length(d);
        /// Sets `Layout::min_width` from a [`Dimension`].
        min_width(d: Dimension) => Layout::MIN_WIDTH, dim_to_length(d);
        /// Sets `Layout::max_width` from a [`Dimension`].
        max_width(d: Dimension) => Layout::MAX_WIDTH, dim_to_length(d);
        /// Sets `Layout::min_height` from a [`Dimension`].
        min_height(d: Dimension) => Layout::MIN_HEIGHT, dim_to_length(d);
        /// Sets `Layout::max_height` from a [`Dimension`].
        max_height(d: Dimension) => Layout::MAX_HEIGHT, dim_to_length(d);
        /// Sets top padding in logical points.
        padding_top(v: f32) => Layout::PADDING_TOP, Length::points(sanitize(v).max(0.0));
        /// Sets bottom padding in logical points.
        padding_bottom(v: f32) => Layout::PADDING_BOTTOM, Length::points(sanitize(v).max(0.0));
        /// Sets top margin in logical points.
        margin_top(v: f32) => Layout::MARGIN_TOP, Length::points(sanitize(v));
        /// Sets bottom margin in logical points.
        margin_bottom(v: f32) => Layout::MARGIN_BOTTOM, Length::points(sanitize(v));
        /// Sets `Layout::display`.
        display(display: Display) => Layout::DISPLAY, display;
        /// Sets `Layout::container_type`.
        container_type(ct: ContainerType) => Layout::CONTAINER_TYPE, ct;
        /// Sets `Layout::position`.
        position(mode: PositionMode) => Layout::POSITION, mode;
        /// Sets `Layout::inset_top` from a [`Dimension`].
        inset_top(d: Dimension) => Layout::INSET_TOP, dim_to_length(d);
        /// Sets `Layout::inset_right` from a [`Dimension`].
        inset_right(d: Dimension) => Layout::INSET_RIGHT, dim_to_length(d);
        /// Sets `Layout::inset_bottom` from a [`Dimension`].
        inset_bottom(d: Dimension) => Layout::INSET_BOTTOM, dim_to_length(d);
        /// Sets `Layout::inset_left` from a [`Dimension`].
        inset_left(d: Dimension) => Layout::INSET_LEFT, dim_to_length(d);
        /// Sets `GridItem::column_start`.
        grid_column_start(line: GridLine) => GridItem::COLUMN_START, line;
        /// Sets `GridItem::column_end`.
        grid_column_end(line: GridLine) => GridItem::COLUMN_END, line;
        /// Sets `GridItem::row_start`.
        grid_row_start(line: GridLine) => GridItem::ROW_START, line;
        /// Sets `GridItem::row_end`.
        grid_row_end(line: GridLine) => GridItem::ROW_END, line;

        // --- Visual, scroll, typography, interaction & transform ---

        /// Sets solid `Visual::background` color.
        bg(c: ColorRgba) => Visual::BACKGROUND, Rgba::from(c);
        /// Sets `Visual::border_width` in logical points.
        border_width(w: f32) => Visual::BORDER_WIDTH, sanitize(w).max(0.0);
        /// Sets `Visual::border_color`.
        border_color(c: ColorRgba) => Visual::BORDER_COLOR, Rgba::from(c);
        /// Sets layout-neutral `Visual::outline_width` in logical points.
        outline_width(w: f32) => Visual::OUTLINE_WIDTH, sanitize(w).max(0.0);
        /// Sets layout-neutral `Visual::outline_color`.
        outline_color(c: ColorRgba) => Visual::OUTLINE_COLOR, Rgba::from(c);
        /// Sets layout-neutral `Visual::outline_offset` in logical points.
        outline_offset(offset: f32) => Visual::OUTLINE_OFFSET, sanitize(offset);
        /// Sets uniform `Visual::border_radius` in logical points.
        radius(r: f32) => Visual::BORDER_RADIUS, sanitize(r).max(0.0);
        /// Sets `Visual::corner_curve` (`Circular` vs `Continuous` G2 squircle).
        corner_curve(curve: CornerCurve) => Visual::CORNER_CURVE, { if curve != CornerCurve::Circular { crate::usage::BOX_SHAPE.mark(); } curve };
        /// Sets `Visual::opacity` clamped to `0.0..=1.0`.
        opacity(o: f32) => Visual::OPACITY, sanitize(o).clamp(0.0, 1.0);
        /// Sets `Visual::visibility`.
        visibility(vis: Visibility) => Visual::VISIBILITY, vis;
        /// Sets an explicit `Visual::z_index`.
        z_index(z: i32) => Visual::Z_INDEX, Some(z);
        /// Sets `Visual::isolation`.
        isolation(isolation: Isolation) => Visual::ISOLATION, isolation;
        /// Sets `Visual::mix_blend_mode`.
        mix_blend_mode(mode: BlendMode) => Visual::MIX_BLEND_MODE, mode;
        /// Sets `Visual::overflow_x`.
        overflow_x(ov: Overflow) => Visual::OVERFLOW_X, ov;
        /// Sets `Visual::overflow_y`.
        overflow_y(ov: Overflow) => Visual::OVERFLOW_Y, ov;
        /// Sets `Scroll::fading_edge_length` in logical pixels (`>= 0.0`).
        fading_edge_length(dp: f32) => Scroll::FADING_EDGE_LENGTH, sanitize(dp).max(0.0);
        /// Sets `Scroll::scrollbars`.
        scrollbars(mode: Scrollbars) => Scroll::SCROLLBARS, mode;
        /// Sets `Scroll::overscroll_behavior_x`.
        overscroll_behavior_x(mode: OverscrollBehavior) => Scroll::OVERSCROLL_BEHAVIOR_X, mode;
        /// Sets `Scroll::overscroll_behavior_y`.
        overscroll_behavior_y(mode: OverscrollBehavior) => Scroll::OVERSCROLL_BEHAVIOR_Y, mode;
        /// Sets `Scroll::overflow_anchor`.
        overflow_anchor(mode: OverflowAnchor) => Scroll::OVERFLOW_ANCHOR, mode;
        /// Sets `Scroll::scroll_snap_axis`.
        scroll_snap_axis(axis: ScrollSnapAxis) => Scroll::SCROLL_SNAP_AXIS, axis;
        /// Sets `Scroll::scroll_snap_strictness`.
        scroll_snap_strictness(strictness: ScrollSnapStrictness) => Scroll::SCROLL_SNAP_STRICTNESS, strictness;
        /// Sets `Scroll::scroll_padding_top` in logical pixels (`0..=65535`).
        scroll_padding_top(px: f32) => Scroll::SCROLL_PADDING_TOP, sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16;
        /// Sets `Scroll::scroll_padding_right` in logical pixels (`0..=65535`).
        scroll_padding_right(px: f32) => Scroll::SCROLL_PADDING_RIGHT, sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16;
        /// Sets `Scroll::scroll_padding_bottom` in logical pixels (`0..=65535`).
        scroll_padding_bottom(px: f32) => Scroll::SCROLL_PADDING_BOTTOM, sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16;
        /// Sets `Scroll::scroll_padding_left` in logical pixels (`0..=65535`).
        scroll_padding_left(px: f32) => Scroll::SCROLL_PADDING_LEFT, sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16;
        /// Sets `Layout::scroll_snap_align`.
        scroll_snap_align(align: ScrollSnapAlign) => Layout::SCROLL_SNAP_ALIGN, align;
        /// Sets `Layout::scroll_snap_stop`.
        scroll_snap_stop(stop: ScrollSnapStop) => Layout::SCROLL_SNAP_STOP, stop;
        /// Sets inherited `Typography::color`.
        color(c: ColorRgba) => Typography::COLOR, Rgba::from(c);
        /// Sets `Typography::font_size` in logical points (`>= 1.0`).
        font_size(px: f32) => Typography::FONT_SIZE, sanitize(px).max(1.0);
        /// Sets `Typography::font_weight` clamped to `1..=1000`.
        font_weight(weight: u16) => Typography::FONT_WEIGHT, weight.clamp(1, 1000);
        /// Sets `Typography::font_style`.
        font_style(style: FontStyle) => Typography::FONT_STYLE, style;
        /// Sets `Typography::line_height`.
        line_height(lh: Length) => Typography::LINE_HEIGHT, lh;
        /// Sets CSS `letter-spacing` in logical pixels (px).
        letter_spacing(px: f32) => Typography::LETTER_SPACING, sanitize(px);
        /// Sets `Typography::text_align`.
        text_align(align: TextAlign) => Typography::TEXT_ALIGN, align;
        /// Sets `Typography::white_space`.
        white_space(mode: WhiteSpace) => Typography::WHITE_SPACE, mode;
        /// Sets `Typography::overflow_wrap`.
        overflow_wrap(wrap: OverflowWrap) => Typography::OVERFLOW_WRAP, wrap;
        /// Sets `Typography::text_decoration`.
        text_decoration(decoration: TextDecoration) => Typography::TEXT_DECORATION, decoration;
        /// Sets `Typography::text_decoration_style`.
        text_decoration_style(style: TextDecorationStyle) => Typography::TEXT_DECORATION_STYLE, style;
        /// Sets `Typography::text_transform`.
        text_transform(transform: TextTransform) => Typography::TEXT_TRANSFORM, transform;
        /// Sets `Typography::list_style_type`.
        list_style_type(kind: ListStyleType) => Typography::LIST_STYLE_TYPE, { if kind != ListStyleType::None { crate::usage::LIST_STYLE.mark(); } kind };
        /// Sets `Typography::list_style_position`.
        list_style_position(position: ListStylePosition) => Typography::LIST_STYLE_POSITION, { crate::usage::LIST_STYLE.mark(); position };
        /// Sets `Typography::marker_color`.
        marker_color(color: ColorRgba) => Typography::MARKER_COLOR, { crate::usage::LIST_STYLE.mark(); Some(Rgba::from(color)) };
        /// Sets `Typography::max_lines` (`0` = unlimited).
        max_lines(lines: u16) => Typography::MAX_LINES, core::num::NonZeroU16::new(lines);
        /// Sets `Typography::text_overflow`.
        text_overflow(mode: TextOverflow) => Typography::TEXT_OVERFLOW, mode;
        /// Sets `Typography::user_select`.
        user_select(mode: UserSelect) => Typography::USER_SELECT, mode;
        /// Sets `Visual::border_style` (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        border_style(style: BorderStyle) => Visual::BORDER_STYLE, style;
        /// Sets `Visual::outline_style` (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
        outline_style(style: BorderStyle) => Visual::OUTLINE_STYLE, style;
        /// Sets `Visual::corner_shape` (`Round`, `Squircle`, `Bevel`, `Scoop`, `Notch`, `Square`).
        corner_shape_kind(kind: CornerShapeKind) => Visual::CORNER_SHAPE, { if kind != CornerShapeKind::Round { crate::usage::BOX_SHAPE.mark(); } kind };
        /// Sets `Visual::corners_logical` (`true` => `[SS, SE, EE, ES]` mirror in RTL).
        corners_logical(logical: bool) => Visual::CORNERS_LOGICAL, logical;
        /// Sets `Visual::corner_radius_mode` (`Explicit` vs `Concentric`).
        corner_radius_mode(mode: CornerRadiusMode) => Visual::CORNER_RADIUS_MODE, { if mode != CornerRadiusMode::Explicit { crate::usage::CONCENTRIC_CORNERS.mark(); } mode };
        /// Sets `Typography::vertical_align`.
        vertical_align(align: VerticalAlign) => Typography::VERTICAL_ALIGN, align;
        /// Sets `Interaction::cursor`.
        cursor(cursor: CursorKind) => Interaction::CURSOR, { if cursor != CursorKind::Auto { crate::usage::INTERACTION_CSS.mark(); } cursor };
        /// Sets `Interaction::pointer_events`.
        pointer_events(mode: PointerEvents) => Interaction::POINTER_EVENTS, { crate::usage::INTERACTION_CSS.mark(); Some(mode) };
        /// Sets `Interaction::touch_action`.
        touch_action(action: TouchAction) => Interaction::TOUCH_ACTION, { if action != TouchAction::AUTO { crate::usage::INTERACTION_CSS.mark(); } action };
        /// Sets `Interaction::capture_mode`.
        capture_mode(mode: PointerCaptureMode) => Interaction::CAPTURE_MODE, { if mode != PointerCaptureMode::None { crate::usage::POINTER_EVENTS.mark(); } mode };
        /// Sets `Transform::translate_x` in logical points.
        translate_x(x: f32) => Transform::TRANSLATE_X, sanitize(x);
        /// Sets `Transform::translate_y` in logical points.
        translate_y(y: f32) => Transform::TRANSLATE_Y, sanitize(y);
        /// Sets `Transform::scale_x`.
        scale_x(sx: f32) => Transform::SCALE_X, if sx.is_finite() { sx } else { 1.0 };
        /// Sets `Transform::scale_y`.
        scale_y(sy: f32) => Transform::SCALE_Y, if sy.is_finite() { sy } else { 1.0 };
        /// Sets `Transform::rotate_deg` in degrees.
        rotate(deg: f32) => Transform::ROTATE_DEG, sanitize(deg);
        /// Sets `Transform::rotate_x` in degrees.
        rotate_x(deg: f32) => Transform::ROTATE_X, sanitize(deg);
        /// Sets `Transform::rotate_y` in degrees.
        rotate_y(deg: f32) => Transform::ROTATE_Y, sanitize(deg);
        /// Sets `Transform::translate_z` in logical points.
        translate_z(z: f32) => Transform::TRANSLATE_Z, sanitize(z);
        /// Sets `Transform::perspective` in logical points (`<= 0` disables perspective).
        perspective(d: f32) => Transform::PERSPECTIVE, if d.is_finite() && d > 0.0 { d } else { 0.0 };
        /// Sets `Transform::transform_style` (`Flat` or `Preserve3d`).
        transform_style(style: TransformStyle) => Transform::TRANSFORM_STYLE, style;
        /// Sets `Transform::backface_visibility` (`Visible` or `Hidden`).
        backface_visibility(vis: BackfaceVisibility) => Transform::BACKFACE_VISIBILITY, vis;
        /// Sets `Transform::skew_x` in degrees.
        skew_x(deg: f32) => Transform::SKEW_X, sanitize(deg);
        /// Sets `Transform::skew_y` in degrees.
        skew_y(deg: f32) => Transform::SKEW_Y, sanitize(deg);
    }

    patch_res! {
        /// Sets `GridLayout::template_columns` to a pre-interned [`ResourceId`].
        grid_cols_id => GridLayout::TEMPLATE_COLUMNS;
        /// Sets `GridLayout::template_rows` to a pre-interned [`ResourceId`].
        grid_rows_id => GridLayout::TEMPLATE_ROWS;
        /// Sets `Typography::font_family` to a pre-interned [`nativeview_store::TextRes`] [`ResourceId`].
        font_family_id => Typography::FONT_FAMILY;
        /// Sets `Typography::text_overflow_token` to a pre-interned [`nativeview_store::TextRes`] [`ResourceId`].
        text_overflow_token_id => Typography::TEXT_OVERFLOW_TOKEN;
    }

    /// Sets `Visual::background_fill` to a pre-interned gradient [`ResourceId`].
    #[inline]
    fn background_fill_id(mut self, id: ResourceId) -> Self {
        if !id.is_none() { crate::usage::BACKGROUND_FILL.mark(); }
        self.row_patch_mut().set_res_id(Visual::BACKGROUND_FILL, id);
        self
    }

    /// Sets `Visual::box_borders` to a pre-interned [`crate::BoxBorders`] [`ResourceId`].
    #[inline]
    fn box_borders_id(mut self, id: ResourceId) -> Self {
        if !id.is_none() { crate::usage::BOX_BORDERS.mark(); }
        self.row_patch_mut().set_res_id(Visual::BOX_BORDERS, id);
        self
    }

    /// Sets `Typography::font_variations` to a pre-interned [`crate::FontVariations`] [`ResourceId`].
    #[inline]
    fn font_variations_id(mut self, id: ResourceId) -> Self {
        if !id.is_none() { crate::usage::FONT_SETTINGS.mark(); }
        self.row_patch_mut().set_res_id(Typography::FONT_VARIATIONS, id);
        self
    }

    /// Sets `Typography::list_marker` to a pre-interned [`nativeview_store::TextRes`] [`ResourceId`].
    #[inline]
    fn list_marker_id(mut self, id: ResourceId) -> Self {
        crate::usage::LIST_STYLE.mark();
        self.row_patch_mut().set_res_id(Typography::LIST_MARKER, id);
        self
    }

    patch_semantic_color! {
        /// Binds `Visual::background` to a live [`SemanticColor`] role (`WordOpKind::SemanticColor`).
        bind_bg_semantic => Visual::BACKGROUND;
        /// Binds inherited `Typography::color` to a live [`SemanticColor`] role (`WordOpKind::SemanticColor`).
        bind_color_semantic => Typography::COLOR;
        /// Binds `Visual::border_color` to a live [`SemanticColor`] role (`WordOpKind::SemanticColor`).
        bind_border_color_semantic => Visual::BORDER_COLOR;
        /// Binds `Visual::outline_color` to a live [`SemanticColor`] role (`WordOpKind::SemanticColor`).
        bind_outline_color_semantic => Visual::OUTLINE_COLOR;
    }

    patch_alias! {
        /// Sets `Layout::flex_direction` to [`FlexDirection::Row`].
        flex_row() => flex_direction(FlexDirection::Row);
        /// Sets `Layout::flex_direction` to [`FlexDirection::Column`].
        flex_col() => flex_direction(FlexDirection::Column);
        /// Sets `Layout::flex_direction` to [`FlexDirection::RowReverse`].
        flex_row_reverse() => flex_direction(FlexDirection::RowReverse);
        /// Sets `Layout::flex_direction` to [`FlexDirection::ColumnReverse`].
        flex_col_reverse() => flex_direction(FlexDirection::ColumnReverse);
        /// Shorthand for [`Self::justify_content`].
        justify(j: FlexJustify) => justify_content(j);
        /// Shorthand for [`Self::align_items`].
        align(a: FlexAlign) => align_items(a);
        /// Shorthand for `flex(1.0)` (`flex-grow: 1; flex-shrink: 1; flex-basis: 0%`).
        flex_1() => flex(1.0);
        /// Sets `Layout::flex_basis` in logical points (`px`).
        flex_basis_px(v: f32) => flex_basis(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::flex_basis` as a percentage (`0.0..=100.0`).
        flex_basis_pct(v: f32) => flex_basis(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets `Layout::width` in logical points (`px`).
        width_px(v: f32) => width(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::width` as a percentage (`0.0..=100.0`).
        width_pct(v: f32) => width(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets `Layout::width` to `auto`.
        width_auto() => width(Dimension::Auto);
        /// Sets `Layout::height` in logical points (`px`).
        height_px(v: f32) => height(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::height` as a percentage (`0.0..=100.0`).
        height_pct(v: f32) => height(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets `Layout::height` to `auto`.
        height_auto() => height(Dimension::Auto);
        /// Sets `Layout::min_width` in logical points (`px`).
        min_width_px(v: f32) => min_width(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::min_width` as a percentage (`0.0..=100.0`).
        min_width_pct(v: f32) => min_width(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets `Layout::max_width` in logical points (`px`).
        max_width_px(v: f32) => max_width(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::max_width` as a percentage (`0.0..=100.0`).
        max_width_pct(v: f32) => max_width(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets `Layout::min_height` in logical points (`px`).
        min_height_px(v: f32) => min_height(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::min_height` as a percentage (`0.0..=100.0`).
        min_height_pct(v: f32) => min_height(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets `Layout::max_height` in logical points (`px`).
        max_height_px(v: f32) => max_height(Dimension::Points(sanitize(v).max(0.0)));
        /// Sets `Layout::max_height` as a percentage (`0.0..=100.0`).
        max_height_pct(v: f32) => max_height(Dimension::Percent(sanitize(v).clamp(0.0, 100.0)));
        /// Sets uniform padding on all four edges in logical points.
        padding(v: f32) => padding_insets(EdgeInsets::all(sanitize(v).max(0.0)));
        /// Sets symmetric horizontal (`h`) and vertical (`v`) padding in logical points.
        padding_xy(h: f32, v: f32) => padding_insets(EdgeInsets::symmetric(sanitize(v).max(0.0), sanitize(h).max(0.0)));
        /// Sets uniform margin on all four edges in logical points.
        margin(v: f32) => margin_insets(EdgeInsets::all(sanitize(v)));
        /// Sets symmetric horizontal (`h`) and vertical (`v`) margin in logical points.
        margin_xy(h: f32, v: f32) => margin_insets(EdgeInsets::symmetric(sanitize(v), sanitize(h)));
        /// Sets `Layout::display` to [`Display::Grid`].
        display_grid() => display(Display::Grid);
        /// Sets `Layout::container_type` to [`ContainerType::InlineSize`].
        container_inline_size() => container_type(ContainerType::InlineSize);
        /// Sets `Layout::container_type` to [`ContainerType::Size`].
        container_size() => container_type(ContainerType::Size);
        /// Sets `Layout::position` to [`PositionMode::Static`].
        position_static() => position(PositionMode::Static);
        /// Sets `Layout::position` to [`PositionMode::Relative`].
        position_relative() => position(PositionMode::Relative);
        /// Sets `Layout::position` to [`PositionMode::Absolute`].
        position_absolute() => position(PositionMode::Absolute);
        /// Sets `Layout::position` to [`PositionMode::Sticky`].
        position_sticky() => position(PositionMode::Sticky);
        /// Sets `Layout::position` to [`PositionMode::Fixed`].
        position_fixed() => position(PositionMode::Fixed);
        /// Sets `Layout::inset_top` in logical points (`px`).
        inset_top_px(v: f32) => inset_top(Dimension::Points(sanitize(v)));
        /// Sets `Layout::inset_right` in logical points (`px`).
        inset_right_px(v: f32) => inset_right(Dimension::Points(sanitize(v)));
        /// Sets `Layout::inset_bottom` in logical points (`px`).
        inset_bottom_px(v: f32) => inset_bottom(Dimension::Points(sanitize(v)));
        /// Sets `Layout::inset_left` in logical points (`px`).
        inset_left_px(v: f32) => inset_left(Dimension::Points(sanitize(v)));
        /// Shorthand for `direction(LayoutDirection::Rtl)`.
        rtl() => direction(LayoutDirection::Rtl);
        /// Shorthand for `direction(LayoutDirection::Ltr)`.
        ltr() => direction(LayoutDirection::Ltr);
        /// Spans `span` grid columns starting from auto placement.
        grid_column_span(span: u16) => grid_column(GridTrackPlacement::span(span));
        /// Spans `span` grid rows starting from auto placement.
        grid_row_span(span: u16) => grid_row(GridTrackPlacement::span(span));
        /// Alias for [`Self::bg`].
        background(c: ColorRgba) => bg(c);
        /// Alias for [`Self::color`].
        text_color(c: ColorRgba) => color(c);
        /// Alias for [`Self::radius`].
        border_radius(r: f32) => radius(r);
        /// Alias for [`Self::corner_curve`] (`border-curve: continuous`).
        border_curve(curve: CornerCurve) => corner_curve(curve);
        /// Shorthand for [`Self::corner_curve`] with [`CornerCurve::Continuous`].
        squircle() => corner_curve(CornerCurve::Continuous);
        /// Sets both `Visual::overflow_x` and `Visual::overflow_y` to [`Overflow::Clip`].
        overflow_clip() => overflow(Overflow::Clip);
        /// Shorthand for [`Self::font_style`] with [`FontStyle::Italic`].
        italic() => font_style(FontStyle::Italic);
        /// Sets `Typography::line_height` in logical points.
        line_height_px(px: f32) => line_height(Length::points(sanitize(px).max(0.0)));
        /// Sets unitless `Typography::line_height` multiplier (e.g. `1.5`).
        line_height_ratio(ratio: f32) => line_height(Length::percent(sanitize(ratio * 100.0).max(0.0)));
        /// Shorthand for `pointer_events(PointerEvents::None)`.
        pointer_events_none() => pointer_events(PointerEvents::None);
        /// Shorthand for `capture_mode(PointerCaptureMode::OnPrimaryDown)`.
        capture_on_primary_down() => capture_mode(PointerCaptureMode::OnPrimaryDown);
        /// Sets uniform `Transform::scale_x` and `Transform::scale_y`.
        scale(s: f32) => scale_xy(s, s);
        /// Sets `Typography::text_decoration_style` to [`TextDecorationStyle::Solid`].
        decoration_solid() => text_decoration_style(TextDecorationStyle::Solid);
        /// Sets `Typography::text_decoration_style` to [`TextDecorationStyle::Double`].
        decoration_double() => text_decoration_style(TextDecorationStyle::Double);
        /// Sets `Typography::text_decoration_style` to [`TextDecorationStyle::Dotted`].
        decoration_dotted() => text_decoration_style(TextDecorationStyle::Dotted);
        /// Sets `Typography::text_decoration_style` to [`TextDecorationStyle::Dashed`].
        decoration_dashed() => text_decoration_style(TextDecorationStyle::Dashed);
        /// Sets `Typography::text_decoration_style` to [`TextDecorationStyle::Wavy`].
        decoration_wavy() => text_decoration_style(TextDecorationStyle::Wavy);
    }

    // --- Multi-property & conditional builders ---

    /// CSS `flex: <grow>` shorthand (`flex-grow: grow; flex-shrink: 1; flex-basis: 0%`).
    #[inline]
    fn flex(self, grow: f32) -> Self { self.flex_grow(grow).flex_shrink(1.0).flex_basis_pct(0.0) }
    /// Grows the pointer hit area by `px` logical px on every side ([`HitOutset::all`]).
    #[inline]
    fn hit_outset(self, px: f32) -> Self { self.hit_outset_edges(HitOutset::all(px)) }
    /// Sets `Visual::clip_path` to a pre-interned [`crate::BoxShapeRes`] [`ResourceId`].
    #[inline]
    fn clip_path_id(mut self, id: ResourceId) -> Self {
        if !id.is_none() { crate::usage::BOX_SHAPE.mark(); }
        self.row_patch_mut().set_res_id(Visual::CLIP_PATH, id);
        self
    }
    /// Sets `Visual::border_shape` to a pre-interned [`crate::BoxShapeRes`] [`ResourceId`].
    #[inline]
    fn border_shape_id(mut self, id: ResourceId) -> Self {
        if !id.is_none() { crate::usage::BOX_SHAPE.mark(); }
        self.row_patch_mut().set_res_id(Visual::BORDER_SHAPE, id);
        self
    }
    /// Sets `Visual::color_scheme` (`Auto`, `Light`, or `Dark`) for native controls & scrollbars.
    #[inline]
    fn color_scheme(mut self, scheme: impl Into<ColorSchemeHint>) -> Self {
        let hint = scheme.into();
        if hint != ColorSchemeHint::Auto {
            crate::usage::COLOR_SCHEME.mark();
        }
        self.row_patch_mut().set(Visual::COLOR_SCHEME, hint);
        self
    }

    patch_multi! {
        /// Sets both `Layout::row_gap` and `Layout::column_gap` in logical points.
        gap(v: f32) => |p| { let l = Length::points(sanitize(v).max(0.0)); p.set(Layout::ROW_GAP, l).set(Layout::COLUMN_GAP, l); };
        /// Sets `Layout::aspect_ratio` when `ratio` is finite and positive.
        aspect_ratio(ratio: f32) => |p| { if ratio.is_finite() && ratio > 0.0 { p.set(Layout::ASPECT_RATIO, Some(ratio)); } };
        /// Sets physical left and right padding in logical points.
        padding_x(v: f32) => |p| { let l = Length::points(sanitize(v).max(0.0)); p.set(Layout::PADDING_LEFT, l).set(Layout::PADDING_RIGHT, l).set(Layout::PADDING_INLINE_LOGICAL, false); };
        /// Sets top and bottom padding in logical points.
        padding_y(v: f32) => |p| { let l = Length::points(sanitize(v).max(0.0)); p.set(Layout::PADDING_TOP, l).set(Layout::PADDING_BOTTOM, l); };
        /// Sets physical right padding in logical points.
        padding_right(v: f32) => |p| { p.set(Layout::PADDING_RIGHT, Length::points(sanitize(v).max(0.0))).set(Layout::PADDING_INLINE_LOGICAL, false); };
        /// Sets physical left padding in logical points.
        padding_left(v: f32) => |p| { p.set(Layout::PADDING_LEFT, Length::points(sanitize(v).max(0.0))).set(Layout::PADDING_INLINE_LOGICAL, false); };
        /// Grows the pointer hit area per physical side without changing layout ([`HitOutset`]).
        hit_outset_edges(o: HitOutset) => |p| { if !o.is_zero() { crate::usage::INTERACTION_CSS.mark(); } p.set(Interaction::HIT_OUTSET_TOP, o.top).set(Interaction::HIT_OUTSET_RIGHT, o.right).set(Interaction::HIT_OUTSET_BOTTOM, o.bottom).set(Interaction::HIT_OUTSET_LEFT, o.left); };
        /// Grows the pointer hit area by `px` on the left and right sides only.
        hit_outset_x(px: f32) => |p| { let v = HitOutset::clamp_px(px); if v > 0 { crate::usage::INTERACTION_CSS.mark(); } p.set(Interaction::HIT_OUTSET_LEFT, v).set(Interaction::HIT_OUTSET_RIGHT, v); };
        /// Grows the pointer hit area by `px` on the top and bottom sides only.
        hit_outset_y(px: f32) => |p| { let v = HitOutset::clamp_px(px); if v > 0 { crate::usage::INTERACTION_CSS.mark(); } p.set(Interaction::HIT_OUTSET_TOP, v).set(Interaction::HIT_OUTSET_BOTTOM, v); };
        /// Sets physical top/right/bottom/left padding from [`EdgeInsets`].
        padding_insets(i: EdgeInsets) => |p| { p.set(Layout::PADDING_TOP, Length::points(sanitize(i.top).max(0.0))).set(Layout::PADDING_RIGHT, Length::points(sanitize(i.right).max(0.0))).set(Layout::PADDING_BOTTOM, Length::points(sanitize(i.bottom).max(0.0))).set(Layout::PADDING_LEFT, Length::points(sanitize(i.left).max(0.0))).set(Layout::PADDING_INLINE_LOGICAL, false); };
        /// Sets logical inline-start padding in logical points.
        padding_inline_start(v: f32) => |p| { p.set(Layout::PADDING_INLINE_LOGICAL, true).set(Layout::PADDING_LEFT, Length::points(sanitize(v).max(0.0))); };
        /// Sets logical inline-end padding in logical points.
        padding_inline_end(v: f32) => |p| { p.set(Layout::PADDING_INLINE_LOGICAL, true).set(Layout::PADDING_RIGHT, Length::points(sanitize(v).max(0.0))); };
        /// Sets physical left and right margin in logical points.
        margin_x(v: f32) => |p| { let l = Length::points(sanitize(v)); p.set(Layout::MARGIN_LEFT, l).set(Layout::MARGIN_RIGHT, l).set(Layout::MARGIN_INLINE_LOGICAL, false); };
        /// Sets top and bottom margin in logical points.
        margin_y(v: f32) => |p| { let l = Length::points(sanitize(v)); p.set(Layout::MARGIN_TOP, l).set(Layout::MARGIN_BOTTOM, l); };
        /// Sets physical right margin in logical points.
        margin_right(v: f32) => |p| { p.set(Layout::MARGIN_RIGHT, Length::points(sanitize(v))).set(Layout::MARGIN_INLINE_LOGICAL, false); };
        /// Sets physical left margin in logical points.
        margin_left(v: f32) => |p| { p.set(Layout::MARGIN_LEFT, Length::points(sanitize(v))).set(Layout::MARGIN_INLINE_LOGICAL, false); };
        /// Sets physical top/right/bottom/left margin from [`EdgeInsets`].
        margin_insets(i: EdgeInsets) => |p| { p.set(Layout::MARGIN_TOP, Length::points(sanitize(i.top))).set(Layout::MARGIN_RIGHT, Length::points(sanitize(i.right))).set(Layout::MARGIN_BOTTOM, Length::points(sanitize(i.bottom))).set(Layout::MARGIN_LEFT, Length::points(sanitize(i.left))).set(Layout::MARGIN_INLINE_LOGICAL, false); };
        /// Sets logical inline-start margin in logical points.
        margin_inline_start(v: f32) => |p| { p.set(Layout::MARGIN_INLINE_LOGICAL, true).set(Layout::MARGIN_LEFT, Length::points(sanitize(v))); };
        /// Sets logical inline-end margin in logical points.
        margin_inline_end(v: f32) => |p| { p.set(Layout::MARGIN_INLINE_LOGICAL, true).set(Layout::MARGIN_RIGHT, Length::points(sanitize(v))); };
        /// Sets `Layout::direction` (`Ltr` or `Rtl`).
        direction(dir: LayoutDirection) => |p| { p.set(Layout::DIRECTION, match dir { LayoutDirection::Ltr => Direction::Ltr, LayoutDirection::Rtl => Direction::Rtl }); };
        /// Sets `GridItem::column_start` and `GridItem::column_end`.
        grid_column(g: GridTrackPlacement) => |p| { p.set(GridItem::COLUMN_START, g.start).set(GridItem::COLUMN_END, g.end); };
        /// Sets `GridItem::row_start` and `GridItem::row_end`.
        grid_row(g: GridTrackPlacement) => |p| { p.set(GridItem::ROW_START, g.start).set(GridItem::ROW_END, g.end); };
        /// Sets both `Visual::border_width` and `Visual::border_color`.
        border(w: f32, c: ColorRgba) => |p| { p.set(Visual::BORDER_WIDTH, sanitize(w).max(0.0)).set(Visual::BORDER_COLOR, Rgba::from(c)); };
        /// Sets both layout-neutral `Visual::outline_width` and `Visual::outline_color`.
        outline(w: f32, c: ColorRgba) => |p| { p.set(Visual::OUTLINE_WIDTH, sanitize(w).max(0.0)).set(Visual::OUTLINE_COLOR, Rgba::from(c)); };
        /// Sets both `Visual::overflow_x` and `Visual::overflow_y`.
        overflow(ov: Overflow) => |p| { p.set(Visual::OVERFLOW_X, ov).set(Visual::OVERFLOW_Y, ov); };
        /// Sets `Scroll::overscroll_behavior_x` and `Scroll::overscroll_behavior_y`.
        overscroll_behavior(m: OverscrollBehavior) => |p| { p.set(Scroll::OVERSCROLL_BEHAVIOR_X, m).set(Scroll::OVERSCROLL_BEHAVIOR_Y, m); };
        /// Sets uniform scroll padding on all four edges (`scroll-padding`).
        scroll_padding(px: f32) => |p| { let v = sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16; p.set(Scroll::SCROLL_PADDING_TOP, v).set(Scroll::SCROLL_PADDING_RIGHT, v).set(Scroll::SCROLL_PADDING_BOTTOM, v).set(Scroll::SCROLL_PADDING_LEFT, v); };
        /// Sets horizontal scroll padding (`scroll-padding-left` and `scroll-padding-right`).
        scroll_padding_x(px: f32) => |p| { let v = sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16; p.set(Scroll::SCROLL_PADDING_LEFT, v).set(Scroll::SCROLL_PADDING_RIGHT, v); };
        /// Sets vertical scroll padding (`scroll-padding-top` and `scroll-padding-bottom`).
        scroll_padding_y(px: f32) => |p| { let v = sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16; p.set(Scroll::SCROLL_PADDING_TOP, v).set(Scroll::SCROLL_PADDING_BOTTOM, v); };
        /// Sets all fields of `Transform` from a [`Transform2D`].
        transform(tf: Transform2D) => |p| { crate::transform::write_transform_to_patch(p, tf); };
        /// Sets `Transform::perspective_origin_x` and `Transform::perspective_origin_y` (default `0.5`).
        perspective_origin(ox: f32, oy: f32) => |p| { p.set(Transform::PERSPECTIVE_ORIGIN_X, if ox.is_finite() { ox.clamp(0.0, 1.0) } else { 0.5 }).set(Transform::PERSPECTIVE_ORIGIN_Y, if oy.is_finite() { oy.clamp(0.0, 1.0) } else { 0.5 }); };
        /// Sets `Transform::translate_x` and `Transform::translate_y` in logical points.
        translate(x: f32, y: f32) => |p| { p.set(Transform::TRANSLATE_X, sanitize(x)).set(Transform::TRANSLATE_Y, sanitize(y)); };
        /// Sets `Transform::scale_x` and `Transform::scale_y`.
        scale_xy(sx: f32, sy: f32) => |p| { p.set(Transform::SCALE_X, if sx.is_finite() { sx } else { 1.0 }).set(Transform::SCALE_Y, if sy.is_finite() { sy } else { 1.0 }); };
        /// Sets `Transform::skew_x` and `Transform::skew_y` in degrees.
        skew(kx: f32, ky: f32) => |p| { p.set(Transform::SKEW_X, sanitize(kx)).set(Transform::SKEW_Y, sanitize(ky)); };
        /// Sets `Transform::origin_x` and `Transform::origin_y` (default `0.5`).
        transform_origin(ox: f32, oy: f32) => |p| { p.set(Transform::ORIGIN_X, if ox.is_finite() { ox.clamp(0.0, 1.0) } else { 0.5 }).set(Transform::ORIGIN_Y, if oy.is_finite() { oy.clamp(0.0, 1.0) } else { 0.5 }); };
    }

    patch_const! {
        /// Clears `Visual::z_index` back to CSS `auto`.
        z_index_auto => Visual::Z_INDEX, None;
        /// Marks this node as a `group` ancestor (`Interaction::is_group = true`).
        group => Interaction::IS_GROUP, true;
        /// Enables `transform-style: preserve-3d`.
        preserve_3d => Transform::TRANSFORM_STYLE, TransformStyle::Preserve3d;
        /// Sets `transform-style: flat`.
        flat_3d => Transform::TRANSFORM_STYLE, TransformStyle::Flat;
        /// Sets `backface-visibility: hidden`.
        backface_hidden => Transform::BACKFACE_VISIBILITY, BackfaceVisibility::Hidden;
        /// Sets `backface-visibility: visible`.
        backface_visible => Transform::BACKFACE_VISIBILITY, BackfaceVisibility::Visible;
    }
    patch_alias! {
        /// Hides scrollbars visually while keeping scrolling functional (`Scrollbars::Never`).
        scrollbar_none() => scrollbars(Scrollbars::Never);
        /// Uses platform-default automatic scrollbars (`Scrollbars::Auto`).
        scrollbar_auto() => scrollbars(Scrollbars::Auto);
        /// Always reserves or displays scrollbars (`Scrollbars::Always`).
        scrollbar_always() => scrollbars(Scrollbars::Always);
        /// Disables scroll snapping (`scroll-snap-type: none`).
        scroll_snap_none() => scroll_snap_axis(ScrollSnapAxis::None);
        /// Enables horizontal scroll snapping (`scroll-snap-type: x ...`).
        scroll_snap_x() => scroll_snap_axis(ScrollSnapAxis::X);
        /// Enables vertical scroll snapping (`scroll-snap-type: y ...`).
        scroll_snap_y() => scroll_snap_axis(ScrollSnapAxis::Y);
        /// Enables dual-axis scroll snapping (`scroll-snap-type: both ...`).
        scroll_snap_both() => scroll_snap_axis(ScrollSnapAxis::Both);
        /// Sets scroll-snap strictness to `Mandatory`.
        scroll_snap_mandatory() => scroll_snap_strictness(ScrollSnapStrictness::Mandatory);
        /// Sets scroll-snap strictness to `Proximity`.
        scroll_snap_proximity() => scroll_snap_strictness(ScrollSnapStrictness::Proximity);
        /// Sets child `scroll-snap-align: start`.
        snap_start() => scroll_snap_align(ScrollSnapAlign::Start);
        /// Sets child `scroll-snap-align: center`.
        snap_center() => scroll_snap_align(ScrollSnapAlign::Center);
        /// Sets child `scroll-snap-align: end`.
        snap_end() => scroll_snap_align(ScrollSnapAlign::End);
        /// Sets child `scroll-snap-align: none`.
        snap_align_none() => scroll_snap_align(ScrollSnapAlign::None);
        /// Sets child `scroll-snap-stop: always`.
        snap_always() => scroll_snap_stop(ScrollSnapStop::Always);
        /// Sets child `scroll-snap-stop: normal`.
        snap_normal() => scroll_snap_stop(ScrollSnapStop::Normal);
    }
}

impl StylePatchExt for RowPatch {
    #[inline(always)]
    fn row_patch(&self) -> &RowPatch { self }
    #[inline(always)]
    fn row_patch_mut(&mut self) -> &mut RowPatch { self }
}
