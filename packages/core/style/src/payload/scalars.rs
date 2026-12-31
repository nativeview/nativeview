//! Single-source scalar and semantic-color field lowering shared by [`TypedStyle::apply_*`],
//! [`super::StylePayload::from_typed_style`], and [`crate::PackedStyle`].

use nativeview_store::{Length, Rgba};
use nativeview_tables::dim_to_length;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    calc_field, Direction, GridItem, GridLayout, Interaction, Layout, Responsive, Transform,
    Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_CAPTURE_MODE, OVERRIDE_CURSOR, OVERRIDE_FLEX_WRAP,
    OVERRIDE_FONT_STYLE, OVERRIDE_FONT_WEIGHT, OVERRIDE_HIT_OUTSET, OVERRIDE_IS_GROUP,
    OVERRIDE_IS_PEER, OVERRIDE_LETTER_SPACING, OVERRIDE_LINE_HEIGHT, OVERRIDE_OVERFLOW_WRAP,
    OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_SCROLL_SNAP_ALIGN,
    OVERRIDE_SCROLL_SNAP_STOP, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION,
    OVERRIDE_TEXT_TRANSFORM, OVERRIDE_TOUCH_ACTION, OVERRIDE_USER_SELECT, OVERRIDE_WHITE_SPACE,
};
use crate::mask::{
    E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION, E_DISPLAY, E_FLEX_BASIS,
    E_GRID_AUTO_FLOW, E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_ROW_ITEM, E_INSET_BOTTOM,
    E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP, E_LAYOUT_TABLE_BITS, E_MAR_INLINE_END,
    E_MAR_INLINE_START, E_ORDER, E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_POSITION, E_ROW_GAP,
    L_ALIGN_ITEMS, L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT,
    L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT, L_MAX_WIDTH,
    L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_WIDTH, OV_X,
    OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_BORDER_STYLE,
    S_BORDER_WIDTH, S_COLOR_SCHEME, S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_RADIUS_MODE,
    S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY, S_OUTLINE_COLOR,
    S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS, S_VISUAL_BITS,
    S_Z_INDEX,
};
use crate::{pack_media_query, TextExt, TypedStyle};

use super::StyleWordSink;

/// Returns `true` when `style` has at least one unmasked core `Layout` scalar or `calc_exprs`.
#[inline]
pub(crate) fn has_layout_core_writes(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
) -> bool {
    let ov_lm = overrides.map_or(0, |o| o.layout.bits());
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
    let ov_extra = overrides.map_or(0, |o| o.extra);
    let lm = effective_layout_mask(style, ov_lm, ov_em);
    lm != 0
        || style.flex_wrap.is_some_and(|_| ov_extra & OVERRIDE_FLEX_WRAP == 0)
        || style
            .extra
            .as_deref()
            .and_then(|e| e.scroll_snap_align)
            .is_some_and(|_| ov_extra & OVERRIDE_SCROLL_SNAP_ALIGN == 0)
        || style
            .extra
            .as_deref()
            .and_then(|e| e.scroll_snap_stop)
            .is_some_and(|_| ov_extra & OVERRIDE_SCROLL_SNAP_STOP == 0)
        || style.extra.as_deref().is_some_and(|e| e.calc_exprs.is_some())
}

#[inline]
fn effective_layout_mask(style: &TypedStyle, ov_lm: u32, ov_em: u32) -> u32 {
    let mut lm = style.layout_mask.bits() & !ov_lm;
    if ov_em & E_PAD_INLINE_START != 0 {
        lm &= !L_PAD_LEFT;
    }
    if ov_em & E_PAD_INLINE_END != 0 {
        lm &= !L_PAD_RIGHT;
    }
    if ov_em & E_MAR_INLINE_START != 0 {
        lm &= !L_MAR_LEFT;
    }
    if ov_em & E_MAR_INLINE_END != 0 {
        lm &= !L_MAR_RIGHT;
    }
    if (ov_em & (E_ROW_GAP | E_COL_GAP)) == (E_ROW_GAP | E_COL_GAP) {
        lm &= !L_GAP;
    }
    lm
}

