//! Direct [`TypedStyle`] application onto `NodeStore` word tables with O(1) [`StyleOverrideMask`]
//! masking and zero-clone `Option<&R>` resource setters.

use std::sync::Arc;

use nativeview_store::{Length, NodeId, Rgba, Transaction};
use nativeview_tables::container::{ContainerRule, ContainerRules};
use nativeview_tables::dim_to_length;
use nativeview_tables::interaction::StateStyleRule;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::media::ResponsiveRule;
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadows, Direction, GridItem, GridLayout, GridTracks, Interaction,
    Layout, Overflow, Responsive, ResponsiveRules, Scroll, ScrollAxes, StateRules, Transform,
    Typography, Visual,
};

use crate::pending_patch::{commit_staged_rules, staged_rules_unchanged};
use crate::mask::{
    E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION, E_DISPLAY, E_FLEX_BASIS, E_GRID_COLS,
    E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY, E_GRID_ROWS, E_GRID_ROW_ITEM,
    E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP, E_LAYOUT_TABLE_BITS,
    E_MAR_INLINE_END, E_MAR_INLINE_START, E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X,
    E_POSITION,
    E_ROW_GAP, L_ALIGN_ITEMS, L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP,
    L_HEIGHT, L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT,
    L_MAX_WIDTH, L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP,
    L_WIDTH, OV_X, OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_WIDTH, S_COLOR_SCHEME,
    S_CORNER_CURVE,
    S_FONT_SIZE, S_OPACITY, S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_WIDTH, S_TEXT_COLOR,
    S_TYPO_BITS, S_VISUAL_BITS, S_Z_INDEX,
};
use crate::override_mask::{
    StyleOverrideMask, OVERRIDE_BACKGROUND_FILL, OVERRIDE_BORDER_SHAPE, OVERRIDE_BOX_SHADOWS,
    OVERRIDE_CAPTURE_MODE, OVERRIDE_CLIP_PATH, OVERRIDE_CONTAINER_RULES, OVERRIDE_CURSOR,
    OVERRIDE_FADING_EDGE_LENGTH, OVERRIDE_FLEX_WRAP, OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE,
    OVERRIDE_FONT_VARIATIONS, OVERRIDE_FONT_WEIGHT, OVERRIDE_IS_GROUP, OVERRIDE_LETTER_SPACING,
    OVERRIDE_LINE_HEIGHT, OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X,
    OVERRIDE_OVERFLOW_Y, OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS,
    OVERRIDE_RESPONSIVE, OVERRIDE_STATE_RULES, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION,
    OVERRIDE_TEXT_TRANSFORM, OVERRIDE_TOUCH_ACTION, OVERRIDE_USER_SELECT, OVERRIDE_WHITE_SPACE,
};
use crate::{pack_media_query, TypedStyle};

impl TypedStyle {
    /// Writes only the `{Layout, Visual, Typography}` tables selected by `layers` into `node`
    /// without touching unselected style tables, overridden fields, or unrelated tables.
    pub fn apply_style_layers_to_tx(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_style_layers_with_prev(None, None, tx, node, layers, overrides);
    }

