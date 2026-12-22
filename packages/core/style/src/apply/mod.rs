//! Direct [`TypedStyle`] application onto `NodeStore` word tables with O(1) [`StyleOverrideMask`]
//! masking, zero-clone `Option<&R>` resource setters, and separate initial vs diff paths so
//! static-only bundles never link diff comparisons or unused rule/grid lowering.

pub(crate) mod extras;
pub(crate) use extras::read_node_selectors;
mod hooks;

use nativeview_store::{Length, NodeId, Rgba, Transaction};
use nativeview_tables::dim_to_length;
use nativeview_tables::font_settings::FontVariations;
use nativeview_tables::tables::{Layout, Typography, Visual};

use crate::mask::{
    E_COL_GAP, E_MAR_INLINE_END, E_MAR_INLINE_START, E_PAD_INLINE_END, E_PAD_INLINE_START,
    E_ROW_GAP, L_ALIGN_ITEMS, L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP,
    L_HEIGHT, L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT,
    L_MAX_WIDTH, L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP,
    L_WIDTH, OV_X, OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_STYLE, S_BORDER_WIDTH,
    S_COLOR_SCHEME, S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY,
    S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS,
    S_VISUAL_BITS, S_Z_INDEX,
};
use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_FLEX_WRAP, OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE,
    OVERRIDE_FONT_VARIATIONS, OVERRIDE_FONT_WEIGHT, OVERRIDE_LETTER_SPACING, OVERRIDE_LINE_HEIGHT,
    OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y, OVERRIDE_SCROLL_SNAP_ALIGN,
    OVERRIDE_SCROLL_SNAP_STOP, OVERRIDE_TEXT_ALIGN,
    OVERRIDE_TEXT_DECORATION, OVERRIDE_TEXT_TRANSFORM, OVERRIDE_USER_SELECT, OVERRIDE_WHITE_SPACE,
};
use crate::TypedStyle;

pub(crate) use hooks::{
    apply_layout_ext_hook, apply_staged_rules, ApplyLayoutExtFn, ApplyRulesFn, EXT_PHASE_GRID,
    EXT_PHASE_LAYOUT,
};

impl TypedStyle {
    #[inline(always)]
    fn debug_assert_lazy_hooks(&self) {
        if let Some(ref extra) = self.extra {
            debug_assert!(extra.layout_ext.is_none() || extra.layout_ext_hook.0.is_some());
            debug_assert!(extra.style_rules.is_none() || extra.rules_hook.0.is_some());
        }
    }

    /// Writes only the `{Layout, Visual, Typography}` tables selected by `layers` into `node`
    /// without touching unselected style tables, overridden fields, or unrelated tables.
    pub fn apply_style_layers_to_tx(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.debug_assert_lazy_hooks();
        self.apply_style_layers_initial(tx, node, layers, overrides);
    }