/// Lowers every core `Layout` scalar (plus `flex_wrap`, `scroll_snap_{align,stop}`, and `calc()`
/// length slots) into `sink`.
#[inline]
pub(crate) fn lower_layout_core_scalars(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<Layout>,
) {
    let ov_lm = overrides.map_or(0, |o| o.layout.bits());
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
    let ov_extra = overrides.map_or(0, |o| o.extra);
    let lm = effective_layout_mask(style, ov_lm, ov_em);
    if lm != 0 {
        let l = &style.layout;
        if lm & L_WIDTH != 0 { sink.set(Layout::WIDTH, dim_to_length(l.width)); }
        if lm & L_HEIGHT != 0 { sink.set(Layout::HEIGHT, dim_to_length(l.height)); }
        if lm & L_MIN_WIDTH != 0 { sink.set(Layout::MIN_WIDTH, dim_to_length(l.min_width)); }
        if lm & L_MIN_HEIGHT != 0 { sink.set(Layout::MIN_HEIGHT, dim_to_length(l.min_height)); }
        if lm & L_MAX_WIDTH != 0 { sink.set(Layout::MAX_WIDTH, dim_to_length(l.max_width)); }
        if lm & L_MAX_HEIGHT != 0 { sink.set(Layout::MAX_HEIGHT, dim_to_length(l.max_height)); }
        if lm & L_FLEX_DIR != 0 { sink.set(Layout::FLEX_DIRECTION, l.flex_direction); }
        if lm & L_JUSTIFY != 0 { sink.set(Layout::JUSTIFY_CONTENT, l.justify_content); }
        if lm & L_ALIGN_ITEMS != 0 { sink.set(Layout::ALIGN_ITEMS, l.align_items); }
        if lm & L_ALIGN_SELF != 0 { sink.set(Layout::ALIGN_SELF, l.align_self); }
        if lm & L_FLEX_GROW != 0 { sink.set(Layout::FLEX_GROW, l.flex_grow); }
        if lm & L_FLEX_SHRINK != 0 { sink.set(Layout::FLEX_SHRINK, l.flex_shrink); }
        if lm & L_GAP != 0 {
            let g = Length::points(l.gap);
            if ov_em & E_ROW_GAP == 0 { sink.set(Layout::ROW_GAP, g); }
            if ov_em & E_COL_GAP == 0 { sink.set(Layout::COLUMN_GAP, g); }
        }
        if lm & L_PAD_TOP != 0 { sink.set(Layout::PADDING_TOP, Length::points(l.padding.top)); }
        if lm & L_PAD_RIGHT != 0 { sink.set(Layout::PADDING_RIGHT, Length::points(l.padding.right)); }
        if lm & L_PAD_BOTTOM != 0 { sink.set(Layout::PADDING_BOTTOM, Length::points(l.padding.bottom)); }
        if lm & L_PAD_LEFT != 0 { sink.set(Layout::PADDING_LEFT, Length::points(l.padding.left)); }
        if lm & L_MAR_TOP != 0 { sink.set(Layout::MARGIN_TOP, Length::points(l.margin.top)); }
        if lm & L_MAR_RIGHT != 0 { sink.set(Layout::MARGIN_RIGHT, Length::points(l.margin.right)); }
        if lm & L_MAR_BOTTOM != 0 { sink.set(Layout::MARGIN_BOTTOM, Length::points(l.margin.bottom)); }
        if lm & L_MAR_LEFT != 0 { sink.set(Layout::MARGIN_LEFT, Length::points(l.margin.left)); }
    }
    if let Some(fw) = style.flex_wrap.filter(|_| ov_extra & OVERRIDE_FLEX_WRAP == 0) {
        sink.set(Layout::FLEX_WRAP, fw);
    }
    if let Some(ex) = style.extra.as_deref() {
        if let Some(sa) = ex.scroll_snap_align.filter(|_| ov_extra & OVERRIDE_SCROLL_SNAP_ALIGN == 0) {
            sink.set(Layout::SCROLL_SNAP_ALIGN, sa);
        }
        if let Some(ss) = ex.scroll_snap_stop.filter(|_| ov_extra & OVERRIDE_SCROLL_SNAP_STOP == 0) {
            sink.set(Layout::SCROLL_SNAP_STOP, ss);
        }
        if let Some(ref ct) = ex.calc_exprs {
            if ct.get(calc_field::ROW_GAP).is_some() && ov_em & E_ROW_GAP == 0 {
                sink.set(Layout::ROW_GAP, Length::calc(calc_field::ROW_GAP));
            }
            if ct.get(calc_field::COLUMN_GAP).is_some() && ov_em & E_COL_GAP == 0 {
                sink.set(Layout::COLUMN_GAP, Length::calc(calc_field::COLUMN_GAP));
            }
            if ct.get(calc_field::PADDING_TOP).is_some() && ov_lm & L_PAD_TOP == 0 {
                sink.set(Layout::PADDING_TOP, Length::calc(calc_field::PADDING_TOP));
            }
            if ct.get(calc_field::PADDING_RIGHT).is_some() && ov_lm & L_PAD_RIGHT == 0 {
                sink.set(Layout::PADDING_RIGHT, Length::calc(calc_field::PADDING_RIGHT));
            }
            if ct.get(calc_field::PADDING_BOTTOM).is_some() && ov_lm & L_PAD_BOTTOM == 0 {
                sink.set(Layout::PADDING_BOTTOM, Length::calc(calc_field::PADDING_BOTTOM));
            }
            if ct.get(calc_field::PADDING_LEFT).is_some() && ov_lm & L_PAD_LEFT == 0 {
                sink.set(Layout::PADDING_LEFT, Length::calc(calc_field::PADDING_LEFT));
            }
            if ct.get(calc_field::MARGIN_TOP).is_some() && ov_lm & L_MAR_TOP == 0 {
                sink.set(Layout::MARGIN_TOP, Length::calc(calc_field::MARGIN_TOP));
            }
            if ct.get(calc_field::MARGIN_RIGHT).is_some() && ov_lm & L_MAR_RIGHT == 0 {
                sink.set(Layout::MARGIN_RIGHT, Length::calc(calc_field::MARGIN_RIGHT));
            }
            if ct.get(calc_field::MARGIN_BOTTOM).is_some() && ov_lm & L_MAR_BOTTOM == 0 {
                sink.set(Layout::MARGIN_BOTTOM, Length::calc(calc_field::MARGIN_BOTTOM));
            }
            if ct.get(calc_field::MARGIN_LEFT).is_some() && ov_lm & L_MAR_LEFT == 0 {
                sink.set(Layout::MARGIN_LEFT, Length::calc(calc_field::MARGIN_LEFT));
            }
        }
    }
}

