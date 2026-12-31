//! Field-granular merging (`TypedStyle::merge`, `merged`, `merge_opt`) and table-presence queries.

use std::sync::Arc;

use nativeview_tables::layout_ext::LayoutExt;

use crate::mask::{
    E_ASPECT_RATIO, E_CALC_EXPRS, E_COL_GAP, E_COL_GAP_CALC, E_CONTAINER_TYPE, E_DIRECTION,
    E_DISPLAY, E_FLEX_BASIS, E_GRID_AUTO_COLS, E_GRID_AUTO_FLOW, E_GRID_AUTO_ROWS, E_GRID_COLS,
    E_GRID_COL_ITEM, E_GRID_ROWS, E_GRID_ROW_ITEM, E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT,
    E_INSET_TOP, E_LAYOUT_TABLE_BITS, E_MAR_INLINE_END, E_MAR_INLINE_START, E_ORDER,
    E_PAD_INLINE_ANY, E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_POSITION, E_ROW_GAP,
    E_ROW_GAP_CALC,
    L_ALIGN_ITEMS, L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT,
    L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT, L_MAX_WIDTH,
    L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_PAD_X, L_WIDTH,
    OV_X, OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_BORDER_STYLE,
    S_BORDER_WIDTH, S_COLOR_SCHEME, S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_RADIUS_MODE,
    S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY,
    S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS,
    S_VISUAL_BITS, S_Z_INDEX,
};
use crate::paint::corner_kind_for_curve;
use crate::TypedStyle;
use nativeview_tables::shape::{BoxShape, DimCoord};

impl TypedStyle {
    #[inline]
    pub(crate) fn any_layout(&self) -> bool {
        !self.layout_mask.is_empty()
            || self.flex_wrap.is_some()
            || (self.layout_ext_mask.bits() & E_LAYOUT_TABLE_BITS) != 0
            || self.extra.as_deref().is_some_and(|e| {
                e.scroll_snap_align.is_some()
                    || e.scroll_snap_stop.is_some()
                    || e.calc_exprs.is_some()
            })
    }

    #[inline]
    pub(crate) fn any_visual(&self) -> bool {
        (self.style_mask.bits() & S_VISUAL_BITS) != 0
            || self.overflow_axes != 0
            || self.visibility.is_some()
            || self.extra.as_deref().is_some_and(|e| {
                e.box_shadows.is_some()
                    || e.background_fill.is_some()
                    || e.clip_path.is_some()
                    || e.border_shape.is_some()
                    || e.box_borders.is_some()
                    || e.filter.is_some()
                    || e.backdrop_filter.is_some()
                    || e.isolation.is_some()
                    || e.mix_blend_mode.is_some()
                    || e.mask_image.is_some()
            })
    }

    #[inline]
    pub(crate) fn any_typography_non_mask(&self) -> bool {
        self.line_height.is_some()
            || self.letter_spacing.is_some()
            || self.font_weight.is_some()
            || self.font_style.is_some()
            || self.text_align.is_some()
            || self.white_space.is_some()
            || self.overflow_wrap.is_some()
            || self.text_decoration.is_some()
            || self.text_transform.is_some()
            || self.user_select.is_some()
            || self.extra.as_deref().is_some_and(|e| {
                e.font_family.is_some() || e.font_variations.is_some() || e.text_ext.is_some()
            })
    }

    #[inline]
    pub(crate) fn any_typography(&self) -> bool {
        (self.style_mask.bits() & S_TYPO_BITS) != 0 || self.any_typography_non_mask()
    }