    fn apply_style_layers_with_prev(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if layers & nativeview_tables::STYLE_LAYER_LAYOUT != 0 {
            self.apply_layout_layer(tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_VISUAL != 0 {
            self.apply_visual_layer(prev, prev_overrides, tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_TYPOGRAPHY != 0 {
            self.apply_typography_layer(prev, prev_overrides, tx, node, overrides);
        }
        if layers & (nativeview_tables::STYLE_LAYER_VISUAL | nativeview_tables::STYLE_LAYER_TYPOGRAPHY)
            != 0
        {
            self.apply_semantic_colors_layer(tx, node, overrides);
        }
    }

    fn apply_layout_layer(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_lm = overrides.map_or(0, |o| o.layout.bits());
        let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
        let ov_extra = overrides.map_or(0, |o| o.extra);

        let mut lm = self.layout_mask.bits() & !ov_lm;
        if ov_em & E_PAD_INLINE_START != 0 { lm &= !L_PAD_LEFT; }
        if ov_em & E_PAD_INLINE_END != 0 { lm &= !L_PAD_RIGHT; }
        if ov_em & E_MAR_INLINE_START != 0 { lm &= !L_MAR_LEFT; }
        if ov_em & E_MAR_INLINE_END != 0 { lm &= !L_MAR_RIGHT; }
        if (ov_em & (E_ROW_GAP | E_COL_GAP)) == (E_ROW_GAP | E_COL_GAP) {
            lm &= !L_GAP;
        }
        let write_wrap = self.flex_wrap.filter(|_| ov_extra & OVERRIDE_FLEX_WRAP == 0);
        if lm != 0 || write_wrap.is_some() {
            let l = &self.layout;
            let mut row = tx.edit::<Layout>(node);
            if lm & L_WIDTH != 0 { row = row.width(dim_to_length(l.width)); }
            if lm & L_HEIGHT != 0 { row = row.height(dim_to_length(l.height)); }
            if lm & L_MIN_WIDTH != 0 { row = row.min_width(dim_to_length(l.min_width)); }
            if lm & L_MIN_HEIGHT != 0 { row = row.min_height(dim_to_length(l.min_height)); }
            if lm & L_MAX_WIDTH != 0 { row = row.max_width(dim_to_length(l.max_width)); }
            if lm & L_MAX_HEIGHT != 0 { row = row.max_height(dim_to_length(l.max_height)); }
            if lm & L_FLEX_DIR != 0 { row = row.flex_direction(l.flex_direction); }
            if lm & L_JUSTIFY != 0 { row = row.justify_content(l.justify_content.into()); }
            if lm & L_ALIGN_ITEMS != 0 { row = row.align_items(l.align_items.into()); }
            if lm & L_ALIGN_SELF != 0 { row = row.align_self(l.align_self); }
            if lm & L_FLEX_GROW != 0 { row = row.flex_grow(l.flex_grow); }
            if lm & L_FLEX_SHRINK != 0 { row = row.flex_shrink(l.flex_shrink); }
            if lm & L_GAP != 0 {
                let g = Length::points(l.gap);
                if ov_em & E_ROW_GAP == 0 { row = row.row_gap(g); }
                if ov_em & E_COL_GAP == 0 { row = row.column_gap(g); }
            }
            if lm & L_PAD_TOP != 0 { row = row.padding_top(Length::points(l.padding.top)); }
            if lm & L_PAD_RIGHT != 0 { row = row.padding_right(Length::points(l.padding.right)); }
            if lm & L_PAD_BOTTOM != 0 { row = row.padding_bottom(Length::points(l.padding.bottom)); }
            if lm & L_PAD_LEFT != 0 { row = row.padding_left(Length::points(l.padding.left)); }
            if lm & L_MAR_TOP != 0 { row = row.margin_top(Length::points(l.margin.top)); }
            if lm & L_MAR_RIGHT != 0 { row = row.margin_right(Length::points(l.margin.right)); }
            if lm & L_MAR_BOTTOM != 0 { row = row.margin_bottom(Length::points(l.margin.bottom)); }
            if lm & L_MAR_LEFT != 0 { row = row.margin_left(Length::points(l.margin.left)); }
            if let Some(fw) = write_wrap { row = row.flex_wrap(fw); }
            let _ = row;
        }

        let mut em = (self.layout_ext_mask.bits() & E_LAYOUT_TABLE_BITS) & !ov_em;
        if ov_lm & L_PAD_LEFT != 0 { em &= !E_PAD_INLINE_START; }
        if ov_lm & L_PAD_RIGHT != 0 { em &= !E_PAD_INLINE_END; }
        if ov_lm & L_MAR_LEFT != 0 { em &= !E_MAR_INLINE_START; }
        if ov_lm & L_MAR_RIGHT != 0 { em &= !E_MAR_INLINE_END; }
        if ov_lm & L_GAP != 0 { em &= !(E_COL_GAP | E_ROW_GAP); }
        if em != 0
            && let Some(ref ext) = self.layout_ext
        {
            let mut row = tx.edit::<Layout>(node);
            if em & E_DISPLAY != 0 { row = row.display(ext.display); }
            if em & E_POSITION != 0 { row = row.position(ext.position); }
            if em & E_FLEX_BASIS != 0 { row = row.flex_basis(dim_to_length(ext.flex_basis)); }
            if em & E_INSET_TOP != 0 { row = row.inset_top(dim_to_length(ext.insets.top)); }
            if em & E_INSET_RIGHT != 0 { row = row.inset_right(dim_to_length(ext.insets.right)); }
            if em & E_INSET_BOTTOM != 0 { row = row.inset_bottom(dim_to_length(ext.insets.bottom)); }
            if em & E_INSET_LEFT != 0 { row = row.inset_left(dim_to_length(ext.insets.left)); }
            if em & E_ASPECT_RATIO != 0 && let Some(ar) = ext.aspect_ratio {
                row = row.aspect_ratio(Some(ar));
            }
            if em & E_DIRECTION != 0 && let Some(dir) = ext.direction {
                row = row.direction(match dir {
                    LayoutDirection::Ltr => Direction::Ltr,
                    LayoutDirection::Rtl => Direction::Rtl,
                });
            }
            let pad_start = (em & E_PAD_INLINE_START != 0)
                .then_some(ext.padding_inline.start)
                .flatten();
            let pad_end = (em & E_PAD_INLINE_END != 0)
                .then_some(ext.padding_inline.end)
                .flatten();
            if pad_start.is_some() || pad_end.is_some() {
                row = row.padding_inline_logical(true);
                if let Some(v) = pad_start { row = row.padding_left(Length::points(v)); }
                if let Some(v) = pad_end { row = row.padding_right(Length::points(v)); }
            }
            let mar_start = (em & E_MAR_INLINE_START != 0)
                .then_some(ext.margin_inline.start)
                .flatten();
            let mar_end = (em & E_MAR_INLINE_END != 0)
                .then_some(ext.margin_inline.end)
                .flatten();
            if mar_start.is_some() || mar_end.is_some() {
                row = row.margin_inline_logical(true);
                if let Some(v) = mar_start { row = row.margin_left(Length::points(v)); }
                if let Some(v) = mar_end { row = row.margin_right(Length::points(v)); }
            }
            if let Some(ref g) = ext.grid {
                if em & E_COL_GAP != 0 && let Some(cg) = g.column_gap {
                    row = row.column_gap(Length::points(cg));
                }
                if em & E_ROW_GAP != 0 && let Some(rg) = g.row_gap {
                    row = row.row_gap(Length::points(rg));
                }
            }
            if em & E_CONTAINER_TYPE != 0 { row = row.container_type(ext.container_type); }
            if em & E_PAD_PHYS_X != 0 {
                if ov_lm & L_PAD_LEFT == 0 { row = row.padding_phys_left(ext.padding_phys_x.0); }
                if ov_lm & L_PAD_RIGHT == 0 { row = row.padding_phys_right(ext.padding_phys_x.1); }
            }
            let _ = row;
        }
    }

    fn apply_visual_layer(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_sm = prev_overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);

        let vm = (self.style_mask.bits() & S_VISUAL_BITS) & !ov_sm;
        if vm != 0 {
            let s = &self.style;
            let mut vis = tx.edit::<Visual>(node);
            if vm & S_BG != 0 { vis = vis.background(Rgba::from(s.background)); }
            if vm & S_BORDER_COLOR != 0 { vis = vis.border_color(Rgba::from(s.border_color)); }
            if vm & S_BORDER_WIDTH != 0 { vis = vis.border_width(s.border_width); }
            if vm & S_BORDER_RADIUS != 0 { vis = vis.border_radius(s.border_radius); }
            if vm & S_CORNER_CURVE != 0 { vis = vis.corner_curve(s.corner_curve); }
            if vm & S_COLOR_SCHEME != 0 { vis = vis.color_scheme(s.color_scheme); }
            if vm & S_OUTLINE_COLOR != 0 { vis = vis.outline_color(Rgba::from(s.outline_color)); }
            if vm & S_OUTLINE_WIDTH != 0 { vis = vis.outline_width(s.outline_width); }
            if vm & S_OUTLINE_OFFSET != 0 { vis = vis.outline_offset(s.outline_offset); }
            if vm & S_OPACITY != 0 { vis = vis.opacity(s.opacity); }
            if vm & S_Z_INDEX != 0 { vis = vis.z_index(s.z_index.map(|z| z.0)); }
            let _ = vis;
        }
        if (ov_extra & OVERRIDE_BOX_SHADOWS == 0)
            && let Some(ref shadows) = self.box_shadows
        {
            let prev_masked = prev_ov_extra & OVERRIDE_BOX_SHADOWS != 0;
            if prev_masked || !prev.is_some_and(|p| arc_slice_eq(p.box_shadows.as_ref(), shadows)) {
                let bs = (!shadows.is_empty()).then(|| BoxShadows(Arc::clone(shadows)));
                tx.edit::<Visual>(node).box_shadows(bs.as_ref());
            }
        }
        let ov_axes = (u8::from(ov_extra & OVERRIDE_OVERFLOW_X != 0) * OV_X)
            | (u8::from(ov_extra & OVERRIDE_OVERFLOW_Y != 0) * OV_Y);
        let axes = self.overflow_axes & !ov_axes;
        if axes != 0
            && let Some((ox, oy)) = self.overflow
        {
            let mut vis = tx.edit::<Visual>(node);
            if axes & OV_X != 0 { vis = vis.overflow_x(ox); }
            if axes & OV_Y != 0 { vis = vis.overflow_y(oy); }
            let _ = vis;
        }
        if let Some((ox, oy, blur, color)) = self.drop_shadow
            && !prev.is_some_and(|p| p.drop_shadow == Some((ox, oy, blur, color)))
        {
            tx.edit::<nativeview_tables::tables::DropShadow>(node)
                .offset_x(ox)
                .offset_y(oy)
                .blur_radius(blur)
                .color(Rgba::from(color));
        }
        if let Some(pat) = self.background_pattern
            && !prev.is_some_and(|p| p.background_pattern == Some(pat))
        {
            tx.edit::<nativeview_tables::tables::BackgroundPattern>(node)
                .kind(pat.kind)
                .color(Rgba::from(pat.color))
                .spacing(pat.spacing)
                .stroke(pat.stroke)
                .angle_deg(pat.angle_deg)
                .center_x(pat.center_x)
                .center_y(pat.center_y)
                .mask_angle_deg(pat.mask_angle_deg)
                .mask_start(pat.mask_start)
                .mask_end(pat.mask_end);
        }
        if let Some((blur, sat)) = self.backdrop_filter
            && !prev.is_some_and(|p| p.backdrop_filter == Some((blur, sat)))
        {
            tx.edit::<nativeview_tables::tables::BackdropFilter>(node)
                .blur_radius(blur)
                .saturate(sat);
        }
        if (ov_sm & S_BG == 0)
            && (ov_extra & OVERRIDE_BACKGROUND_FILL == 0)
            && let Some(ref fill) = self.background_fill
        {
            let prev_masked =
                (prev_ov_sm & S_BG != 0) || (prev_ov_extra & OVERRIDE_BACKGROUND_FILL != 0);
            if prev_masked || !prev.is_some_and(|p| p.background_fill.as_ref() == Some(fill)) {
                tx.edit::<Visual>(node)
                    .background_fill(Some(&BackgroundFillRes(fill.clone())));
            }
        }
        if (ov_extra & OVERRIDE_CLIP_PATH == 0)
            && let Some(ref shape) = self.clip_path
            && ((prev_ov_extra & OVERRIDE_CLIP_PATH != 0)
                || !prev.is_some_and(|p| p.clip_path.as_ref() == Some(shape)))
        {
            let res = (!shape.is_none()).then(|| BoxShapeRes(shape.clone()));
            tx.edit::<Visual>(node).clip_path(res.as_ref());
        }
        if (ov_extra & OVERRIDE_BORDER_SHAPE == 0)
            && let Some(ref shape) = self.border_shape
            && ((prev_ov_extra & OVERRIDE_BORDER_SHAPE != 0)
                || !prev.is_some_and(|p| p.border_shape.as_ref() == Some(shape)))
        {
            let res = (!shape.is_none()).then(|| BoxShapeRes(shape.clone()));
            tx.edit::<Visual>(node).border_shape(res.as_ref());
        }
        if let Some(v) = self.visibility { tx.edit::<Visual>(node).visibility(v); }
        if let Some(iso) = self.isolation { tx.edit::<Visual>(node).isolation(iso); }
    }

    fn apply_typography_layer(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);
        let tm = (self.style_mask.bits() & S_TYPO_BITS) & !ov_sm;
        let write_ff = (ov_extra & OVERRIDE_FONT_FAMILY == 0)
            .then_some(self.font_family.as_ref())
            .flatten()
            .filter(|ff| {
                (prev_ov_extra & OVERRIDE_FONT_FAMILY != 0)
                    || !prev.is_some_and(|p| p.font_family.as_ref() == Some(*ff))
            });
        let write_lh = self.line_height.filter(|_| ov_extra & OVERRIDE_LINE_HEIGHT == 0);
        let write_ls = self.letter_spacing.filter(|_| ov_extra & OVERRIDE_LETTER_SPACING == 0);
        let write_fw = self.font_weight.filter(|_| ov_extra & OVERRIDE_FONT_WEIGHT == 0);
        let write_fs = self.font_style.filter(|_| ov_extra & OVERRIDE_FONT_STYLE == 0);
        let write_ta = self.text_align.filter(|_| ov_extra & OVERRIDE_TEXT_ALIGN == 0);
        let write_ws = self.white_space.filter(|_| ov_extra & OVERRIDE_WHITE_SPACE == 0);
        let write_ow = self.overflow_wrap.filter(|_| ov_extra & OVERRIDE_OVERFLOW_WRAP == 0);
        let write_td = self.text_decoration.filter(|_| ov_extra & OVERRIDE_TEXT_DECORATION == 0);
        let write_tt = self.text_transform.filter(|_| ov_extra & OVERRIDE_TEXT_TRANSFORM == 0);
        let write_us = self.user_select.filter(|_| ov_extra & OVERRIDE_USER_SELECT == 0);
        let write_fv = (ov_extra & OVERRIDE_FONT_VARIATIONS == 0)
            .then_some(self.font_variations.as_ref())
            .flatten()
            .filter(|fv| (prev_ov_extra & OVERRIDE_FONT_VARIATIONS != 0) || !prev.is_some_and(|p| p.font_variations.as_ref() == Some(*fv)));
        if tm == 0 && write_ff.is_none() && write_lh.is_none() && write_ls.is_none()
            && write_fw.is_none() && write_fs.is_none() && write_ta.is_none()
            && write_ws.is_none() && write_ow.is_none() && write_td.is_none()
            && write_tt.is_none() && write_us.is_none() && write_fv.is_none()
        { return; }
        let mut typo = tx.edit::<Typography>(node);
        if tm & S_TEXT_COLOR != 0 { typo = typo.color(Rgba::from(self.style.text_color)); }
        if tm & S_FONT_SIZE != 0 { typo = typo.font_size(self.style.font_size); }
        if let Some(ff) = write_ff { typo = typo.font_family(ff); }
        if let Some(lh) = write_lh { typo = typo.line_height(lh); }
        if let Some(ls) = write_ls { typo = typo.letter_spacing(ls); }
        if let Some(w) = write_fw { typo = typo.font_weight(w); }
        if let Some(fs) = write_fs { typo = typo.font_style(fs); }
        if let Some(align) = write_ta { typo = typo.text_align(align); }
        if let Some(ws) = write_ws { typo = typo.white_space(ws); }
        if let Some(ow) = write_ow { typo = typo.overflow_wrap(ow); }
        if let Some(td) = write_td { typo = typo.text_decoration(td); }
        if let Some(tt) = write_tt { typo = typo.text_transform(tt); }
        if let Some(us) = write_us { typo = typo.user_select(us); }
        if let Some(fv) = write_fv {
            typo = typo.font_variations((!fv.is_empty()).then_some(fv));
        }
        let _ = typo;
    }

    /// Writes this [`TypedStyle`] directly into `node`'s `NodeStore` word tables with zero CSS
    /// string parsing.
    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.apply_to_tx_with_prev_and_overrides(None, None, tx, node, None);
    }

    /// Writes this [`TypedStyle`] into `node`, skipping heap-backed resource reallocations
    /// (`GridTracks`, `BackgroundFill`, `StateRules`, `ResponsiveRules`, `ContainerRules`) that are
    /// unchanged from `prev`, and masking out every standalone fast-lane override in `overrides`.
    ///
    /// If any override bit was cleared since `prev` was applied, call
    /// [`Self::apply_to_tx_with_prev_and_overrides`] with the previous override mask so newly
    /// unmasked resources and extensions are rewritten even when `self == prev`.
    #[inline]
    pub fn apply_to_tx_with_prev(
        &self,
        prev: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_to_tx_with_prev_and_overrides(prev, None, tx, node, overrides);
    }

    /// Full diff-apply contract accepting both `prev` and `prev_overrides` so newly unmasked
    /// `GridLayout`, `StyleExtension`, and resource fields are rewritten even when `self == prev`.
    pub fn apply_to_tx_with_prev_and_overrides(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_style_layers_with_prev(
            prev,
            prev_overrides,
            tx,
            node,
            nativeview_tables::STYLE_LAYER_ALL,
            overrides,
        );

        let ov_em = overrides.map_or(0, |o| o.layout_ext.bits());
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_em = prev_overrides.map_or(0, |o| o.layout_ext.bits());
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);
        let em = self.layout_ext_mask.bits() & !ov_em;
        if let Some(ref ext) = self.layout_ext {
            if (em & E_GRID_LAYOUT_ANY) != 0
                && let Some(ref g) = ext.grid
            {
                let same_ext_arc = prev
                    .and_then(|p| p.layout_ext.as_ref())
                    .is_some_and(|pe| Arc::ptr_eq(pe, ext));
                let prev_grid = if same_ext_arc {
                    Some(g.as_ref())
                } else {
                    prev.and_then(|p| p.layout_ext.as_deref())
                        .and_then(|e| e.grid.as_deref())
                };
                let prev_applied_em = prev.map_or(0, |p| p.layout_ext_mask.bits()) & !prev_ov_em;
                let write_cols = (em & E_GRID_COLS) != 0
                    && !((prev_applied_em & E_GRID_COLS) != 0
                        && (same_ext_arc
                            || prev_grid
                                .is_some_and(|pg| pg.template_columns == g.template_columns)));
                let write_rows = (em & E_GRID_ROWS) != 0
                    && !((prev_applied_em & E_GRID_ROWS) != 0
                        && (same_ext_arc
                            || prev_grid.is_some_and(|pg| pg.template_rows == g.template_rows)));
                if write_cols || write_rows {
                    let mut gl = tx.edit::<GridLayout>(node);
                    if write_cols {
                        let cols = (!g.template_columns.is_empty())
                            .then(|| GridTracks(g.template_columns.clone().into()));
                        gl = gl.template_columns(cols.as_ref());
                    }
                    if write_rows {
                        let rows = (!g.template_rows.is_empty())
                            .then(|| GridTracks(g.template_rows.clone().into()));
                        gl = gl.template_rows(rows.as_ref());
                    }
                    let _ = gl;
                }
            }
            if (em & E_GRID_ITEM_ANY) != 0 {
                let mut gi = tx.edit::<GridItem>(node);
                if em & E_GRID_COL_ITEM != 0 {
                    gi = gi
                        .column_start(ext.grid_item.column.start)
                        .column_end(ext.grid_item.column.end);
                }
                if em & E_GRID_ROW_ITEM != 0 {
                    gi = gi
                        .row_start(ext.grid_item.row.start)
                        .row_end(ext.grid_item.row.end);
                }
                let _ = gi;
            }
        }

        let write_ox = self.overscroll_behavior_x.filter(|_| ov_extra & OVERRIDE_OVERSCROLL_X == 0);
        let write_oy = self.overscroll_behavior_y.filter(|_| ov_extra & OVERRIDE_OVERSCROLL_Y == 0);
        let write_oa = self.overflow_anchor.filter(|_| ov_extra & OVERRIDE_OVERFLOW_ANCHOR == 0);
        let write_fe = self.fading_edge_length.filter(|_| ov_extra & OVERRIDE_FADING_EDGE_LENGTH == 0);
        if write_ox.is_some() || write_oy.is_some() || write_oa.is_some() || write_fe.is_some() {
            let derived_axes = (!tx.store().has::<Scroll>(node)).then(|| {
                tx.store().try_row::<Visual>(node).and_then(|v| {
                    let sx = matches!(v.overflow_x(), Overflow::Scroll | Overflow::Auto);
                    let sy = matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto);
                    match (sx, sy) {
                        (true, true) => Some(ScrollAxes::Both),
                        (true, false) => Some(ScrollAxes::Horizontal),
                        (false, true) => Some(ScrollAxes::Vertical),
                        (false, false) => None,
                    }
                })
            });
            if tx.store().has::<Scroll>(node) || matches!(derived_axes, Some(Some(_))) {
                let mut sc = tx.edit::<Scroll>(node);
                if let Some(Some(axes)) = derived_axes { sc = sc.axes(axes); }
                if let Some(ox) = write_ox { sc = sc.overscroll_behavior_x(ox); }
                if let Some(oy) = write_oy { sc = sc.overscroll_behavior_y(oy); }
                if let Some(oa) = write_oa { sc = sc.overflow_anchor(oa); }
                if let Some(fe) = write_fe { sc = sc.fading_edge_length(fe); }
                let _ = sc;
            }
        }