/// Computes the unmasked `E_LAYOUT_TABLE_BITS` bitmask for `style` under `overrides`.
#[inline]
pub(crate) fn effective_layout_ext_mask(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
) -> u32 {
    let ov_lm = overrides.map_or(0, |o| o.layout.bits());
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
    let mut em = (style.layout_ext_mask.bits() & E_LAYOUT_TABLE_BITS) & !ov_em;
    if ov_lm & L_PAD_LEFT != 0 { em &= !E_PAD_INLINE_START; }
    if ov_lm & L_PAD_RIGHT != 0 { em &= !E_PAD_INLINE_END; }
    if ov_lm & L_MAR_LEFT != 0 { em &= !E_MAR_INLINE_START; }
    if ov_lm & L_MAR_RIGHT != 0 { em &= !E_MAR_INLINE_END; }
    if ov_lm & L_GAP != 0 { em &= !(E_COL_GAP | E_ROW_GAP); }
    em
}

/// Lowers every `LayoutExt` field targeting the core `Layout` table into `sink`.
#[inline]
pub(crate) fn lower_layout_ext_scalars(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<Layout>,
) {
    let Some(ext) = style.layout_ext() else {
        return;
    };
    let ov_lm = overrides.map_or(0, |o| o.layout.bits());
    let em = effective_layout_ext_mask(style, overrides);
    if em == 0 {
        return;
    }
    if em & E_DISPLAY != 0 { sink.set(Layout::DISPLAY, ext.display); }
    if em & E_POSITION != 0 { sink.set(Layout::POSITION, ext.position); }
    if em & E_FLEX_BASIS != 0 { sink.set(Layout::FLEX_BASIS, dim_to_length(ext.flex_basis)); }
    if em & E_INSET_TOP != 0 { sink.set(Layout::INSET_TOP, dim_to_length(ext.insets.top)); }
    if em & E_INSET_RIGHT != 0 { sink.set(Layout::INSET_RIGHT, dim_to_length(ext.insets.right)); }
    if em & E_INSET_BOTTOM != 0 { sink.set(Layout::INSET_BOTTOM, dim_to_length(ext.insets.bottom)); }
    if em & E_INSET_LEFT != 0 { sink.set(Layout::INSET_LEFT, dim_to_length(ext.insets.left)); }
    if em & E_ASPECT_RATIO != 0
        && let Some(ar) = ext.aspect_ratio
    {
        sink.set(Layout::ASPECT_RATIO, Some(ar));
    }
    if em & E_DIRECTION != 0
        && let Some(dir) = ext.direction
    {
        sink.set(
            Layout::DIRECTION,
            match dir {
                LayoutDirection::Ltr => Direction::Ltr,
                LayoutDirection::Rtl => Direction::Rtl,
            },
        );
    }
    let pad_start = (em & E_PAD_INLINE_START != 0)
        .then_some(ext.padding_inline.start)
        .flatten();
    let pad_end = (em & E_PAD_INLINE_END != 0)
        .then_some(ext.padding_inline.end)
        .flatten();
    if pad_start.is_some() || pad_end.is_some() {
        sink.set(Layout::PADDING_INLINE_LOGICAL, true);
        if let Some(v) = pad_start { sink.set(Layout::PADDING_LEFT, Length::points(v)); }
        if let Some(v) = pad_end { sink.set(Layout::PADDING_RIGHT, Length::points(v)); }
    }
    let mar_start = (em & E_MAR_INLINE_START != 0)
        .then_some(ext.margin_inline.start)
        .flatten();
    let mar_end = (em & E_MAR_INLINE_END != 0)
        .then_some(ext.margin_inline.end)
        .flatten();
    if mar_start.is_some() || mar_end.is_some() {
        sink.set(Layout::MARGIN_INLINE_LOGICAL, true);
        if let Some(v) = mar_start { sink.set(Layout::MARGIN_LEFT, Length::points(v)); }
        if let Some(v) = mar_end { sink.set(Layout::MARGIN_RIGHT, Length::points(v)); }
    }
    if let Some(ref g) = ext.grid {
        if em & E_COL_GAP != 0
            && let Some(cg) = g.column_gap
        {
            sink.set(Layout::COLUMN_GAP, Length::points(cg));
        }
        if em & E_ROW_GAP != 0
            && let Some(rg) = g.row_gap
        {
            sink.set(Layout::ROW_GAP, Length::points(rg));
        }
    }
    if em & E_CONTAINER_TYPE != 0 { sink.set(Layout::CONTAINER_TYPE, ext.container_type); }
    if em & E_ORDER != 0 { sink.set(Layout::ORDER, ext.order); }
    if em & E_PAD_PHYS_X != 0 {
        if ov_lm & L_PAD_LEFT == 0 { sink.set(Layout::PADDING_PHYS_LEFT, ext.padding_phys_x.0); }
        if ov_lm & L_PAD_RIGHT == 0 { sink.set(Layout::PADDING_PHYS_RIGHT, ext.padding_phys_x.1); }
    }
}