    /// Merges every property set on `other` on top of `self` (last-writer-wins per field).
    ///
    /// Rule vectors (`responsive`, `container_rules`, `state_rules`) share via `Arc::clone` when
    /// `self` has none, and append copy-on-write via `Arc::make_mut` when both sides carry rules.
    pub fn merge(&mut self, other: &TypedStyle) -> &mut Self {
        #[cfg(feature = "origins")]
        self.origins.merge(&other.origins);
        let eff_dir = other.direction_value().or_else(|| self.direction_value());
        let lm = other.layout_mask.bits();
        if lm != 0 {
            let l = &other.layout;
            if lm & L_PAD_X != 0 {
                self.clear_horizontal_padding_ext(
                    lm & L_PAD_LEFT != 0,
                    lm & L_PAD_RIGHT != 0,
                    eff_dir,
                );
            }
            if lm & L_WIDTH != 0 { self.layout.width = l.width; }
            if lm & L_HEIGHT != 0 { self.layout.height = l.height; }
            if lm & L_MIN_WIDTH != 0 { self.layout.min_width = l.min_width; }
            if lm & L_MIN_HEIGHT != 0 { self.layout.min_height = l.min_height; }
            if lm & L_MAX_WIDTH != 0 { self.layout.max_width = l.max_width; }
            if lm & L_MAX_HEIGHT != 0 { self.layout.max_height = l.max_height; }
            if lm & L_FLEX_DIR != 0 { self.layout.flex_direction = l.flex_direction; }
            if lm & L_JUSTIFY != 0 { self.layout.justify_content = l.justify_content; }
            if lm & L_ALIGN_ITEMS != 0 { self.layout.align_items = l.align_items; }
            if lm & L_ALIGN_SELF != 0 { self.layout.align_self = l.align_self; }
            if lm & L_FLEX_GROW != 0 { self.layout.flex_grow = l.flex_grow; }
            if lm & L_FLEX_SHRINK != 0 { self.layout.flex_shrink = l.flex_shrink; }
            if lm & L_GAP != 0 { self.layout.gap = l.gap; }
            if lm & L_PAD_TOP != 0 { self.layout.padding.top = l.padding.top; }
            if lm & L_PAD_RIGHT != 0 { self.layout.padding.right = l.padding.right; }
            if lm & L_PAD_BOTTOM != 0 { self.layout.padding.bottom = l.padding.bottom; }
            if lm & L_PAD_LEFT != 0 { self.layout.padding.left = l.padding.left; }
            if lm & L_MAR_TOP != 0 { self.layout.margin.top = l.margin.top; }
            if lm & L_MAR_RIGHT != 0 { self.layout.margin.right = l.margin.right; }
            if lm & L_MAR_BOTTOM != 0 { self.layout.margin.bottom = l.margin.bottom; }
            if lm & L_MAR_LEFT != 0 { self.layout.margin.left = l.margin.left; }
            self.layout_mask |= lm;
            if (self.layout_ext_mask.bits() & (E_CALC_EXPRS | E_ROW_GAP_CALC | E_COL_GAP_CALC)) != 0
            {
                use nativeview_tables::tables::calc_field;
                let other_ct = other.extra.as_deref().and_then(|e| e.calc_exprs.as_ref());
                let clear_if_scalar = |s: &mut Self, bit: u32, slot: u16| {
                    if (lm & bit) != 0 && other_ct.is_none_or(|ct| ct.get(slot).is_none()) {
                        s.clear_calc_slot(slot);
                    }
                };
                if (lm & L_GAP) != 0 {
                    clear_if_scalar(self, L_GAP, calc_field::ROW_GAP);
                    clear_if_scalar(self, L_GAP, calc_field::COLUMN_GAP);
                }
                clear_if_scalar(self, L_PAD_TOP, calc_field::PADDING_TOP);
                clear_if_scalar(self, L_PAD_RIGHT, calc_field::PADDING_RIGHT);
                clear_if_scalar(self, L_PAD_BOTTOM, calc_field::PADDING_BOTTOM);
                clear_if_scalar(self, L_PAD_LEFT, calc_field::PADDING_LEFT);
                clear_if_scalar(self, L_MAR_TOP, calc_field::MARGIN_TOP);
                clear_if_scalar(self, L_MAR_RIGHT, calc_field::MARGIN_RIGHT);
                clear_if_scalar(self, L_MAR_BOTTOM, calc_field::MARGIN_BOTTOM);
                clear_if_scalar(self, L_MAR_LEFT, calc_field::MARGIN_LEFT);
            }
        }

        let sm = other.style_mask.bits();
        if sm != 0 {
            let s = &other.style;
            if sm & S_BG != 0 {
                self.style.background = s.background;
                self.semantic_colors.background = other.semantic_colors.background;
            }
            if sm & S_BORDER_COLOR != 0 {
                self.style.border_color = s.border_color;
                self.semantic_colors.border_color = other.semantic_colors.border_color;
                if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
                    && let Some(ref mut bb) = self.extra_mut().box_borders
                {
                    bb.clear_side_colors();
                }
            }
            if sm & S_BORDER_WIDTH != 0 {
                self.style.border_width = s.border_width;
                if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
                    && let Some(ref mut bb) = self.extra_mut().box_borders
                {
                    bb.clear_side_widths();
                }
            }
            if sm & S_BORDER_STYLE != 0 {
                self.style.border_style = s.border_style;
                if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
                    && let Some(ref mut bb) = self.extra_mut().box_borders
                {
                    bb.clear_side_styles();
                }
            }
            if sm & S_BORDER_RADIUS != 0 { self.style.border_radius = s.border_radius; }
            if sm & S_CORNER_CURVE != 0 {
                self.style.corner_curve = s.corner_curve;
                if sm & S_CORNER_SHAPE == 0 {
                    self.style.corner_shape = nativeview_tables::tables::CornerShapeKind::Round;
                    self.style_mask |= S_CORNER_SHAPE;
                }
            }
            if sm & S_CORNER_SHAPE != 0 { self.style.corner_shape = s.corner_shape; }
            if sm & S_OUTLINE_STYLE != 0 { self.style.outline_style = s.outline_style; }
            if sm & S_CORNERS_LOGICAL != 0 { self.style.corners_logical = s.corners_logical; }
            if sm & S_CORNER_RADIUS_MODE != 0 {
                self.style.corner_radius_mode = s.corner_radius_mode;
            }
            if sm & S_BORDER_CORNER_JOIN != 0 {
                self.style.border_corner_join = s.border_corner_join;
            }
            if sm & S_COLOR_SCHEME != 0 { self.style.color_scheme = s.color_scheme; }
            if sm & S_OUTLINE_COLOR != 0 {
                self.style.outline_color = s.outline_color;
                self.semantic_colors.outline_color = other.semantic_colors.outline_color;
            }
            if sm & S_OUTLINE_WIDTH != 0 { self.style.outline_width = s.outline_width; }
            if sm & S_OUTLINE_OFFSET != 0 { self.style.outline_offset = s.outline_offset; }
            if sm & S_OPACITY != 0 { self.style.opacity = s.opacity; }
            if sm & S_Z_INDEX != 0 { self.style.z_index = s.z_index; }
            if sm & S_TEXT_COLOR != 0 {
                self.style.text_color = s.text_color;
                self.semantic_colors.text_color = other.semantic_colors.text_color;
            }
            if sm & S_FONT_SIZE != 0 { self.style.font_size = s.font_size; }
            self.style_mask |= sm;
            self.merge_extension(other, sm);
        } else if other.has_extension() {
            self.merge_extension(other, 0);
        }

        if let Some(v) = other.flex_wrap { self.flex_wrap = Some(v); }
        if let Some(v) = other.line_height { self.line_height = Some(v); }
        if let Some(v) = other.letter_spacing { self.letter_spacing = Some(v); }
        if let Some(v) = other.font_weight { self.font_weight = Some(v); }
        if let Some(v) = other.font_style { self.font_style = Some(v); }
        if let Some(v) = other.text_align { self.text_align = Some(v); }
        if let Some(v) = other.white_space { self.white_space = Some(v); }
        if let Some(v) = other.overflow_wrap { self.overflow_wrap = Some(v); }
        if let Some(v) = other.text_decoration { self.text_decoration = Some(v); }
        if let Some(v) = other.text_transform { self.text_transform = Some(v); }
        if let Some(v) = other.user_select { self.user_select = Some(v); }
        if let Some(v) = other.cursor { self.cursor = Some(v); }
        if let Some(v) = other.pointer_events { self.pointer_events = Some(v); }
        if let Some(v) = other.visibility { self.visibility = Some(v); }

        if let Some((ox, oy)) = other.overflow {
            let other_axes = other.overflow_axes;
            if other_axes != 0 {
                let (mut cx, mut cy) = self.overflow.unwrap_or((
                    nativeview_tables::tables::Overflow::Visible,
                    nativeview_tables::tables::Overflow::Visible,
                ));
                if other_axes & OV_X != 0 { cx = ox; }
                if other_axes & OV_Y != 0 { cy = oy; }
                self.overflow = Some((cx, cy));
                self.overflow_axes |= other_axes;
            }
        }

        if let Some(ref other_ex) = other.extra
            && !other_ex.is_empty()
        {
            self.merge_extra(other, other_ex, eff_dir);
        } else {
            let sm = other.style_mask.bits();
            let other_concentric = (sm & S_CORNER_RADIUS_MODE != 0)
                && other.style.corner_radius_mode
                    == nativeview_tables::tables::CornerRadiusMode::Concentric;
            if other_concentric {
                if self.extra.as_deref().is_some_and(|e| e.border_shape.is_some()) {
                    self.extra_mut().border_shape = None;
                }
            } else if self
                .extra
                .as_deref()
                .is_some_and(|e| matches!(e.border_shape, Some(BoxShape::Rect { .. })))
                && (sm & (S_BORDER_RADIUS | S_CORNER_CURVE) != 0)
                && let Some(BoxShape::Rect { corners }) = &mut self.extra_mut().border_shape
            {
                for c in corners.iter_mut() {
                    if sm & S_BORDER_RADIUS != 0 { c.radius = DimCoord::px(other.style.border_radius); }
                    if sm & S_CORNER_CURVE != 0 { c.kind = corner_kind_for_curve(other.style.corner_curve); }
                }
            }
        }
        self
    }