        if !self.extension.is_empty() {
            let ov_channels = overrides.map_or(0, StyleOverrideMask::effective_color_channels);
            let prev_ov_channels =
                prev_overrides.map_or(0, StyleOverrideMask::effective_color_channels);
            let newly_unmasked = prev_ov_channels & !ov_channels;
            for ext in self.extension.as_slice() {
                let prev_match = prev.and_then(|p| p.extension.find_by_type_id(ext.ext_type_id()));
                let same_ext_arc = prev_match.is_some_and(|pe| Arc::ptr_eq(&pe.0, &ext.0));
                if newly_unmasked != 0 || !same_ext_arc {
                    let prev_ext = if newly_unmasked != 0 {
                        None
                    } else {
                        prev_match.map(|e| e.0.as_ref())
                    };
                    ext.0.apply_to_tx(prev_ext, tx, node, ov_channels);
                }
            }
        }

        if let Some(tf) = self.transform
            && overrides.is_none_or(|o| !o.has_transform())
        {
            tx.edit::<Transform>(node)
                .translate_x(tf.translate_x)
                .translate_y(tf.translate_y)
                .scale_x(tf.scale_x)
                .scale_y(tf.scale_y)
                .rotate_deg(tf.rotate_deg)
                .origin_x(tf.origin_x)
                .origin_y(tf.origin_y);
        }