/// Lowers `GridItem` column/row placement scalars into `sink`.
#[inline]
pub(crate) fn lower_grid_item_scalars(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<GridItem>,
) {
    let Some(ext) = style.layout_ext() else {
        return;
    };
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
    let em = (style.layout_ext_mask.bits() & E_GRID_ITEM_ANY) & !ov_em;
    if em & E_GRID_COL_ITEM != 0 {
        sink.set(GridItem::COLUMN_START, ext.grid_item.column.start);
        sink.set(GridItem::COLUMN_END, ext.grid_item.column.end);
    }
    if em & E_GRID_ROW_ITEM != 0 {
        sink.set(GridItem::ROW_START, ext.grid_item.row.start);
        sink.set(GridItem::ROW_END, ext.grid_item.row.end);
    }
}

/// Lowers `GridLayout::AUTO_FLOW` scalar into `sink`.
#[inline]
pub(crate) fn lower_grid_auto_flow_scalar(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<GridLayout>,
) {
    let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
    if ((style.layout_ext_mask.bits() & E_GRID_AUTO_FLOW) & !ov_em) != 0
        && let Some(g) = style.layout_ext().and_then(|e| e.grid.as_deref())
    {
        sink.set(GridLayout::AUTO_FLOW, g.auto_flow);
    }
}

