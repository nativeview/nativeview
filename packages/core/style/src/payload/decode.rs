//! Cold-path decoder converting a flat [`RowPatchView`] (from [`super::ConstPackedStyle`]) back
//! into an owned [`TypedStyle`] for [`crate::StyleSpec::resolve`], [`crate::StyleSpec::merge`],
//! and mixed reactive transitions.

use nativeview_abi::table::MAX_TABLE_WORDS;
use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_store::{
    prop_written, ContainerUnit, Length, NvTable, RowPatchView, ViewportUnit, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    AlignItems, CornerShapeKind, Direction, GridItem, GridLayout, HitOutset, Interaction, JustifyContent, Layout,
    Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::mask::S_CORNERS_LOGICAL;
use crate::TypedStyle;

pub(super) fn decode_patch_to_typed_style(
    view: RowPatchView<'_>,
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
) -> TypedStyle {
    let mut out = TypedStyle::new();
    if view.is_empty() {
        return out;
    }
    decode_layout_table(view, &mut out);
    decode_visual_table(view, palette, &mut out);
    decode_typography_table(view, palette, &mut out);
    decode_interaction_table(view, &mut out);
    decode_transform_table(view, &mut out);
    decode_grid_tables(view, &mut out);
    out
}

fn length_to_dim(len: Length) -> Dimension {
    if len.is_auto() {
        Dimension::Auto
    } else if len.is_points() {
        Dimension::Points(len.value())
    } else if len.is_percent() {
        Dimension::Percent(len.value())
    } else if let Some(unit) = len.container_unit() {
        let v = len.value();
        match unit {
            ContainerUnit::Cqw => Dimension::Cqw(v),
            ContainerUnit::Cqh => Dimension::Cqh(v),
            ContainerUnit::Cqi => Dimension::Cqi(v),
            ContainerUnit::Cqb => Dimension::Cqb(v),
        }
    } else if let Some(unit) = len.viewport_unit() {
        let v = len.value();
        match unit {
            ViewportUnit::Vw => Dimension::Vw(v),
            ViewportUnit::Vh => Dimension::Vh(v),
            ViewportUnit::Dvh => Dimension::Dvh(v),
            ViewportUnit::Svh => Dimension::Svh(v),
            ViewportUnit::Lvh => Dimension::Lvh(v),
            ViewportUnit::Vmin => Dimension::Vmin(v),
            ViewportUnit::Vmax => Dimension::Vmax(v),
        }
    } else if len.is_min_content() {
        Dimension::MinContent
    } else if len.is_max_content() {
        Dimension::MaxContent
    } else if let Some(limit) = len.fit_content_limit() {
        Dimension::FitContent(limit)
    } else if let Some(slot) = len.calc_slot() {
        Dimension::Calc(slot)
    } else {
        Dimension::Auto
    }
}

fn decode_table_row<T: NvTable>(
    view: RowPatchView<'_>,
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
) -> Option<([u32; MAX_TABLE_WORDS], [u32; MAX_TABLE_WORDS])> {
    if !view.has_table::<T>() {
        return None;
    }
    let mut row = [0u32; MAX_TABLE_WORDS];
    let mut masks = [0u32; MAX_TABLE_WORDS];
    let n = T::DESC.words();
    row[..n].copy_from_slice(T::DESC.defaults);
    view.apply_table_with_mask_and_palette::<T>(palette, &mut row[..n], &mut masks[..n]);
    Some((row, masks))
}

fn decode_layout_table(view: RowPatchView<'_>, out: &mut TypedStyle) {
    let Some((row, masks)) = decode_table_row::<Layout>(view, None) else {
        return;
    };
    let n = Layout::DESC.words();
    let r = &row[..n];
    let m = &masks[..n];
    if prop_written(m, Layout::WIDTH) {
        *out = core::mem::take(out).width(length_to_dim(Layout::WIDTH.get(r)));
    }
    if prop_written(m, Layout::HEIGHT) {
        *out = core::mem::take(out).height(length_to_dim(Layout::HEIGHT.get(r)));
    }
    if prop_written(m, Layout::MIN_WIDTH) {
        *out = core::mem::take(out).min_width(length_to_dim(Layout::MIN_WIDTH.get(r)));
    }
    if prop_written(m, Layout::MIN_HEIGHT) {
        *out = core::mem::take(out).min_height(length_to_dim(Layout::MIN_HEIGHT.get(r)));
    }
    if prop_written(m, Layout::MAX_WIDTH) {
        *out = core::mem::take(out).max_width(length_to_dim(Layout::MAX_WIDTH.get(r)));
    }
    if prop_written(m, Layout::MAX_HEIGHT) {
        *out = core::mem::take(out).max_height(length_to_dim(Layout::MAX_HEIGHT.get(r)));
    }
    if prop_written(m, Layout::FLEX_DIRECTION) {
        *out = core::mem::take(out).flex_direction(Layout::FLEX_DIRECTION.get(r));
    }
    if prop_written(m, Layout::JUSTIFY_CONTENT) {
        let jc = match Layout::JUSTIFY_CONTENT.get(r) {
            JustifyContent::FlexStart => FlexJustify::FlexStart,
            JustifyContent::Center => FlexJustify::Center,
            JustifyContent::FlexEnd => FlexJustify::FlexEnd,
            JustifyContent::SpaceBetween => FlexJustify::SpaceBetween,
            JustifyContent::SpaceAround => FlexJustify::SpaceAround,
            JustifyContent::SpaceEvenly => FlexJustify::SpaceEvenly,
        };
        *out = core::mem::take(out).justify_content(jc);
    }
    if prop_written(m, Layout::ALIGN_ITEMS) {
        let ai = match Layout::ALIGN_ITEMS.get(r) {
            AlignItems::Stretch => FlexAlign::Stretch,
            AlignItems::FlexStart => FlexAlign::FlexStart,
            AlignItems::Center => FlexAlign::Center,
            AlignItems::FlexEnd => FlexAlign::FlexEnd,
            AlignItems::Baseline => FlexAlign::Baseline,
        };
        *out = core::mem::take(out).align_items(ai);
    }
    if prop_written(m, Layout::ALIGN_SELF) {
        *out = core::mem::take(out).align_self(Layout::ALIGN_SELF.get(r));
    }
    if prop_written(m, Layout::FLEX_GROW) {
        *out = core::mem::take(out).flex_grow(Layout::FLEX_GROW.get(r));
    }
    if prop_written(m, Layout::FLEX_SHRINK) {
        *out = core::mem::take(out).flex_shrink(Layout::FLEX_SHRINK.get(r));
    }
    if prop_written(m, Layout::FLEX_WRAP) {
        *out = core::mem::take(out).flex_wrap(Layout::FLEX_WRAP.get(r));
    }
    let has_rg = prop_written(m, Layout::ROW_GAP);
    let has_cg = prop_written(m, Layout::COLUMN_GAP);
    if has_rg && has_cg {
        let rg = Layout::ROW_GAP.get(r).value();
        let cg = Layout::COLUMN_GAP.get(r).value();
        if (rg - cg).abs() <= f32::EPSILON {
            *out = core::mem::take(out).gap(rg);
        } else {
            *out = core::mem::take(out).row_gap(rg).column_gap(cg);
        }
    } else if has_rg {
        *out = core::mem::take(out).row_gap(Layout::ROW_GAP.get(r).value());
    } else if has_cg {
        *out = core::mem::take(out).column_gap(Layout::COLUMN_GAP.get(r).value());
    }
    let pad_logical =
        prop_written(m, Layout::PADDING_INLINE_LOGICAL) && Layout::PADDING_INLINE_LOGICAL.get(r);
    if prop_written(m, Layout::PADDING_TOP) {
        *out = core::mem::take(out).padding_top(Layout::PADDING_TOP.get(r).value());
    }
    if prop_written(m, Layout::PADDING_BOTTOM) {
        *out = core::mem::take(out).padding_bottom(Layout::PADDING_BOTTOM.get(r).value());
    }
    if prop_written(m, Layout::PADDING_LEFT) {
        let v = Layout::PADDING_LEFT.get(r).value();
        *out = if pad_logical {
            core::mem::take(out).padding_inline_start(v)
        } else {
            core::mem::take(out).padding_left(v)
        };
    }
    if prop_written(m, Layout::PADDING_RIGHT) {
        let v = Layout::PADDING_RIGHT.get(r).value();
        *out = if pad_logical {
            core::mem::take(out).padding_inline_end(v)
        } else {
            core::mem::take(out).padding_right(v)
        };
    }
    let mar_logical =
        prop_written(m, Layout::MARGIN_INLINE_LOGICAL) && Layout::MARGIN_INLINE_LOGICAL.get(r);
    if prop_written(m, Layout::MARGIN_TOP) {
        *out = core::mem::take(out).margin_top(Layout::MARGIN_TOP.get(r).value());
    }
    if prop_written(m, Layout::MARGIN_BOTTOM) {
        *out = core::mem::take(out).margin_bottom(Layout::MARGIN_BOTTOM.get(r).value());
    }
    if prop_written(m, Layout::MARGIN_LEFT) {
        let v = Layout::MARGIN_LEFT.get(r).value();
        *out = if mar_logical {
            core::mem::take(out).margin_inline_start(v)
        } else {
            core::mem::take(out).margin_left(v)
        };
    }
    if prop_written(m, Layout::MARGIN_RIGHT) {
        let v = Layout::MARGIN_RIGHT.get(r).value();
        *out = if mar_logical {
            core::mem::take(out).margin_inline_end(v)
        } else {
            core::mem::take(out).margin_right(v)
        };
    }
    if prop_written(m, Layout::DISPLAY) {
        *out = core::mem::take(out).display(Layout::DISPLAY.get(r));
    }
    if prop_written(m, Layout::POSITION) {
        *out = core::mem::take(out).position(Layout::POSITION.get(r));
    }
    if prop_written(m, Layout::FLEX_BASIS) {
        *out = core::mem::take(out).flex_basis(length_to_dim(Layout::FLEX_BASIS.get(r)));
    }
    if prop_written(m, Layout::INSET_TOP) {
        *out = core::mem::take(out).inset_top(length_to_dim(Layout::INSET_TOP.get(r)));
    }
    if prop_written(m, Layout::INSET_RIGHT) {
        *out = core::mem::take(out).inset_right(length_to_dim(Layout::INSET_RIGHT.get(r)));
    }
    if prop_written(m, Layout::INSET_BOTTOM) {
        *out = core::mem::take(out).inset_bottom(length_to_dim(Layout::INSET_BOTTOM.get(r)));
    }
    if prop_written(m, Layout::INSET_LEFT) {
        *out = core::mem::take(out).inset_left(length_to_dim(Layout::INSET_LEFT.get(r)));
    }
    if prop_written(m, Layout::ASPECT_RATIO)
        && let Some(ar) = Layout::ASPECT_RATIO.get(r)
    {
        *out = core::mem::take(out).aspect_ratio(ar);
    }
    if prop_written(m, Layout::DIRECTION) {
        match Layout::DIRECTION.get(r) {
            Direction::Ltr => *out = core::mem::take(out).direction(LayoutDirection::Ltr),
            Direction::Rtl => *out = core::mem::take(out).direction(LayoutDirection::Rtl),
            Direction::Inherit => {}
        }
    }
    if prop_written(m, Layout::CONTAINER_TYPE) {
        *out = core::mem::take(out).container_type(Layout::CONTAINER_TYPE.get(r));
    }
    if prop_written(m, Layout::ORDER) {
        *out = core::mem::take(out).order(Layout::ORDER.get(r));
    }
    if prop_written(m, Layout::SCROLL_SNAP_ALIGN) {
        *out = core::mem::take(out).scroll_snap_align(Layout::SCROLL_SNAP_ALIGN.get(r));
    }
    if prop_written(m, Layout::SCROLL_SNAP_STOP) {
        *out = core::mem::take(out).scroll_snap_stop(Layout::SCROLL_SNAP_STOP.get(r));
    }
}

fn decode_visual_table(
    view: RowPatchView<'_>,
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    out: &mut TypedStyle,
) {
    let Some((row, masks)) = decode_table_row::<Visual>(view, palette) else {
        return;
    };
    let n = Visual::DESC.words();
    let r = &row[..n];
    let m = &masks[..n];
    if let Some(slot) = view.get_semantic_color(Visual::BACKGROUND) {
        let color = palette
            .and_then(|p| slot.resolve(p))
            .unwrap_or(ColorRgba::TRANSPARENT);
        *out = core::mem::take(out).bg(color);
        out.semantic_colors.background = slot;
    } else if prop_written(m, Visual::BACKGROUND) {
        *out = core::mem::take(out).bg(ColorRgba::from(Visual::BACKGROUND.get(r)));
    }
    if let Some(slot) = view.get_semantic_color(Visual::BORDER_COLOR) {
        let color = palette.and_then(|p| slot.resolve(p)).unwrap_or(ColorRgba::BLACK);
        *out = core::mem::take(out).border_color(color);
        out.semantic_colors.border_color = slot;
    } else if prop_written(m, Visual::BORDER_COLOR) {
        *out = core::mem::take(out).border_color(ColorRgba::from(Visual::BORDER_COLOR.get(r)));
    }
    if let Some(slot) = view.get_semantic_color(Visual::OUTLINE_COLOR) {
        let color = palette.and_then(|p| slot.resolve(p)).unwrap_or(ColorRgba::BLACK);
        *out = core::mem::take(out).outline_color(color);
        out.semantic_colors.outline_color = slot;
    } else if prop_written(m, Visual::OUTLINE_COLOR) {
        *out = core::mem::take(out).outline_color(ColorRgba::from(Visual::OUTLINE_COLOR.get(r)));
    }
    if prop_written(m, Visual::BORDER_WIDTH) {
        *out = core::mem::take(out).border_width(Visual::BORDER_WIDTH.get(r));
    }
    if prop_written(m, Visual::BORDER_RADIUS) {
        *out = core::mem::take(out).radius(Visual::BORDER_RADIUS.get(r));
    }
    if prop_written(m, Visual::CORNER_RADIUS_MODE) {
        *out = core::mem::take(out).corner_radius_mode(Visual::CORNER_RADIUS_MODE.get(r));
    }
    if prop_written(m, Visual::BORDER_CORNER_JOIN) {
        *out = core::mem::take(out).border_corner_join(Visual::BORDER_CORNER_JOIN.get(r));
    }
    // A round shape and a curve each reset the other, and a constant always writes both: the round
    // shape goes first, so that a squircle stays, and every other shape goes last.
    let shape = prop_written(m, Visual::CORNER_SHAPE).then(|| Visual::CORNER_SHAPE.get(r));
    if let Some(CornerShapeKind::Round) = shape {
        *out = core::mem::take(out).corner_shape_kind(CornerShapeKind::Round);
    }
    if prop_written(m, Visual::CORNER_CURVE) {
        *out = core::mem::take(out).corner_curve(Visual::CORNER_CURVE.get(r));
    }
    if let Some(shape) = shape.filter(|shape| *shape != CornerShapeKind::Round) {
        *out = core::mem::take(out).corner_shape_kind(shape);
    }
    if prop_written(m, Visual::BORDER_STYLE) {
        *out = core::mem::take(out).border_style(Visual::BORDER_STYLE.get(r));
    }
    if prop_written(m, Visual::OUTLINE_STYLE) {
        *out = core::mem::take(out).outline_style(Visual::OUTLINE_STYLE.get(r));
    }
    if prop_written(m, Visual::CORNERS_LOGICAL) {
        out.style.corners_logical = Visual::CORNERS_LOGICAL.get(r);
        out.style_mask |= S_CORNERS_LOGICAL;
    }
    if prop_written(m, Visual::COLOR_SCHEME) {
        *out = core::mem::take(out).color_scheme(Visual::COLOR_SCHEME.get(r));
    }
    if prop_written(m, Visual::OUTLINE_WIDTH) {
        *out = core::mem::take(out).outline_width(Visual::OUTLINE_WIDTH.get(r));
    }
    if prop_written(m, Visual::OUTLINE_OFFSET) {
        *out = core::mem::take(out).outline_offset(Visual::OUTLINE_OFFSET.get(r));
    }
    if prop_written(m, Visual::OPACITY) {
        *out = core::mem::take(out).opacity(Visual::OPACITY.get(r));
    }
    if prop_written(m, Visual::Z_INDEX) {
        *out = match Visual::Z_INDEX.get(r) {
            Some(z) => core::mem::take(out).z_index(z),
            None => core::mem::take(out).z_index_auto(),
        };
    }
    if prop_written(m, Visual::OVERFLOW_X) {
        *out = core::mem::take(out).overflow_x(Visual::OVERFLOW_X.get(r));
    }
    if prop_written(m, Visual::OVERFLOW_Y) {
        *out = core::mem::take(out).overflow_y(Visual::OVERFLOW_Y.get(r));
    }
    if prop_written(m, Visual::VISIBILITY) {
        *out = core::mem::take(out).visibility(Visual::VISIBILITY.get(r));
    }
    if prop_written(m, Visual::ISOLATION) {
        *out = core::mem::take(out).isolation(Visual::ISOLATION.get(r));
    }
    if view.get_res_id(Visual::BOX_SHADOWS) == Some(nativeview_store::ResourceId::NONE) {
        *out = core::mem::take(out).box_shadows([]);
    }
    if prop_written(m, Visual::MIX_BLEND_MODE) {
        *out = core::mem::take(out).mix_blend_mode(Visual::MIX_BLEND_MODE.get(r));
    }
}

fn decode_typography_table(
    view: RowPatchView<'_>,
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    out: &mut TypedStyle,
) {
    let Some((row, masks)) = decode_table_row::<Typography>(view, palette) else {
        return;
    };
    let n = Typography::DESC.words();
    let r = &row[..n];
    let m = &masks[..n];
    if let Some(slot) = view.get_semantic_color(Typography::COLOR) {
        let color = palette.and_then(|p| slot.resolve(p)).unwrap_or(ColorRgba::BLACK);
        *out = core::mem::take(out).color(color);
        out.semantic_colors.text_color = slot;
    } else if prop_written(m, Typography::COLOR) {
        *out = core::mem::take(out).color(ColorRgba::from(Typography::COLOR.get(r)));
    }
    if prop_written(m, Typography::FONT_SIZE) {
        *out = core::mem::take(out).font_size(Typography::FONT_SIZE.get(r));
    }
    if prop_written(m, Typography::LINE_HEIGHT) {
        out.line_height = Some(Typography::LINE_HEIGHT.get(r));
    }
    if prop_written(m, Typography::LETTER_SPACING) {
        *out = core::mem::take(out).letter_spacing(Typography::LETTER_SPACING.get(r));
    }
    if prop_written(m, Typography::FONT_WEIGHT) {
        *out = core::mem::take(out).font_weight(Typography::FONT_WEIGHT.get(r));
    }
    if prop_written(m, Typography::FONT_STYLE) {
        *out = core::mem::take(out).font_style(Typography::FONT_STYLE.get(r));
    }
    if prop_written(m, Typography::TEXT_ALIGN) {
        *out = core::mem::take(out).text_align(Typography::TEXT_ALIGN.get(r));
    }
    if prop_written(m, Typography::WHITE_SPACE) {
        *out = core::mem::take(out).white_space(Typography::WHITE_SPACE.get(r));
    }
    if prop_written(m, Typography::OVERFLOW_WRAP) {
        *out = core::mem::take(out).overflow_wrap(Typography::OVERFLOW_WRAP.get(r));
    }
    if prop_written(m, Typography::TEXT_DECORATION) {
        *out = core::mem::take(out).text_decoration(Typography::TEXT_DECORATION.get(r));
    }
    if prop_written(m, Typography::TEXT_TRANSFORM) {
        *out = core::mem::take(out).text_transform(Typography::TEXT_TRANSFORM.get(r));
    }
    if prop_written(m, Typography::USER_SELECT) {
        *out = core::mem::take(out).user_select(Typography::USER_SELECT.get(r));
    }
    if prop_written(m, Typography::LIST_STYLE_TYPE) {
        *out = core::mem::take(out).list_style_type(Typography::LIST_STYLE_TYPE.get(r));
    }
    if prop_written(m, Typography::LIST_STYLE_POSITION) {
        *out = core::mem::take(out).list_style_position(Typography::LIST_STYLE_POSITION.get(r));
    }
    if prop_written(m, Typography::MARKER_COLOR)
        && let Some(c) = Typography::MARKER_COLOR.get(r)
    {
        *out = core::mem::take(out).marker_color(ColorRgba::from(c));
    }
    if prop_written(m, Typography::MAX_LINES) {
        *out = core::mem::take(out).max_lines(Typography::MAX_LINES.get(r).map_or(0, |v| v.get()));
    }
    if prop_written(m, Typography::TEXT_OVERFLOW) {
        *out = core::mem::take(out).text_overflow(Typography::TEXT_OVERFLOW.get(r));
    }
    if prop_written(m, Typography::VERTICAL_ALIGN) {
        *out = core::mem::take(out).vertical_align(Typography::VERTICAL_ALIGN.get(r));
    }
    if prop_written(m, Typography::TEXT_DECORATION_STYLE) {
        *out = core::mem::take(out).text_decoration_style(Typography::TEXT_DECORATION_STYLE.get(r));
    }
    if prop_written(m, Typography::TEXT_DECORATION_COLOR) {
        let style = core::mem::take(out);
        *out = match Typography::TEXT_DECORATION_COLOR.get(r) {
            Some(color) => style.text_decoration_color(ColorRgba::from(color)),
            None => style.decoration_current(),
        };
    }
    if prop_written(m, Typography::TEXT_DECORATION_THICKNESS) {
        *out = core::mem::take(out).text_decoration_thickness(Typography::TEXT_DECORATION_THICKNESS.get(r));
    }
    if prop_written(m, Typography::TEXT_UNDERLINE_OFFSET) {
        *out = core::mem::take(out).text_underline_offset(Typography::TEXT_UNDERLINE_OFFSET.get(r));
    }
    if prop_written(m, Typography::TEXT_WRAP) {
        *out = core::mem::take(out).text_wrap(Typography::TEXT_WRAP.get(r));
    }
}

fn decode_interaction_table(view: RowPatchView<'_>, out: &mut TypedStyle) {
    let Some((row, masks)) = decode_table_row::<Interaction>(view, None) else {
        return;
    };
    let n = Interaction::DESC.words();
    let r = &row[..n];
    let m = &masks[..n];
    if prop_written(m, Interaction::CURSOR) {
        *out = core::mem::take(out).cursor(Interaction::CURSOR.get(r));
    }
    if prop_written(m, Interaction::POINTER_EVENTS)
        && let Some(pe) = Interaction::POINTER_EVENTS.get(r)
    {
        *out = core::mem::take(out).pointer_events(pe);
    }
    if prop_written(m, Interaction::CAPTURE_MODE) {
        *out = core::mem::take(out).capture_mode(Interaction::CAPTURE_MODE.get(r));
    }
    if prop_written(m, Interaction::TOUCH_ACTION) {
        *out = core::mem::take(out).touch_action(Interaction::TOUCH_ACTION.get(r));
    }
    if prop_written(m, Interaction::HIT_OUTSET_TOP)
        || prop_written(m, Interaction::HIT_OUTSET_RIGHT)
        || prop_written(m, Interaction::HIT_OUTSET_BOTTOM)
        || prop_written(m, Interaction::HIT_OUTSET_LEFT)
    {
        let ho = HitOutset {
            top: Interaction::HIT_OUTSET_TOP.get(r),
            right: Interaction::HIT_OUTSET_RIGHT.get(r),
            bottom: Interaction::HIT_OUTSET_BOTTOM.get(r),
            left: Interaction::HIT_OUTSET_LEFT.get(r),
        };
        out.extra_mut().hit_outset = Some(ho);
    }
    if prop_written(m, Interaction::IS_GROUP) && Interaction::IS_GROUP.get(r) {
        *out = core::mem::take(out).group();
    }
    if prop_written(m, Interaction::IS_PEER) && Interaction::IS_PEER.get(r) {
        *out = core::mem::take(out).peer();
    }
}

fn decode_transform_table(view: RowPatchView<'_>, out: &mut TypedStyle) {
    let Some((row, _masks)) = decode_table_row::<Transform>(view, None) else {
        return;
    };
    let n = Transform::DESC.words();
    let r = &row[..n];
    let tf = Transform2D {
        translate_x: Transform::TRANSLATE_X.get(r),
        translate_y: Transform::TRANSLATE_Y.get(r),
        scale_x: Transform::SCALE_X.get(r),
        scale_y: Transform::SCALE_Y.get(r),
        rotate_deg: Transform::ROTATE_DEG.get(r),
        origin_x: Transform::ORIGIN_X.get(r),
        origin_y: Transform::ORIGIN_Y.get(r),
        rotate_x: Transform::ROTATE_X.get(r),
        rotate_y: Transform::ROTATE_Y.get(r),
        translate_z: Transform::TRANSLATE_Z.get(r),
        perspective: Transform::PERSPECTIVE.get(r),
        perspective_origin_x: Transform::PERSPECTIVE_ORIGIN_X.get(r),
        perspective_origin_y: Transform::PERSPECTIVE_ORIGIN_Y.get(r),
        transform_style: Transform::TRANSFORM_STYLE.get(r),
        backface_visibility: Transform::BACKFACE_VISIBILITY.get(r),
        skew_x: Transform::SKEW_X.get(r),
        skew_y: Transform::SKEW_Y.get(r),
    };
    *out = core::mem::take(out).transform(tf);
}

fn decode_grid_tables(view: RowPatchView<'_>, out: &mut TypedStyle) {
    if let Some((row, masks)) = decode_table_row::<GridItem>(view, None) {
        let n = GridItem::DESC.words();
        let r = &row[..n];
        let m = &masks[..n];
        if prop_written(m, GridItem::COLUMN_START) {
            *out = core::mem::take(out).grid_column_start(GridItem::COLUMN_START.get(r));
        }
        if prop_written(m, GridItem::COLUMN_END) {
            *out = core::mem::take(out).grid_column_end(GridItem::COLUMN_END.get(r));
        }
        if prop_written(m, GridItem::ROW_START) {
            *out = core::mem::take(out).grid_row_start(GridItem::ROW_START.get(r));
        }
        if prop_written(m, GridItem::ROW_END) {
            *out = core::mem::take(out).grid_row_end(GridItem::ROW_END.get(r));
        }
    }
    if let Some((row, masks)) = decode_table_row::<GridLayout>(view, None) {
        let n = GridLayout::DESC.words();
        let r = &row[..n];
        let m = &masks[..n];
        if prop_written(m, GridLayout::AUTO_FLOW) {
            *out = core::mem::take(out).grid_auto_flow(GridLayout::AUTO_FLOW.get(r));
        }
    }
}