        let write_cursor = self.cursor.filter(|_| ov_extra & OVERRIDE_CURSOR == 0);
        let write_cap = self.capture_mode.filter(|_| ov_extra & OVERRIDE_CAPTURE_MODE == 0);
        let write_ta = self.touch_action.filter(|_| ov_extra & OVERRIDE_TOUCH_ACTION == 0);
        let write_pe = self.pointer_events.filter(|_| ov_extra & OVERRIDE_POINTER_EVENTS == 0);
        let write_group = self.is_group.filter(|_| ov_extra & OVERRIDE_IS_GROUP == 0);
        let write_state = (ov_extra & OVERRIDE_STATE_RULES == 0)
            && self.state_rules.as_ref().is_some_and(|r| !r.is_empty());
        if let Some(c) = write_cursor { tx.edit::<Interaction>(node).cursor(c); }
        if let Some(cm) = write_cap { tx.edit::<Interaction>(node).capture_mode(cm); }
        if let Some(ta) = write_ta { tx.edit::<Interaction>(node).touch_action(ta); }
        if let Some(pe) = write_pe { tx.edit::<Interaction>(node).pointer_events(Some(pe)); }
        if let Some(g) = write_group { tx.edit::<Interaction>(node).is_group(g); }
        if write_state
            && ((prev_ov_extra & OVERRIDE_STATE_RULES != 0)
                || !prev.is_some_and(|p| {
                    staged_rules_unchanged(p, self, &p.state_rules, &self.state_rules, |r| &r.patch)
                }))
            && let Some(ref rules) = self.state_rules
        {
            commit_staged_rules(
                tx,
                self.shape_base(),
                rules.iter().map(|r| (r.state, &r.patch)),
                StateStyleRule::new,
                |tx, lowered| {
                    tx.edit::<Interaction>(node)
                        .state_rules(Some(&StateRules(lowered)));
                },
            );
        }