/// Returns `true` when `style` writes at least one unmasked `Visual` scalar field.
#[inline]
pub(crate) fn has_visual_scalar_writes(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
) -> bool {
    let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
    let ov_extra = overrides.map_or(0, |o| o.extra);
    let vm = (style.style_mask.bits() & S_VISUAL_BITS) & !ov_sm;
    let ov_axes = (u8::from(ov_extra & OVERRIDE_OVERFLOW_X != 0) * OV_X)
        | (u8::from(ov_extra & OVERRIDE_OVERFLOW_Y != 0) * OV_Y);
    vm != 0
        || ((style.overflow_axes & !ov_axes) != 0 && style.overflow.is_some())
        || style.visibility.is_some()
        || style.isolation_value().is_some()
        || (ov_extra & crate::mask::OVERRIDE_MIX_BLEND_MODE == 0
            && style.mix_blend_mode_value().is_some())
}

/// Lowers every `Visual` scalar and semantic-color field into `sink`.
#[inline]
pub(crate) fn lower_visual_scalars(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<Visual>,
) {
    let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
    let ov_extra = overrides.map_or(0, |o| o.extra);
    let vm = (style.style_mask.bits() & S_VISUAL_BITS) & !ov_sm;
    if vm != 0 {
        let s = &style.style;
        let sem = style.semantic_colors;
        if vm & S_BG != 0 {
            let fallback = Rgba::from(s.background);
            if sem.background.is_some() {
                sink.set_semantic_color(Visual::BACKGROUND, fallback, sem.background);
            } else {
                sink.set(Visual::BACKGROUND, fallback);
            }
        }
        if vm & S_BORDER_COLOR != 0 {
            let fallback = Rgba::from(s.border_color);
            if sem.border_color.is_some() {
                sink.set_semantic_color(Visual::BORDER_COLOR, fallback, sem.border_color);
            } else {
                sink.set(Visual::BORDER_COLOR, fallback);
            }
        }
        if vm & S_BORDER_WIDTH != 0 { sink.set(Visual::BORDER_WIDTH, s.border_width); }
        if vm & S_BORDER_RADIUS != 0 { sink.set(Visual::BORDER_RADIUS, s.border_radius); }
        if vm & S_CORNER_CURVE != 0 { sink.set(Visual::CORNER_CURVE, s.corner_curve); }
        if vm & S_CORNER_SHAPE != 0 { sink.set(Visual::CORNER_SHAPE, s.corner_shape); }
        if vm & S_BORDER_STYLE != 0 { sink.set(Visual::BORDER_STYLE, s.border_style); }
        if vm & S_OUTLINE_STYLE != 0 { sink.set(Visual::OUTLINE_STYLE, s.outline_style); }
        if vm & S_CORNERS_LOGICAL != 0 { sink.set(Visual::CORNERS_LOGICAL, s.corners_logical); }
        if vm & S_CORNER_RADIUS_MODE != 0 {
            sink.set(Visual::CORNER_RADIUS_MODE, s.corner_radius_mode);
        }
        if vm & S_BORDER_CORNER_JOIN != 0 {
            sink.set(Visual::BORDER_CORNER_JOIN, s.border_corner_join);
        }
        if vm & S_COLOR_SCHEME != 0 { sink.set(Visual::COLOR_SCHEME, s.color_scheme); }
        if vm & S_OUTLINE_COLOR != 0 {
            let fallback = Rgba::from(s.outline_color);
            if sem.outline_color.is_some() {
                sink.set_semantic_color(Visual::OUTLINE_COLOR, fallback, sem.outline_color);
            } else {
                sink.set(Visual::OUTLINE_COLOR, fallback);
            }
        }
        if vm & S_OUTLINE_WIDTH != 0 { sink.set(Visual::OUTLINE_WIDTH, s.outline_width); }
        if vm & S_OUTLINE_OFFSET != 0 { sink.set(Visual::OUTLINE_OFFSET, s.outline_offset); }
        if vm & S_OPACITY != 0 { sink.set(Visual::OPACITY, s.opacity); }
        if vm & S_Z_INDEX != 0 { sink.set(Visual::Z_INDEX, s.z_index.map(|z| z.0)); }
    }
    let ov_axes = (u8::from(ov_extra & OVERRIDE_OVERFLOW_X != 0) * OV_X)
        | (u8::from(ov_extra & OVERRIDE_OVERFLOW_Y != 0) * OV_Y);
    let axes = style.overflow_axes & !ov_axes;
    if axes != 0
        && let Some((ox, oy)) = style.overflow
    {
        if axes & OV_X != 0 { sink.set(Visual::OVERFLOW_X, ox); }
        if axes & OV_Y != 0 { sink.set(Visual::OVERFLOW_Y, oy); }
    }
    if let Some(v) = style.visibility {
        sink.set(Visual::VISIBILITY, v);
    }
    if let Some(iso) = style.isolation_value() {
        sink.set(Visual::ISOLATION, iso);
    }
    if (ov_extra & crate::mask::OVERRIDE_MIX_BLEND_MODE == 0)
        && let Some(mode) = style.mix_blend_mode_value()
    {
        sink.set(Visual::MIX_BLEND_MODE, mode);
    }
}

