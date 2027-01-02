//! Diff-clearing of dropped [`TypedStyle`] properties and tables from `NodeStore` while
//! preserving every standalone fast-lane modifier recorded in [`StyleOverrideMask`].

pub(crate) mod extras;

use nativeview_abi::FlexDirection;
use nativeview_store::{GridLine, Length, NodeId, Rgba, Transaction};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, BorderCornerJoin, BorderStyle, ColorSchemeHint, ContainerType,
    CornerCurve, CornerRadiusMode, CornerShapeKind, Direction, Display, FlexWrap, GridItem,
    GridLayout, JustifyContent, Layout, Overflow, Position, Scroll, Transform, Typography, Visual,
};

use crate::mask::{
    E_ASPECT_RATIO, E_CALC_EXPRS, E_COL_GAP, E_COL_GAP_CALC, E_CONTAINER_TYPE, E_DIRECTION,
    E_DISPLAY, E_FLEX_BASIS, E_GRID_AUTO_COLS, E_GRID_AUTO_FLOW, E_GRID_AUTO_ROWS, E_GRID_COLS,
    E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY, E_GRID_ROWS, E_GRID_ROW_ITEM,
    E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP, E_LAYOUT_TABLE_BITS,
    E_MAR_INLINE_ANY, E_MAR_INLINE_END, E_MAR_INLINE_START, E_ORDER, E_PAD_INLINE_ANY,
    E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_POSITION, E_ROW_GAP, E_ROW_GAP_CALC, L_ALIGN_ITEMS, L_ALIGN_SELF,
    L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT, L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT,
    L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT, L_MAX_WIDTH, L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM,
    L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_WIDTH, OV_X, OV_Y, S_BG, S_BORDER_COLOR,
    S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_BORDER_STYLE, S_BORDER_WIDTH, S_COLOR_SCHEME,
    S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_RADIUS_MODE, S_CORNER_SHAPE, S_FONT_SIZE,
    S_OPACITY, S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_STYLE,
    S_OUTLINE_WIDTH, S_TEXT_COLOR, S_VISUAL_BITS, S_Z_INDEX,
};
use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_BACKGROUND_FILL, OVERRIDE_BORDER_SHAPE, OVERRIDE_BOX_BORDERS,
    OVERRIDE_BOX_SHADOWS, OVERRIDE_CLIP_PATH, OVERRIDE_FLEX_WRAP, OVERRIDE_FONT_FAMILY,
    OVERRIDE_FONT_STYLE, OVERRIDE_FONT_VARIATIONS, OVERRIDE_FONT_WEIGHT, OVERRIDE_LETTER_SPACING,
    OVERRIDE_LINE_HEIGHT, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y,
    OVERRIDE_SCROLL_SNAP_ALIGN, OVERRIDE_SCROLL_SNAP_STOP, OVERRIDE_TEXT_ALIGN,
    OVERRIDE_TEXT_DECORATION, OVERRIDE_TEXT_TRANSFORM, OVERRIDE_USER_SELECT, OVERRIDE_WHITE_SPACE,
};
use crate::TypedStyle;