        if let Some(q) = self.show_on
            && overrides.is_none_or(|o| !o.has_show_on())
        {
            let (w, env) = pack_media_query(q);
            tx.edit::<Responsive>(node)
                .show_on_widths(w)
                .show_on_env(env);
        }
        if (ov_extra & OVERRIDE_RESPONSIVE == 0)
            && let Some(ref rules) = self.responsive
            && !rules.is_empty()
            && ((prev_ov_extra & OVERRIDE_RESPONSIVE != 0)
                || !prev.is_some_and(|p| {
                    staged_rules_unchanged(p, self, &p.responsive, &self.responsive, |r| &r.patch)
                }))
        {
            commit_staged_rules(
                tx,
                self.shape_base(),
                rules.iter().map(|r| (r.query, &r.patch)),
                ResponsiveRule::new,
                |tx, lowered| {
                    tx.edit::<Responsive>(node)
                        .rules(Some(&ResponsiveRules(lowered)));
                },
            );
        }
        if let Some(ref cname) = self.container_name
            && !prev.is_some_and(|p| p.container_name.as_deref() == Some(cname.as_ref()))
        {
            tx.edit::<Responsive>(node).container_name(cname.as_ref());
        }
        if let Some(ref a) = self.anchor {
            use nativeview_tables::tables::AnchorFlags;
            let allow_decl = (ov_extra & crate::OVERRIDE_ANCHOR_DECL) == 0;
            let allow_pos = (ov_extra & crate::OVERRIDE_ANCHOR_POS) == 0;
            let unmasked = (allow_decl && (prev_ov_extra & crate::OVERRIDE_ANCHOR_DECL != 0))
                || (allow_pos && (prev_ov_extra & crate::OVERRIDE_ANCHOR_POS != 0));
            if (allow_decl || allow_pos)
                && (unmasked || !prev.is_some_and(|p| p.anchor.as_deref() == Some(a.as_ref())))
            {
                let flag_updates = [
                    (AnchorFlags::SCOPE_ALL, allow_decl.then_some(a.anchor_scope_all).flatten()),
                    (AnchorFlags::FLIP, allow_pos.then_some(a.anchor_flip).flatten()),
                    (AnchorFlags::SHIFT, allow_pos.then_some(a.anchor_shift).flatten()),
                ];
                let existing = flag_updates.iter().any(|(_, v)| v.is_some()).then(|| {
                    tx.store().try_row::<Responsive>(node).map_or(AnchorFlags::EMPTY, |r| r.anchor_flags())
                });
                let mut row = tx.edit::<Responsive>(node);
                if allow_decl && let Some(ref name) = a.anchor_name { row = row.anchor_name(name.as_ref()); }
                if allow_pos {
                    if let Some(ref target) = a.anchor_target { row = row.anchor_target(target.as_ref()); }
                    if let Some(off) = a.anchor_offset_px { row = row.anchor_offset_px(off); }
                    if let Some(pl) = a.anchor_placement { row = row.anchor_placement(pl); }
                    if let Some(sm) = a.anchor_size_match { row = row.anchor_size_match(sm); }
                }
                if let Some(mut flags) = existing {
                    for (bit, val) in flag_updates { if let Some(on) = val { flags.set(bit, on); } }
                    let _ = row.anchor_flags(flags);
                }
            }
        }
        if (ov_extra & OVERRIDE_CONTAINER_RULES == 0)
            && let Some(ref rules) = self.container_rules
            && !rules.is_empty()
            && ((prev_ov_extra & OVERRIDE_CONTAINER_RULES != 0)
                || !prev.is_some_and(|p| {
                    staged_rules_unchanged(p, self, &p.container_rules, &self.container_rules, |r| &r.patch)
                }))
        {
            commit_staged_rules(
                tx,
                self.shape_base(),
                rules.iter().map(|r| ((r.query, r.name.as_ref()), &r.patch)),
                |(query, name), patch| match name {
                    Some(n) => ContainerRule::named(Arc::clone(n), query, patch),
                    None => ContainerRule::new(query, patch),
                },
                |tx, lowered| {
                    tx.edit::<Responsive>(node)
                        .container_rules(Some(&ContainerRules(lowered)));
                },
            );
        }
    }
}

/// O(1) pointer-identity fast-path equality check for `Arc`-shared slices.
#[inline]
fn arc_slice_eq<T: PartialEq>(a: Option<&Arc<[T]>>, b: &Arc<[T]>) -> bool {
    a.is_some_and(|x| Arc::ptr_eq(x, b) || x == b)
}