/// Returns `true` when `style` writes at least one unmasked core `Typography` scalar field.
#[inline]
pub(crate) fn has_typography_core_scalar_writes(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
) -> bool {
    let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
    let ov_extra = overrides.map_or(0, |o| o.extra);
    ((style.style_mask.bits() & S_TYPO_BITS) & !ov_sm) != 0
        || style.line_height.is_some_and(|_| ov_extra & OVERRIDE_LINE_HEIGHT == 0)
        || style.letter_spacing.is_some_and(|_| ov_extra & OVERRIDE_LETTER_SPACING == 0)
        || style.font_weight.is_some_and(|_| ov_extra & OVERRIDE_FONT_WEIGHT == 0)
        || style.font_style.is_some_and(|_| ov_extra & OVERRIDE_FONT_STYLE == 0)
        || style.text_align.is_some_and(|_| ov_extra & OVERRIDE_TEXT_ALIGN == 0)
        || style.white_space.is_some_and(|_| ov_extra & OVERRIDE_WHITE_SPACE == 0)
        || style.overflow_wrap.is_some_and(|_| ov_extra & OVERRIDE_OVERFLOW_WRAP == 0)
        || style.text_decoration.is_some_and(|_| ov_extra & OVERRIDE_TEXT_DECORATION == 0)
        || style.text_transform.is_some_and(|_| ov_extra & OVERRIDE_TEXT_TRANSFORM == 0)
        || style.user_select.is_some_and(|_| ov_extra & OVERRIDE_USER_SELECT == 0)
}

/// Lowers every core `Typography` scalar and semantic text color field into `sink`.
#[inline]
pub(crate) fn lower_typography_core_scalars(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<Typography>,
) {
    let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
    let ov_extra = overrides.map_or(0, |o| o.extra);
    let tm = (style.style_mask.bits() & S_TYPO_BITS) & !ov_sm;
    if tm & S_TEXT_COLOR != 0 {
        let fallback = Rgba::from(style.style.text_color);
        let slot = style.semantic_colors.text_color;
        if slot.is_some() {
            sink.set_semantic_color(Typography::COLOR, fallback, slot);
        } else {
            sink.set(Typography::COLOR, fallback);
        }
    }
    if tm & S_FONT_SIZE != 0 { sink.set(Typography::FONT_SIZE, style.style.font_size); }
    if let Some(lh) = style.line_height.filter(|_| ov_extra & OVERRIDE_LINE_HEIGHT == 0) {
        sink.set(Typography::LINE_HEIGHT, lh);
    }
    if let Some(ls) = style.letter_spacing.filter(|_| ov_extra & OVERRIDE_LETTER_SPACING == 0) {
        sink.set(Typography::LETTER_SPACING, ls);
    }
    if let Some(w) = style.font_weight.filter(|_| ov_extra & OVERRIDE_FONT_WEIGHT == 0) {
        sink.set(Typography::FONT_WEIGHT, w);
    }
    if let Some(fs) = style.font_style.filter(|_| ov_extra & OVERRIDE_FONT_STYLE == 0) {
        sink.set(Typography::FONT_STYLE, fs);
    }
    if let Some(ta) = style.text_align.filter(|_| ov_extra & OVERRIDE_TEXT_ALIGN == 0) {
        sink.set(Typography::TEXT_ALIGN, ta);
    }
    if let Some(ws) = style.white_space.filter(|_| ov_extra & OVERRIDE_WHITE_SPACE == 0) {
        sink.set(Typography::WHITE_SPACE, ws);
    }
    if let Some(ow) = style.overflow_wrap.filter(|_| ov_extra & OVERRIDE_OVERFLOW_WRAP == 0) {
        sink.set(Typography::OVERFLOW_WRAP, ow);
    }
    if let Some(td) = style.text_decoration.filter(|_| ov_extra & OVERRIDE_TEXT_DECORATION == 0) {
        sink.set(Typography::TEXT_DECORATION, td);
    }
    if let Some(tt) = style.text_transform.filter(|_| ov_extra & OVERRIDE_TEXT_TRANSFORM == 0) {
        sink.set(Typography::TEXT_TRANSFORM, tt);
    }
    if let Some(us) = style.user_select.filter(|_| ov_extra & OVERRIDE_USER_SELECT == 0) {
        sink.set(Typography::USER_SELECT, us);
    }
}