    #[inline(never)]
    fn merge_extra(
        &mut self,
        other: &TypedStyle,
        other_ex: &crate::TypedStyleExtra,
        eff_dir: Option<nativeview_tables::layout_ext::LayoutDirection>,
    ) {
        let other_em = other.layout_ext_mask.bits();
        if let Some(ref other_ext) = other_ex.layout_ext {
            let em = other_em & !(E_CALC_EXPRS | E_ROW_GAP_CALC | E_COL_GAP_CALC);
            if em != 0 {
                if em & E_PAD_INLINE_ANY != 0 {
                    self.prepare_inline_padding(
                        em & E_PAD_INLINE_START != 0,
                        em & E_PAD_INLINE_END != 0,
                        eff_dir,
                        em & E_PAD_PHYS_X == 0,
                    );
                }
                apply_layout_ext_merge(self.ext_mut(), other_ext, em);
                self.layout_ext_mask |= em;
                use nativeview_tables::tables::calc_field;
                if em & E_ROW_GAP != 0 { self.clear_calc_slot(calc_field::ROW_GAP); }
                if em & E_COL_GAP != 0 { self.clear_calc_slot(calc_field::COLUMN_GAP); }
                if em & E_PAD_INLINE_START != 0 { self.clear_calc_slot(calc_field::PADDING_LEFT); }
                if em & E_PAD_INLINE_END != 0 { self.clear_calc_slot(calc_field::PADDING_RIGHT); }
                if em & E_MAR_INLINE_START != 0 { self.clear_calc_slot(calc_field::MARGIN_LEFT); }
                if em & E_MAR_INLINE_END != 0 { self.clear_calc_slot(calc_field::MARGIN_RIGHT); }
            }
        }
        if other_em & E_ROW_GAP_CALC != 0 {
            self.layout_ext_mask &= !E_ROW_GAP;
            self.layout_ext_mask |= E_ROW_GAP_CALC;
        }
        if other_em & E_COL_GAP_CALC != 0 {
            self.layout_ext_mask &= !E_COL_GAP;
            self.layout_ext_mask |= E_COL_GAP_CALC;
        }
        if other_ex.calc_exprs.is_some() {
            self.layout_ext_mask |= E_CALC_EXPRS;
        }
        let dst = self.extra_mut();
        if let Some(ref v) = other_ex.calc_exprs {
            dst.calc_exprs = Some(match dst.calc_exprs.as_ref() {
                Some(existing) => existing.merged_with(v),
                None => v.clone(),
            });
        }
        if let Some(ref v) = other_ex.font_family { dst.font_family = Some(v.clone()); }
        if let Some(ref v) = other_ex.font_variations { dst.font_variations = Some(v.clone()); }
        if let Some(ref v) = other_ex.box_shadows { dst.box_shadows = Some(Arc::clone(v)); }
        if let Some(ref v) = other_ex.filter { dst.filter = Some(Arc::clone(v)); }
        if let Some(ref v) = other_ex.backdrop_filter { dst.backdrop_filter = Some(Arc::clone(v)); }
        if let Some(v) = other_ex.scrollbars { dst.scrollbars = Some(v); }
        if let Some(v) = other_ex.overscroll_behavior_x { dst.overscroll_behavior_x = Some(v); }
        if let Some(v) = other_ex.overscroll_behavior_y { dst.overscroll_behavior_y = Some(v); }
        if let Some(v) = other_ex.overflow_anchor { dst.overflow_anchor = Some(v); }
        if let Some(v) = other_ex.fading_edge_length { dst.fading_edge_length = Some(v); }
        if let Some(v) = other_ex.scroll_snap_axis { dst.scroll_snap_axis = Some(v); }
        if let Some(v) = other_ex.scroll_snap_strictness { dst.scroll_snap_strictness = Some(v); }
        if let Some(v) = other_ex.scroll_padding_top { dst.scroll_padding_top = Some(v); }
        if let Some(v) = other_ex.scroll_padding_right { dst.scroll_padding_right = Some(v); }
        if let Some(v) = other_ex.scroll_padding_bottom { dst.scroll_padding_bottom = Some(v); }
        if let Some(v) = other_ex.scroll_padding_left { dst.scroll_padding_left = Some(v); }
        if let Some(v) = other_ex.scroll_snap_align { dst.scroll_snap_align = Some(v); }
        if let Some(v) = other_ex.scroll_snap_stop { dst.scroll_snap_stop = Some(v); }
        if let Some(v) = other_ex.transform { dst.transform = Some(v); }
        if let Some(ref v) = other_ex.background_fill { dst.background_fill = Some(v.clone()); }
        if let Some(ref v) = other_ex.clip_path { dst.clip_path = Some(v.clone()); }
        let sm = other.style_mask.bits();
        let other_concentric = (sm & S_CORNER_RADIUS_MODE != 0)
            && other.style.corner_radius_mode
                == nativeview_tables::tables::CornerRadiusMode::Concentric;
        match (&mut dst.border_shape, &other_ex.border_shape) {
            (dst_shape, Some(v)) => *dst_shape = Some(v.clone()),
            (dst_shape, None) if other_concentric => *dst_shape = None,
            // An overlay that only sets `border_radius` / `corner_curve` must reshape an inherited
            // rect `border_shape`, exactly as the `radius` / `corner_curve` builders do.
            (Some(BoxShape::Rect { corners }), None) => {
                for c in corners.iter_mut() {
                    if sm & S_BORDER_RADIUS != 0 { c.radius = DimCoord::px(other.style.border_radius); }
                    if sm & S_CORNER_CURVE != 0 { c.kind = corner_kind_for_curve(other.style.corner_curve); }
                }
            }
            (_, None) => {}
        }
        if let Some(ob) = other_ex.box_borders {
            let is_rtl = matches!(
                eff_dir,
                Some(nativeview_tables::layout_ext::LayoutDirection::Rtl)
            );
            dst.box_borders = Some(match dst.box_borders {
                Some(mut prev) => {
                    prev.merge_from(&ob, is_rtl);
                    prev
                }
                None => ob,
            });
        }
        if let Some(other_se) = other_ex.stripe_edit {
            let existing = dst.box_borders.and_then(|b| b.stripe);
            let dst_se = dst.stripe_edit.get_or_insert_with(|| {
                existing.map_or(
                    crate::builders::stripe::StripeEdit {
                        side_width: None,
                        color: None,
                        clear: false,
                    },
                    crate::builders::stripe::StripeEdit::from_stripe,
                )
            });
            dst_se.merge_from(other_se);
            if let Some(s) = dst_se.apply_to(existing) {
                dst.box_borders
                    .get_or_insert(nativeview_tables::tables::BoxBorders::EMPTY)
                    .set_stripe(s);
            } else if let Some(ref mut bb) = dst.box_borders {
                bb.clear_stripe();
                if bb.is_empty() {
                    dst.box_borders = None;
                }
            }
        } else if let Some(ob) = other_ex.box_borders
            && let Some(s) = ob.stripe
        {
            dst.stripe_edit = Some(crate::builders::stripe::StripeEdit::from_stripe(s));
        }
        if let Some(v) = other_ex.show_on { dst.show_on = Some(v); }
        if let Some(ref v) = other_ex.container_name { dst.container_name = Some(v.clone()); }
        if let Some(ref oa) = other_ex.anchor {
            let dst_a = dst.anchor.get_or_insert_with(|| Box::new(crate::AnchorStyle::default()));
            if let Some(ref v) = oa.anchor_name { dst_a.anchor_name = Some(v.clone()); }
            if let Some(ref v) = oa.anchor_target { dst_a.anchor_target = Some(v.clone()); }
            if let Some(v) = oa.anchor_scope_all { dst_a.anchor_scope_all = Some(v); }
            if let Some(v) = oa.anchor_size_match { dst_a.anchor_size_match = Some(v); }
            if let Some(v) = oa.anchor_placement { dst_a.anchor_placement = Some(v); }
            if let Some(v) = oa.anchor_offset_px { dst_a.anchor_offset_px = Some(v); }
            if let Some(v) = oa.anchor_flip { dst_a.anchor_flip = Some(v); }
            if let Some(v) = oa.anchor_shift { dst_a.anchor_shift = Some(v); }
        }
        if let Some(v) = other_ex.capture_mode { dst.capture_mode = Some(v); }
        if let Some(v) = other_ex.touch_action { dst.touch_action = Some(v); }
        if let Some(v) = other_ex.hit_outset { dst.hit_outset = Some(v); }
        if let Some(v) = other_ex.is_group { dst.is_group = Some(v); }
        if let Some(v) = other_ex.is_peer { dst.is_peer = Some(v); }
        if let Some(v) = other_ex.isolation { dst.isolation = Some(v); }
        if let Some(v) = other_ex.mix_blend_mode { dst.mix_blend_mode = Some(v); }
        if let Some(ref v) = other_ex.mask_image { dst.mask_image = Some(v.clone()); }
        if let Some(ref om) = other_ex.selector_meta {
            match &mut dst.selector_meta {
                None => dst.selector_meta = Some(Arc::clone(om)),
                Some(dm) => {
                    let dm = Arc::make_mut(dm);
                    if let Some(ref g) = om.group_name { dm.group_name = Some(Arc::clone(g)); }
                    if let Some(ref p) = om.peer_name { dm.peer_name = Some(Arc::clone(p)); }
                    for attr in &om.data_attrs {
                        if let Some(slot) = dm.data_attrs.iter_mut().find(|a| a.key.as_ref() == attr.key.as_ref()) {
                            *slot = attr.clone();
                        } else {
                            dm.data_attrs.push(attr.clone());
                        }
                    }
                }
            }
        }
        let is_rtl = matches!(
            eff_dir,
            Some(nativeview_tables::layout_ext::LayoutDirection::Rtl)
        );
        merge_style_rules(&mut dst.style_rules, &other_ex.style_rules, is_rtl);
        if other_ex.rules_hook.0.is_some() {
            dst.rules_hook = other_ex.rules_hook;
        }
        self.merge_text_ext(other);
    }