    fn apply_style_layers_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if layers & nativeview_tables::STYLE_LAYER_LAYOUT != 0 {
            self.apply_layout_layer(tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_VISUAL != 0 {
            self.apply_visual_layer_initial(tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_TYPOGRAPHY != 0 {
            self.apply_typography_layer_initial(tx, node, overrides);
        }
        if layers & (nativeview_tables::STYLE_LAYER_VISUAL | nativeview_tables::STYLE_LAYER_TYPOGRAPHY)
            != 0
        {
            self.apply_semantic_colors_layer(tx, node, overrides);
        }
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
            self.apply_visual_layer_diff(prev, prev_overrides, tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_TYPOGRAPHY != 0 {
            self.apply_typography_layer_diff(prev, prev_overrides, tx, node, overrides);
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
        let write_snap_align = self
            .extra
            .as_deref()
            .and_then(|e| e.scroll_snap_align)
            .filter(|_| ov_extra & OVERRIDE_SCROLL_SNAP_ALIGN == 0);
        let write_snap_stop = self
            .extra
            .as_deref()
            .and_then(|e| e.scroll_snap_stop)
            .filter(|_| ov_extra & OVERRIDE_SCROLL_SNAP_STOP == 0);
        let calc_exprs = self.extra.as_deref().and_then(|e| e.calc_exprs.as_ref());
        if lm != 0
            || write_wrap.is_some()
            || write_snap_align.is_some()
            || write_snap_stop.is_some()
            || calc_exprs.is_some()
        {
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
            if let Some(sa) = write_snap_align { row = row.scroll_snap_align(sa); }
            if let Some(ss) = write_snap_stop { row = row.scroll_snap_stop(ss); }
            if let Some(ct) = calc_exprs {
                use nativeview_tables::tables::calc_field;
                row = row.calc_exprs(Some(ct));
                if ct.get(calc_field::ROW_GAP).is_some() && ov_em & E_ROW_GAP == 0 {
                    row = row.row_gap(Length::calc(calc_field::ROW_GAP));
                }
                if ct.get(calc_field::COLUMN_GAP).is_some() && ov_em & E_COL_GAP == 0 {
                    row = row.column_gap(Length::calc(calc_field::COLUMN_GAP));
                }
                if ct.get(calc_field::PADDING_TOP).is_some() && ov_lm & L_PAD_TOP == 0 {
                    row = row.padding_top(Length::calc(calc_field::PADDING_TOP));
                }
                if ct.get(calc_field::PADDING_RIGHT).is_some() && ov_lm & L_PAD_RIGHT == 0 {
                    row = row.padding_right(Length::calc(calc_field::PADDING_RIGHT));
                }
                if ct.get(calc_field::PADDING_BOTTOM).is_some() && ov_lm & L_PAD_BOTTOM == 0 {
                    row = row.padding_bottom(Length::calc(calc_field::PADDING_BOTTOM));
                }
                if ct.get(calc_field::PADDING_LEFT).is_some() && ov_lm & L_PAD_LEFT == 0 {
                    row = row.padding_left(Length::calc(calc_field::PADDING_LEFT));
                }
                if ct.get(calc_field::MARGIN_TOP).is_some() && ov_lm & L_MAR_TOP == 0 {
                    row = row.margin_top(Length::calc(calc_field::MARGIN_TOP));
                }
                if ct.get(calc_field::MARGIN_RIGHT).is_some() && ov_lm & L_MAR_RIGHT == 0 {
                    row = row.margin_right(Length::calc(calc_field::MARGIN_RIGHT));
                }
                if ct.get(calc_field::MARGIN_BOTTOM).is_some() && ov_lm & L_MAR_BOTTOM == 0 {
                    row = row.margin_bottom(Length::calc(calc_field::MARGIN_BOTTOM));
                }
                if ct.get(calc_field::MARGIN_LEFT).is_some() && ov_lm & L_MAR_LEFT == 0 {
                    row = row.margin_left(Length::calc(calc_field::MARGIN_LEFT));
                }
            }
            let _ = row;
        }

        if let Some(hook) = self.extra.as_deref().and_then(|e| e.layout_ext_hook.0) {
            hook(self, None, None, tx, node, overrides, EXT_PHASE_LAYOUT);
        }
    }

    fn apply_visual_scalars(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let vm = (self.style_mask.bits() & S_VISUAL_BITS) & !ov_sm;
        if vm != 0 {
            let s = &self.style;
            let mut vis = tx.edit::<Visual>(node);
            if vm & S_BG != 0 { vis = vis.background(Rgba::from(s.background)); }
            if vm & S_BORDER_COLOR != 0 { vis = vis.border_color(Rgba::from(s.border_color)); }
            if vm & S_BORDER_WIDTH != 0 { vis = vis.border_width(s.border_width); }
            if vm & S_BORDER_RADIUS != 0 { vis = vis.border_radius(s.border_radius); }
            if vm & S_CORNER_CURVE != 0 { vis = vis.corner_curve(s.corner_curve); }
            if vm & S_CORNER_SHAPE != 0 { vis = vis.corner_shape(s.corner_shape); }
            if vm & S_BORDER_STYLE != 0 { vis = vis.border_style(s.border_style); }
            if vm & S_OUTLINE_STYLE != 0 { vis = vis.outline_style(s.outline_style); }
            if vm & S_CORNERS_LOGICAL != 0 { vis = vis.corners_logical(s.corners_logical); }
            if vm & S_COLOR_SCHEME != 0 { vis = vis.color_scheme(s.color_scheme); }
            if vm & S_OUTLINE_COLOR != 0 { vis = vis.outline_color(Rgba::from(s.outline_color)); }
            if vm & S_OUTLINE_WIDTH != 0 { vis = vis.outline_width(s.outline_width); }
            if vm & S_OUTLINE_OFFSET != 0 { vis = vis.outline_offset(s.outline_offset); }
            if vm & S_OPACITY != 0 { vis = vis.opacity(s.opacity); }
            if vm & S_Z_INDEX != 0 { vis = vis.z_index(s.z_index.map(|z| z.0)); }
            let _ = vis;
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
        if let Some(v) = self.visibility { tx.edit::<Visual>(node).visibility(v); }
        if let Some(iso) = self.extra.as_deref().and_then(|e| e.isolation) {
            tx.edit::<Visual>(node).isolation(iso);
        }
    }

    #[inline]
    fn has_visual_extras(&self) -> bool {
        self.extra.as_deref().is_some_and(|e| {
            e.box_shadows.is_some()
                || e.background_fill.is_some()
                || e.clip_path.is_some()
                || e.border_shape.is_some()
                || e.box_borders.is_some()
                || e.filter.is_some()
                || e.backdrop_filter.is_some()
        })
    }

    fn apply_visual_layer_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_visual_scalars(tx, node, overrides);
        if self.has_visual_extras() {
            self.apply_visual_extras_initial(tx, node, overrides);
        }
    }

    fn apply_visual_layer_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_visual_scalars(tx, node, overrides);
        if self.has_visual_extras() {
            self.apply_visual_extras_diff(prev, prev_overrides, tx, node, overrides);
        }
    }

    fn apply_typography_fields(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
        write_ff: Option<&str>,
        write_fv: Option<&FontVariations>,
    ) {
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let tm = (self.style_mask.bits() & S_TYPO_BITS) & !ov_sm;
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
        if tm == 0 && write_ff.is_none() && write_lh.is_none() && write_ls.is_none()
            && write_fw.is_none() && write_fs.is_none() && write_ta.is_none()
            && write_ws.is_none() && write_ow.is_none() && write_td.is_none()
            && write_tt.is_none() && write_us.is_none() && write_fv.is_none()
        {
            return;
        }
        let mut typo = tx.edit::<Typography>(node);
        if tm & S_TEXT_COLOR != 0 { typo = typo.color(Rgba::from(self.style.text_color)); }
        if tm & S_FONT_SIZE != 0 { typo = typo.font_size(self.style.font_size); }
        if let Some(ff) = write_ff {
            typo = if ff.is_empty() {
                typo.font_family(None)
            } else {
                typo.font_family_with(|out| nativeview_store::TextRes::write_str(out, ff))
            };
        }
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

    fn apply_typography_layer_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let write_ff = (ov_extra & OVERRIDE_FONT_FAMILY == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_family.as_deref()))
            .flatten();
        let write_fv = (ov_extra & OVERRIDE_FONT_VARIATIONS == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_variations.as_ref()))
            .flatten();
        self.apply_typography_fields(tx, node, overrides, write_ff, write_fv);
    }

    fn apply_typography_layer_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);
        let write_ff = (ov_extra & OVERRIDE_FONT_FAMILY == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_family.as_ref()))
            .flatten()
            .filter(|ff| {
                (prev_ov_extra & OVERRIDE_FONT_FAMILY != 0)
                    || !prev.is_some_and(|p| {
                        p.extra.as_deref().and_then(|e| e.font_family.as_ref()) == Some(*ff)
                    })
            })
            .map(|ff| ff.as_ref());
        let write_fv = (ov_extra & OVERRIDE_FONT_VARIATIONS == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_variations.as_ref()))
            .flatten()
            .filter(|fv| {
                (prev_ov_extra & OVERRIDE_FONT_VARIATIONS != 0)
                    || !prev.is_some_and(|p| {
                        p.extra.as_deref().and_then(|e| e.font_variations.as_ref()) == Some(*fv)
                    })
            });
        self.apply_typography_fields(tx, node, overrides, write_ff, write_fv);
    }

    /// Writes this [`TypedStyle`] directly into `node`'s `NodeStore` word tables with zero CSS
    /// string parsing.
    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.apply_initial_to_tx(tx, node, None);
    }

    /// Writes this [`TypedStyle`] onto a freshly styled `node` (no prior style diffing), masking
    /// out every standalone fast-lane override in `overrides`.
    ///
    /// Static-only callers use this path so `prev` comparison and diff-clearing code stays
    /// unlinked when no reactive style exists in the binary.
    pub fn apply_initial_to_tx(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.debug_assert_lazy_hooks();
        self.apply_style_layers_initial(
            tx,
            node,
            nativeview_tables::STYLE_LAYER_ALL,
            overrides,
        );
        self.apply_tail_scalars(tx, node, overrides);
        if !self.extension.is_empty() {
            self.apply_extensions_initial(tx, node, overrides);
        }
        let Some(ref extra) = self.extra else {
            return;
        };
        if let Some(hook) = extra.layout_ext_hook.0 {
            hook(self, None, None, tx, node, overrides, EXT_PHASE_GRID);
        }
        if let Some(ref cname) = extra.container_name {
            tx.edit::<nativeview_tables::tables::Responsive>(node)
                .container_name(cname.as_ref());
        }
        if extra.anchor.is_some() {
            self.apply_anchor_initial(tx, node, overrides);
        }
        if extra.text_ext.is_some() {
            self.apply_text_ext(None, tx, node);
        }
        if let Some(hook) = extra.rules_hook.0 {
            hook(self, None, None, tx, node, overrides);
        }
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
        self.debug_assert_lazy_hooks();
        self.apply_style_layers_with_prev(
            prev,
            prev_overrides,
            tx,
            node,
            nativeview_tables::STYLE_LAYER_ALL,
            overrides,
        );
        self.apply_tail_scalars(tx, node, overrides);
        if !self.extension.is_empty() {
            self.apply_extensions_diff(prev, prev_overrides, tx, node, overrides);
        }
        let Some(ref extra) = self.extra else {
            return;
        };
        if let Some(hook) = extra.layout_ext_hook.0 {
            hook(
                self,
                prev,
                prev_overrides,
                tx,
                node,
                overrides,
                EXT_PHASE_GRID,
            );
        }
        if let Some(ref cname) = extra.container_name
            && !prev.is_some_and(|p| p.container_name_value() == Some(cname.as_ref()))
        {
            tx.edit::<nativeview_tables::tables::Responsive>(node)
                .container_name(cname.as_ref());
        }
        if extra.anchor.is_some() {
            self.apply_anchor_diff(prev, prev_overrides, tx, node, overrides);
        }
        if extra.text_ext.is_some() {
            self.apply_text_ext(prev, tx, node);
        }
        if let Some(hook) = extra.rules_hook.0 {
            hook(self, prev, prev_overrides, tx, node, overrides);
        }
    }
}