/// Lowers every scalar [`TextExt`] field (skipping fields unchanged from `prev`) into `sink`.
#[inline]
pub(crate) fn lower_text_ext_scalars(
    ext: &TextExt,
    prev: Option<&TextExt>,
    sink: &mut impl StyleWordSink<Typography>,
) {
    if let Some(v) = ext.list_kind.filter(|_| prev.is_none_or(|p| p.list_kind != ext.list_kind)) {
        sink.set(Typography::LIST_STYLE_TYPE, v);
    }
    if let Some(v) = ext
        .list_position
        .filter(|_| prev.is_none_or(|p| p.list_position != ext.list_position))
    {
        sink.set(Typography::LIST_STYLE_POSITION, v);
    }
    if let Some(v) = ext
        .marker_color
        .filter(|_| prev.is_none_or(|p| p.marker_color != ext.marker_color))
    {
        sink.set(Typography::MARKER_COLOR, Some(Rgba::from(v)));
    }
    if let Some(v) = ext.max_lines.filter(|_| prev.is_none_or(|p| p.max_lines != ext.max_lines)) {
        sink.set(Typography::MAX_LINES, v);
    }
    if let Some(v) = ext
        .text_overflow
        .filter(|_| prev.is_none_or(|p| p.text_overflow != ext.text_overflow))
    {
        sink.set(Typography::TEXT_OVERFLOW, v);
    }
    if let Some(v) = ext
        .vertical_align
        .filter(|_| prev.is_none_or(|p| p.vertical_align != ext.vertical_align))
    {
        sink.set(Typography::VERTICAL_ALIGN, v);
    }
    if let Some(v) = ext
        .text_decoration_style
        .filter(|_| prev.is_none_or(|p| p.text_decoration_style != ext.text_decoration_style))
    {
        sink.set(Typography::TEXT_DECORATION_STYLE, v);
    }
    if let Some(v) = ext
        .text_wrap
        .filter(|_| prev.is_none_or(|p| p.text_wrap != ext.text_wrap))
    {
        sink.set(Typography::TEXT_WRAP, v);
    }
}

/// Returns `true` when `style` writes at least one unmasked `Interaction` scalar field.
#[inline]
pub(crate) fn has_interaction_scalar_writes(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
) -> bool {
    let ex = style.extra.as_deref();
    let ov_extra = overrides.map_or(0, |o| o.extra);
    style.cursor.is_some_and(|_| ov_extra & OVERRIDE_CURSOR == 0)
        || style.pointer_events.is_some_and(|_| ov_extra & OVERRIDE_POINTER_EVENTS == 0)
        || ex.is_some_and(|e| {
            e.capture_mode.is_some_and(|_| ov_extra & OVERRIDE_CAPTURE_MODE == 0)
                || e.touch_action.is_some_and(|_| ov_extra & OVERRIDE_TOUCH_ACTION == 0)
                || e.hit_outset.is_some_and(|_| ov_extra & OVERRIDE_HIT_OUTSET == 0)
                || e.is_group.is_some_and(|_| ov_extra & OVERRIDE_IS_GROUP == 0)
                || e.is_peer.is_some_and(|_| ov_extra & OVERRIDE_IS_PEER == 0)
        })
}