    /// Fluent by-value counterpart to [`Self::merge`].
    #[inline]
    pub fn merged(mut self, other: &TypedStyle) -> Self {
        self.merge(other);
        self
    }

    /// Merges `other` on top of `self` when `Some`, returning `self` unchanged on `None`.
    #[inline]
    pub fn merge_opt(mut self, other: Option<&TypedStyle>) -> Self {
        if let Some(o) = other {
            self.merge(o);
        }
        self
    }
}

#[inline]
fn merge_style_rules(
    dst: &mut Option<Arc<Vec<crate::pending_patch::PendingRule>>>,
    src: &Option<Arc<Vec<crate::pending_patch::PendingRule>>>,
    is_rtl: bool,
) {
    let Some(src_arc) = src else {
        return;
    };
    if src_arc.is_empty() {
        return;
    }
    match dst {
        Some(dst_arc) => {
            let rules = Arc::make_mut(dst_arc);
            for rule in src_arc.iter() {
                crate::pending_patch::push_coalesced_rule(rules, rule.clone(), is_rtl);
            }
        }
        None => {
            *dst = Some(Arc::clone(src_arc));
        }
    }
}

fn apply_layout_ext_merge(dst: &mut LayoutExt, src: &LayoutExt, mask: u32) {
    if mask & E_DISPLAY != 0 { dst.display = src.display; }
    if mask & E_POSITION != 0 { dst.position = src.position; }
    if mask & E_FLEX_BASIS != 0 { dst.flex_basis = src.flex_basis; }
    if mask & E_INSET_TOP != 0 { dst.insets.top = src.insets.top; }
    if mask & E_INSET_RIGHT != 0 { dst.insets.right = src.insets.right; }
    if mask & E_INSET_BOTTOM != 0 { dst.insets.bottom = src.insets.bottom; }
    if mask & E_INSET_LEFT != 0 { dst.insets.left = src.insets.left; }
    if mask & E_ASPECT_RATIO != 0 { dst.aspect_ratio = src.aspect_ratio; }
    if mask & E_DIRECTION != 0 { dst.direction = src.direction; }
    if mask & E_PAD_INLINE_START != 0 { dst.padding_inline.start = src.padding_inline.start; }
    if mask & E_PAD_INLINE_END != 0 { dst.padding_inline.end = src.padding_inline.end; }
    if mask & E_PAD_PHYS_X != 0 { dst.padding_phys_x = src.padding_phys_x; }
    if mask & E_MAR_INLINE_START != 0 { dst.margin_inline.start = src.margin_inline.start; }
    if mask & E_MAR_INLINE_END != 0 { dst.margin_inline.end = src.margin_inline.end; }
    if let Some(ref g) = src.grid {
        if mask & E_GRID_COLS != 0 {
            let dg = dst.grid_mut();
            dg.template_columns = g.template_columns.clone();
            dg.template_columns_subgrid = g.template_columns_subgrid;
        }
        if mask & E_GRID_ROWS != 0 {
            let dg = dst.grid_mut();
            dg.template_rows = g.template_rows.clone();
            dg.template_rows_subgrid = g.template_rows_subgrid;
        }
        if mask & E_GRID_AUTO_COLS != 0 {
            dst.grid_mut().auto_columns = g.auto_columns.clone();
        }
        if mask & E_GRID_AUTO_ROWS != 0 {
            dst.grid_mut().auto_rows = g.auto_rows.clone();
        }
        if mask & E_GRID_AUTO_FLOW != 0 {
            dst.grid_mut().auto_flow = g.auto_flow;
        }
        if mask & E_COL_GAP != 0 { dst.grid_mut().column_gap = g.column_gap; }
        if mask & E_ROW_GAP != 0 { dst.grid_mut().row_gap = g.row_gap; }
    }
    if mask & E_GRID_COL_ITEM != 0 { dst.grid_item.column = src.grid_item.column; }
    if mask & E_GRID_ROW_ITEM != 0 { dst.grid_item.row = src.grid_item.row; }
    if mask & E_CONTAINER_TYPE != 0 { dst.container_type = src.container_type; }
    if mask & E_ORDER != 0 { dst.order = src.order; }
}