impl TypedStyle {
    /// Resets fields/tables that were written by `self` but are no longer set in `next` (or all
    /// of them when `next` is `None`), leaving every standalone modifier field masked in
    /// `overrides` untouched.
    pub fn clear_diff_from(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        #[cfg(feature = "origins")]
        let _style = self.gone_from(tx, node);
        self.clear_layout_diff(next, tx, node, overrides);
        self.clear_visual_diff(next, tx, node, overrides);
        self.clear_typography_diff(next, tx, node, overrides);
        self.clear_text_ext_diff(next, tx, node);
        if !self.semantic_colors.is_empty() {
            self.clear_semantic_colors_diff(next, tx, node, overrides);
        }

        let ov_extra = overrides.map_or(0, |o| o.extra);
        if !self.extension.is_empty() {
            self.clear_extensions_diff(next, tx, node, overrides);
        }
        let ex = self.extra.as_deref();
        if self.overflow_axes != 0
            || ex.is_some_and(|e| {
                e.scrollbars.is_some()
                    || e.overscroll_behavior_x.is_some()
                    || e.overscroll_behavior_y.is_some()
                    || e.overflow_anchor.is_some()
                    || e.fading_edge_length.is_some()
                    || e.scroll_snap_axis.is_some()
                    || e.scroll_snap_strictness.is_some()
                    || e.scroll_padding_top.is_some()
                    || e.scroll_padding_right.is_some()
                    || e.scroll_padding_bottom.is_some()
                    || e.scroll_padding_left.is_some()
                    || e.style_rules
                        .as_ref()
                        .is_some_and(|r| r.iter().any(|rule| rule.patch.patch.has_table::<Scroll>()))
            })
        {
            self.clear_scroll_diff(next, tx, node, ov_extra);
        }
        if let Some(e) = ex
            && e.transform.is_some()
            && next.is_none_or(|n| n.transform_value().is_none())
            && overrides.is_none_or(|o| !o.has_transform())
        {
            tx.detach::<Transform>(node);
        }
        if self.cursor.is_some()
            || self.pointer_events.is_some()
            || ex.is_some_and(|e| {
                e.capture_mode.is_some()
                    || e.touch_action.is_some()
                    || e.hit_outset.is_some()
                    || e.is_group.is_some()
                    || e.is_peer.is_some()
            })
        {
            self.clear_interaction_diff(next, tx, node, ov_extra);
        }
        if ex.is_some_and(|e| {
            e.show_on.is_some()
                || e.style_rules.as_ref().is_some_and(|r| !r.is_empty())
                || e.selector_meta.is_some()
                || e.container_name.is_some()
                || e.anchor.is_some()
        }) {
            self.clear_responsive_diff(next, tx, node, overrides, ov_extra);
        }
    }

    fn clear_layout_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_lm = overrides.map_or(0, |o| o.layout.bits());
        let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
        let self_em = self.layout_ext_mask.bits();
        let next_em = next.map_or(0, |n| n.layout_ext_mask.bits());
        let dropped_em = (self_em & !next_em) & !ov_em;

        if (self_em & E_GRID_LAYOUT_ANY) != 0 {
            if (next_em & E_GRID_LAYOUT_ANY) == 0 && (ov_em & E_GRID_LAYOUT_ANY) == 0 {
                tx.detach::<GridLayout>(node);
            } else if (dropped_em & E_GRID_LAYOUT_ANY) != 0 && tx.store().has::<GridLayout>(node) {
                let mut gl = tx.edit::<GridLayout>(node);
                if dropped_em & E_GRID_COLS != 0 { gl = gl.template_columns(None); }
                if dropped_em & E_GRID_ROWS != 0 { gl = gl.template_rows(None); }
                if dropped_em & E_GRID_AUTO_COLS != 0 { gl = gl.auto_columns(None); }
                if dropped_em & E_GRID_AUTO_ROWS != 0 { gl = gl.auto_rows(None); }
                if dropped_em & E_GRID_AUTO_FLOW != 0 {
                    gl = gl.auto_flow(nativeview_tables::tables::GridAutoFlow::Row);
                }
                let _ = gl;
            }
        }
        if (self_em & E_GRID_ITEM_ANY) != 0 {
            if (next_em & E_GRID_ITEM_ANY) == 0 && (ov_em & E_GRID_ITEM_ANY) == 0 {
                tx.detach::<GridItem>(node);
            } else if (dropped_em & E_GRID_ITEM_ANY) != 0 && tx.store().has::<GridItem>(node) {
                let mut gi = tx.edit::<GridItem>(node);
                if dropped_em & E_GRID_COL_ITEM != 0 {
                    gi = gi.column_start(GridLine::Auto).column_end(GridLine::Auto);
                }
                if dropped_em & E_GRID_ROW_ITEM != 0 {
                    gi = gi.row_start(GridLine::Auto).row_end(GridLine::Auto);
                }
                let _ = gi;
            }
        }