/// Lowers every `Interaction` scalar field (including `is_group`, `is_peer`, and `hit_outset_*`)
/// into `sink`.
#[inline]
pub(crate) fn lower_interaction_scalars(
    style: &TypedStyle,
    overrides: Option<&StyleOverrideMask>,
    sink: &mut impl StyleWordSink<Interaction>,
) {
    let ex = style.extra.as_deref();
    let ov_extra = overrides.map_or(0, |o| o.extra);
    if let Some(c) = style.cursor.filter(|_| ov_extra & OVERRIDE_CURSOR == 0) {
        sink.set(Interaction::CURSOR, c);
    }
    if let Some(pe) = style.pointer_events.filter(|_| ov_extra & OVERRIDE_POINTER_EVENTS == 0) {
        sink.set(Interaction::POINTER_EVENTS, Some(pe));
    }
    if let Some(e) = ex {
        if let Some(cm) = e.capture_mode.filter(|_| ov_extra & OVERRIDE_CAPTURE_MODE == 0) {
            sink.set(Interaction::CAPTURE_MODE, cm);
        }
        if let Some(ta) = e.touch_action.filter(|_| ov_extra & OVERRIDE_TOUCH_ACTION == 0) {
            sink.set(Interaction::TOUCH_ACTION, ta);
        }
        if let Some(o) = e.hit_outset.filter(|_| ov_extra & OVERRIDE_HIT_OUTSET == 0) {
            sink.set(Interaction::HIT_OUTSET_TOP, o.top);
            sink.set(Interaction::HIT_OUTSET_RIGHT, o.right);
            sink.set(Interaction::HIT_OUTSET_BOTTOM, o.bottom);
            sink.set(Interaction::HIT_OUTSET_LEFT, o.left);
        }
        if let Some(g) = e.is_group.filter(|_| ov_extra & OVERRIDE_IS_GROUP == 0) {
            sink.set(Interaction::IS_GROUP, g);
        }
        if let Some(p) = e.is_peer.filter(|_| ov_extra & OVERRIDE_IS_PEER == 0) {
            sink.set(Interaction::IS_PEER, p);
        }
    }
}

/// Lowers all 17 fields of [`Transform2D`] (2D + 3D + S8 `skew_x`/`skew_y`) into `sink`.
#[inline]
pub(crate) fn lower_transform_scalars(tf: Transform2D, sink: &mut impl StyleWordSink<Transform>) {
    sink.set(Transform::TRANSLATE_X, tf.translate_x);
    sink.set(Transform::TRANSLATE_Y, tf.translate_y);
    sink.set(Transform::SCALE_X, tf.scale_x);
    sink.set(Transform::SCALE_Y, tf.scale_y);
    sink.set(Transform::ROTATE_DEG, tf.rotate_deg);
    sink.set(Transform::ORIGIN_X, tf.origin_x);
    sink.set(Transform::ORIGIN_Y, tf.origin_y);
    sink.set(Transform::ROTATE_X, tf.rotate_x);
    sink.set(Transform::ROTATE_Y, tf.rotate_y);
    sink.set(Transform::TRANSLATE_Z, tf.translate_z);
    sink.set(Transform::PERSPECTIVE, tf.perspective);
    sink.set(Transform::PERSPECTIVE_ORIGIN_X, tf.perspective_origin_x);
    sink.set(Transform::PERSPECTIVE_ORIGIN_Y, tf.perspective_origin_y);
    sink.set(Transform::TRANSFORM_STYLE, tf.transform_style);
    sink.set(Transform::BACKFACE_VISIBILITY, tf.backface_visibility);
    sink.set(Transform::SKEW_X, tf.skew_x);
    sink.set(Transform::SKEW_Y, tf.skew_y);
}

/// Lowers `Responsive::show_on_{widths,env}` into `sink`.
#[inline]
pub(crate) fn lower_responsive_show_on(
    query: MediaQuery,
    sink: &mut impl StyleWordSink<Responsive>,
) {
    let (w, env) = pack_media_query(query);
    sink.set(Responsive::SHOW_ON_WIDTHS, w);
    sink.set(Responsive::SHOW_ON_ENV, env);
}