#[cfg(test)]
mod style_rule_coalescing_tests {
    use nativeview_abi::ColorRgba;
    use nativeview_store::SemanticColorSlot;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::RulePredicate;
    use nativeview_tables::tables::{Typography, Visual};
    use nativeview_tables::StylePatchExt;

    use crate::TypedStyle;

    #[test]
    fn merge_coalesces_same_predicate_rules_last_writer_wins_and_preserves_other_props() {
        let accent = ColorRgba::rgb(99, 102, 241);
        let subtle = ColorRgba::rgba(15, 23, 42, 16);
        let ink = ColorRgba::rgb(255, 255, 255);
        let focus = ColorRgba::rgb(59, 130, 246);

        let base = TypedStyle::new()
            .on_hover_with(|p| p.bg(accent).color(ink))
            .on_focus_visible_with(|p| p.ring(2.0, accent).ring_offset(2.0));
        let overlay = TypedStyle::new()
            .on_hover_with(|p| p.bg(subtle))
            .on_focus_visible_with(|p| p.ring_none().outline(2.0, focus).outline_offset(-2.0));

        let merged = base.merged(&overlay);
        let rules = merged.style_rules();
        assert_eq!(rules.len(), 2, "expected 1 HOVER + 1 FOCUS_VISIBLE rule, got {rules:?}");

        let hover = rules
            .iter()
            .find(|r| r.predicate == RulePredicate::state(InteractionState::HOVER))
            .expect("coalesced hover rule");
        assert_eq!(
            hover.patch.patch.get_prop(Visual::BACKGROUND).map(ColorRgba::from),
            Some(subtle),
            "later hover bg must overwrite earlier hover bg"
        );
        assert_eq!(
            hover.patch.patch.get_prop(Typography::COLOR).map(ColorRgba::from),
            Some(ink),
            "non-overlapping hover text color from earlier rule must be preserved"
        );

        let fv = rules
            .iter()
            .find(|r| r.predicate == RulePredicate::state(InteractionState::FOCUS_VISIBLE))
            .expect("coalesced focus-visible rule");
        assert_eq!(fv.patch.box_borders.expect("ring_none").ring_width, 0.0);
        assert_eq!(
            fv.patch.patch.get_prop(Visual::OUTLINE_COLOR).map(ColorRgba::from),
            Some(focus)
        );
    }