        let ov_extra = overrides.map_or(0, |o| o.extra);
        let has_layout_override =
            overrides.is_some_and(StyleOverrideMask::has_any_layout_table_override);
        if self.any_layout() && next.is_none_or(|n| !n.any_layout()) && !has_layout_override {
            tx.detach::<Layout>(node);
            return;
        }
        if !tx.store().has::<Layout>(node) {
            return;
        }
        let next_lm = next.map_or(0, |n| n.layout_mask.bits());
        let dropped = (self.layout_mask.bits() & !next_lm) & !ov_lm;
        let dropped_wrap = (ov_extra & OVERRIDE_FLEX_WRAP == 0)
            && self.flex_wrap.is_some()
            && next.is_none_or(|n| n.flex_wrap.is_none());
        let self_ex = self.extra.as_deref();
        let next_ex = next.and_then(|n| n.extra.as_deref());
        let dropped_snap_align = (ov_extra & OVERRIDE_SCROLL_SNAP_ALIGN == 0)
            && self_ex.is_some_and(|e| e.scroll_snap_align.is_some())
            && next_ex.is_none_or(|n| n.scroll_snap_align.is_none());
        let dropped_snap_stop = (ov_extra & OVERRIDE_SCROLL_SNAP_STOP == 0)
            && self_ex.is_some_and(|e| e.scroll_snap_stop.is_some())
            && next_ex.is_none_or(|n| n.scroll_snap_stop.is_none());
        let dropped_ext = dropped_em & E_LAYOUT_TABLE_BITS;
        let drop_pad_logical = (self_em & E_PAD_INLINE_ANY) != 0
            && (next_em & E_PAD_INLINE_ANY) == 0
            && (ov_em & E_PAD_INLINE_ANY) == 0;
        let drop_mar_logical = (self_em & E_MAR_INLINE_ANY) != 0
            && (next_em & E_MAR_INLINE_ANY) == 0
            && (ov_em & E_MAR_INLINE_ANY) == 0;
        if dropped == 0 && !dropped_wrap && !dropped_snap_align && !dropped_snap_stop && dropped_ext == 0 {
            return;
        }
        let keep_lm = next_lm | ov_lm;
        let keep_em = next_em | ov_em;
        let mut row = tx.edit::<Layout>(node);
        if dropped & L_WIDTH != 0 { row = row.width(Length::AUTO); }
        if dropped & L_HEIGHT != 0 { row = row.height(Length::AUTO); }
        if dropped & L_MIN_WIDTH != 0 { row = row.min_width(Length::AUTO); }
        if dropped & L_MIN_HEIGHT != 0 { row = row.min_height(Length::AUTO); }
        if dropped & L_MAX_WIDTH != 0 { row = row.max_width(Length::AUTO); }
        if dropped & L_MAX_HEIGHT != 0 { row = row.max_height(Length::AUTO); }
        if dropped & L_FLEX_DIR != 0 { row = row.flex_direction(FlexDirection::Column); }
        if dropped & L_JUSTIFY != 0 { row = row.justify_content(JustifyContent::FlexStart); }
        if dropped & L_ALIGN_ITEMS != 0 { row = row.align_items(AlignItems::Stretch); }
        if dropped & L_ALIGN_SELF != 0 { row = row.align_self(AlignSelf::Auto); }
        if dropped & L_FLEX_GROW != 0 { row = row.flex_grow(0.0); }
        if dropped & L_FLEX_SHRINK != 0 { row = row.flex_shrink(1.0); }
        if dropped & L_GAP != 0 {
            if keep_em & (E_ROW_GAP | E_ROW_GAP_CALC) == 0 { row = row.row_gap(Length::AUTO); }
            if keep_em & (E_COL_GAP | E_COL_GAP_CALC) == 0 { row = row.column_gap(Length::AUTO); }
        }
        if dropped & L_PAD_TOP != 0 { row = row.padding_top(Length::ZERO); }
        if dropped & L_PAD_RIGHT != 0 && keep_em & E_PAD_INLINE_END == 0 {
            row = row.padding_right(Length::ZERO);
        }
        if dropped & L_PAD_BOTTOM != 0 { row = row.padding_bottom(Length::ZERO); }
        if dropped & L_PAD_LEFT != 0 && keep_em & E_PAD_INLINE_START == 0 {
            row = row.padding_left(Length::ZERO);
        }
        if dropped & L_MAR_TOP != 0 { row = row.margin_top(Length::ZERO); }
        if dropped & L_MAR_RIGHT != 0 && keep_em & E_MAR_INLINE_END == 0 {
            row = row.margin_right(Length::ZERO);
        }
        if dropped & L_MAR_BOTTOM != 0 { row = row.margin_bottom(Length::ZERO); }
        if dropped & L_MAR_LEFT != 0 && keep_em & E_MAR_INLINE_START == 0 {
            row = row.margin_left(Length::ZERO);
        }
        if dropped_wrap { row = row.flex_wrap(FlexWrap::NoWrap); }
        if dropped_snap_align { row = row.scroll_snap_align(nativeview_tables::tables::ScrollSnapAlign::None); }
        if dropped_snap_stop { row = row.scroll_snap_stop(nativeview_tables::tables::ScrollSnapStop::Normal); }
        if dropped_ext & E_DISPLAY != 0 { row = row.display(Display::Flex); }
        if dropped_ext & E_POSITION != 0 { row = row.position(Position::Static); }
        if dropped_ext & E_FLEX_BASIS != 0 { row = row.flex_basis(Length::AUTO); }
        if dropped_ext & E_INSET_TOP != 0 { row = row.inset_top(Length::AUTO); }
        if dropped_ext & E_INSET_RIGHT != 0 { row = row.inset_right(Length::AUTO); }
        if dropped_ext & E_INSET_BOTTOM != 0 { row = row.inset_bottom(Length::AUTO); }
        if dropped_ext & E_INSET_LEFT != 0 { row = row.inset_left(Length::AUTO); }
        if dropped_ext & E_ASPECT_RATIO != 0 { row = row.aspect_ratio(None); }
        if dropped_ext & E_DIRECTION != 0 { row = row.direction(Direction::Inherit); }
        if dropped_ext & E_PAD_INLINE_START != 0 && keep_lm & L_PAD_LEFT == 0 {
            row = row.padding_left(Length::ZERO);
        }
        if dropped_ext & E_PAD_INLINE_END != 0 && keep_lm & L_PAD_RIGHT == 0 {
            row = row.padding_right(Length::ZERO);
        }
        if drop_pad_logical { row = row.padding_inline_logical(false); }
        if dropped_ext & E_MAR_INLINE_START != 0 && keep_lm & L_MAR_LEFT == 0 {
            row = row.margin_left(Length::ZERO);
        }
        if dropped_ext & E_MAR_INLINE_END != 0 && keep_lm & L_MAR_RIGHT == 0 {
            row = row.margin_right(Length::ZERO);
        }
        if drop_mar_logical { row = row.margin_inline_logical(false); }
        if dropped_ext & (E_COL_GAP | E_COL_GAP_CALC) != 0
            && keep_lm & L_GAP == 0
            && keep_em & (E_COL_GAP | E_COL_GAP_CALC) == 0
        {
            row = row.column_gap(Length::AUTO);
        }
        if dropped_ext & (E_ROW_GAP | E_ROW_GAP_CALC) != 0
            && keep_lm & L_GAP == 0
            && keep_em & (E_ROW_GAP | E_ROW_GAP_CALC) == 0
        {
            row = row.row_gap(Length::AUTO);
        }
        if dropped_ext & E_CONTAINER_TYPE != 0 {
            row = row.container_type(ContainerType::Normal);
        }
        if dropped_ext & E_ORDER != 0 {
            row = row.order(0);
        }
        if dropped_ext & E_PAD_PHYS_X != 0 {
            row = row.padding_phys_left(0.0).padding_phys_right(0.0);
        }
        if dropped_ext & E_CALC_EXPRS != 0 {
            row = row.calc_exprs(None);
        }
        let _ = row;
    }

    fn clear_visual_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let has_visual_override =
            overrides.is_some_and(StyleOverrideMask::has_any_visual_table_override);
        if self.any_visual() && next.is_none_or(|n| !n.any_visual()) && !has_visual_override {
            tx.detach::<Visual>(node);
            return;
        }
        if !tx.store().has::<Visual>(node) {
            return;
        }
        let next_vm = next.map_or(0, |n| n.style_mask.bits() & S_VISUAL_BITS);
        let dropped = ((self.style_mask.bits() & S_VISUAL_BITS) & !next_vm) & !ov_sm;
        let ov_axes = (u8::from(ov_extra & OVERRIDE_OVERFLOW_X != 0) * OV_X)
            | (u8::from(ov_extra & OVERRIDE_OVERFLOW_Y != 0) * OV_Y);
        let next_ov = next.map_or(0, |n| n.overflow_axes);
        let dropped_ov = (self.overflow_axes & !next_ov) & !ov_axes;
        let ex = self.extra.as_deref();
        let next_ex = next.and_then(|n| n.extra.as_deref());
        let drop_shadows = (ov_extra & OVERRIDE_BOX_SHADOWS == 0)
            && ex.is_some_and(|e| e.box_shadows.is_some())
            && next_ex.is_none_or(|n| n.box_shadows.is_none());
        let drop_fill = (ov_sm & S_BG == 0)
            && (ov_extra & OVERRIDE_BACKGROUND_FILL == 0)
            && ex.is_some_and(|e| e.background_fill.is_some())
            && next_ex.is_none_or(|n| n.background_fill.is_none());
        let drop_clip = (ov_extra & OVERRIDE_CLIP_PATH == 0)
            && ex.is_some_and(|e| e.clip_path.is_some())
            && next_ex.is_none_or(|n| n.clip_path.is_none());
        let drop_border_shape = (ov_extra & OVERRIDE_BORDER_SHAPE == 0)
            && ex.is_some_and(|e| e.border_shape.is_some())
            && next_ex.is_none_or(|n| n.border_shape.is_none());
        let drop_box_borders = (ov_extra & OVERRIDE_BOX_BORDERS == 0)
            && ex.is_some_and(|e| e.box_borders.is_some())
            && next_ex.is_none_or(|n| n.box_borders.is_none());
        let drop_filter = ex.is_some_and(|e| e.filter.is_some())
            && next_ex.is_none_or(|n| n.filter.is_none());
        let drop_backdrop = ex.is_some_and(|e| e.backdrop_filter.is_some())
            && next_ex.is_none_or(|n| n.backdrop_filter.is_none());
        let drop_vis = self.visibility.is_some() && next.is_none_or(|n| n.visibility.is_none());
        let drop_iso = ex.is_some_and(|e| e.isolation.is_some())
            && next_ex.is_none_or(|n| n.isolation.is_none());
        let drop_blend = (ov_extra & crate::mask::OVERRIDE_MIX_BLEND_MODE == 0)
            && ex.is_some_and(|e| e.mix_blend_mode.is_some())
            && next_ex.is_none_or(|n| n.mix_blend_mode.is_none());
        let drop_mask = (ov_extra & crate::mask::OVERRIDE_MASK_IMAGE == 0)
            && ex.is_some_and(|e| e.mask_image.is_some())
            && next_ex.is_none_or(|n| n.mask_image.is_none());
        if dropped == 0
            && dropped_ov == 0
            && !drop_shadows
            && !drop_fill
            && !drop_clip
            && !drop_border_shape
            && !drop_box_borders
            && !drop_filter
            && !drop_backdrop
            && !drop_vis
            && !drop_iso
            && !drop_blend
            && !drop_mask
        {
            return;
        }
        let mut vis = tx.edit::<Visual>(node);
        if dropped & S_BG != 0 { vis = vis.background(Rgba::TRANSPARENT); }
        if dropped & S_BORDER_COLOR != 0 { vis = vis.border_color(Rgba::TRANSPARENT); }
        if dropped & S_BORDER_WIDTH != 0 { vis = vis.border_width(0.0); }
        if dropped & S_BORDER_RADIUS != 0 { vis = vis.border_radius(0.0); }
        if dropped & S_CORNER_CURVE != 0 { vis = vis.corner_curve(CornerCurve::Circular); }
        if dropped & S_CORNER_SHAPE != 0 { vis = vis.corner_shape(CornerShapeKind::Round); }
        if dropped & S_BORDER_STYLE != 0 { vis = vis.border_style(BorderStyle::Solid); }
        if dropped & S_OUTLINE_STYLE != 0 { vis = vis.outline_style(BorderStyle::Solid); }
        if dropped & S_CORNERS_LOGICAL != 0 { vis = vis.corners_logical(false); }
        if dropped & S_CORNER_RADIUS_MODE != 0 {
            vis = vis.corner_radius_mode(CornerRadiusMode::Explicit);
        }
        if dropped & S_BORDER_CORNER_JOIN != 0 {
            vis = vis.border_corner_join(BorderCornerJoin::FlatClip);
        }
        if dropped & S_COLOR_SCHEME != 0 { vis = vis.color_scheme(ColorSchemeHint::Auto); }
        if dropped & S_OUTLINE_COLOR != 0 { vis = vis.outline_color(Rgba::TRANSPARENT); }
        if dropped & S_OUTLINE_WIDTH != 0 { vis = vis.outline_width(0.0); }
        if dropped & S_OUTLINE_OFFSET != 0 { vis = vis.outline_offset(0.0); }
        if dropped & S_OPACITY != 0 { vis = vis.opacity(1.0); }
        if dropped & S_Z_INDEX != 0 { vis = vis.z_index(None); }
        if dropped_ov & OV_X != 0 { vis = vis.overflow_x(Overflow::Visible); }
        if dropped_ov & OV_Y != 0 { vis = vis.overflow_y(Overflow::Visible); }
        if drop_shadows { vis = vis.box_shadows(None); }
        if drop_fill { vis = vis.background_fill(None); }
        if drop_clip { vis = vis.clip_path(None); }
        if drop_border_shape { vis = vis.border_shape(None); }
        if drop_box_borders { vis = vis.box_borders(None); }
        if drop_filter { vis = vis.filter(None); }
        if drop_backdrop { vis = vis.backdrop_filter(None); }
        if drop_vis { vis = vis.visibility(nativeview_tables::tables::Visibility::Inherit); }
        if drop_iso { vis = vis.isolation(nativeview_tables::tables::Isolation::Auto); }
        if drop_blend { vis = vis.mix_blend_mode(nativeview_tables::tables::BlendMode::Normal); }
        if drop_mask { vis = vis.mask_image(None); }
        let _ = vis;
    }

    fn clear_typography_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let has_typo_override =
            overrides.is_some_and(StyleOverrideMask::has_any_typography_table_override);
        if self.any_typography()
            && next.is_none_or(|n| !n.any_typography())
            && !has_typo_override
        {
            tx.detach::<Typography>(node);
            return;
        }
        if !tx.store().has::<Typography>(node) {
            return;
        }
        let next_sm = next.map_or(0, |n| n.style_mask.bits());
        let dropped_color = (self.style_mask.bits() & S_TEXT_COLOR != 0)
            && (next_sm & S_TEXT_COLOR == 0)
            && (ov_sm & S_TEXT_COLOR == 0);
        let dropped_size = (self.style_mask.bits() & S_FONT_SIZE != 0)
            && (next_sm & S_FONT_SIZE == 0)
            && (ov_sm & S_FONT_SIZE == 0);
        let ex = self.extra.as_deref();
        let next_ex = next.and_then(|n| n.extra.as_deref());
        let drop_ff = (ov_extra & OVERRIDE_FONT_FAMILY == 0)
            && ex.is_some_and(|e| e.font_family.is_some())
            && next_ex.is_none_or(|n| n.font_family.is_none());
        let drop_lh = (ov_extra & OVERRIDE_LINE_HEIGHT == 0)
            && self.line_height.is_some()
            && next.is_none_or(|n| n.line_height.is_none());
        let drop_ls = (ov_extra & OVERRIDE_LETTER_SPACING == 0)
            && self.letter_spacing.is_some()
            && next.is_none_or(|n| n.letter_spacing.is_none());
        let drop_fw = (ov_extra & OVERRIDE_FONT_WEIGHT == 0)
            && self.font_weight.is_some()
            && next.is_none_or(|n| n.font_weight.is_none());
        let drop_fs = (ov_extra & OVERRIDE_FONT_STYLE == 0)
            && self.font_style.is_some()
            && next.is_none_or(|n| n.font_style.is_none());
        let drop_ta = (ov_extra & OVERRIDE_TEXT_ALIGN == 0)
            && self.text_align.is_some()
            && next.is_none_or(|n| n.text_align.is_none());
        let drop_ws = (ov_extra & OVERRIDE_WHITE_SPACE == 0)
            && self.white_space.is_some()
            && next.is_none_or(|n| n.white_space.is_none());
        let drop_ow = (ov_extra & OVERRIDE_OVERFLOW_WRAP == 0)
            && self.overflow_wrap.is_some()
            && next.is_none_or(|n| n.overflow_wrap.is_none());
        let drop_td = (ov_extra & OVERRIDE_TEXT_DECORATION == 0)
            && self.text_decoration.is_some()
            && next.is_none_or(|n| n.text_decoration.is_none());
        let drop_tt = (ov_extra & OVERRIDE_TEXT_TRANSFORM == 0)
            && self.text_transform.is_some()
            && next.is_none_or(|n| n.text_transform.is_none());
        let drop_us = (ov_extra & OVERRIDE_USER_SELECT == 0)
            && self.user_select.is_some()
            && next.is_none_or(|n| n.user_select.is_none());
        let drop_fv = (ov_extra & OVERRIDE_FONT_VARIATIONS == 0)
            && ex.is_some_and(|e| e.font_variations.is_some())
            && next_ex.is_none_or(|n| n.font_variations.is_none());
        if !(dropped_color
            || dropped_size
            || drop_ff
            || drop_lh
            || drop_ls
            || drop_fw
            || drop_fs
            || drop_ta
            || drop_ws
            || drop_ow
            || drop_td
            || drop_tt
            || drop_us
            || drop_fv)
        {
            return;
        }
        let mut typo = tx.edit::<Typography>(node);
        if dropped_color { typo = typo.clear_color(); }
        if dropped_size { typo = typo.clear_font_size(); }
        if drop_ff { typo = typo.clear_font_family(); }
        if drop_lh { typo = typo.clear_line_height(); }
        if drop_ls { typo = typo.clear_letter_spacing(); }
        if drop_fw { typo = typo.clear_font_weight(); }
        if drop_fs { typo = typo.clear_font_style(); }
        if drop_ta { typo = typo.clear_text_align(); }
        if drop_ws { typo = typo.clear_white_space(); }
        if drop_ow { typo = typo.clear_overflow_wrap(); }
        if drop_td { typo = typo.clear_text_decoration(); }
        if drop_tt { typo = typo.clear_text_transform(); }
        if drop_us { typo = typo.clear_user_select(); }
        if drop_fv { typo = typo.clear_font_variations(); }
        let _ = typo;
    }
}