    #[test]
    fn chaining_and_semantic_color_override_coalesce_in_declaration_order() {
        let subtle = ColorRgba::rgba(15, 23, 42, 16);
        let pressed = ColorRgba::rgba(15, 23, 42, 28);
        let ink = ColorRgba::rgb(17, 24, 39);

        // Concrete hover bg overrides an earlier semantic hover:bg-accent while moving the
        // coalesced rule to the end past an intervening predicate.
        let s = TypedStyle::new()
            .on_hover_with(|mut p| {
                p.patch
                    .set_semantic_color(Visual::BACKGROUND, SemanticColorSlot::role(1));
                p.color(ink)
            })
            .on_active_with(|p| p.bg(pressed))
            .on_hover_with(|p| p.bg(subtle));

        let rules = s.style_rules();
        assert_eq!(rules.len(), 2, "chaining same predicate twice must coalesce");
        assert_eq!(rules[0].predicate, RulePredicate::state(InteractionState::ACTIVE));
        assert_eq!(rules[1].predicate, RulePredicate::state(InteractionState::HOVER));
        assert_eq!(rules[1].patch.patch.get_semantic_color(Visual::BACKGROUND), None);
        assert_eq!(
            rules[1].patch.patch.get_prop(Visual::BACKGROUND).map(ColorRgba::from),
            Some(subtle)
        );
        assert_eq!(
            rules[1].patch.patch.get_prop(Typography::COLOR).map(ColorRgba::from),
            Some(ink)
        );
    }
}
