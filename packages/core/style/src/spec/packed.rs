//! Pre-baked [`PackedStyle`] pairing a resolved [`TypedStyle`] with flat [`RowPatch`] words for
//! O(1) static application and `Arc::ptr_eq` diff skipping.

use std::sync::Arc;

use nativeview_store::{FlatResource, Length, NodeId, Rgba, RowPatch, RowPatchView, Transaction};
use nativeview_tables::{dim_to_length, StylePatchExt};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Direction, GridItem, Interaction, Layout, Responsive, Typography, Visual,
};

use crate::mask::{
    E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION, E_DISPLAY, E_FLEX_BASIS,
    E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY, E_GRID_ROW_ITEM, E_INSET_BOTTOM,
    E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP, E_LAYOUT_TABLE_BITS, E_MAR_INLINE_END,
    E_MAR_INLINE_START, E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_POSITION, E_ROW_GAP,
    L_ALIGN_ITEMS, L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT,
    L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT, L_MAX_WIDTH,
    L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_WIDTH, OV_X,
    OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_STYLE, S_BORDER_WIDTH, S_COLOR_SCHEME,
    S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY, S_OUTLINE_COLOR,
    S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS, S_VISUAL_BITS,
    S_Z_INDEX,
};
use crate::{pack_media_query, StyleOverrideMask, TypedStyle};

/// Resolved [`TypedStyle`] paired with a pre-baked flat [`RowPatch`] for O(1) static application
/// and `Arc::ptr_eq` diff skipping.
#[derive(Debug, Clone, PartialEq)]
pub struct PackedStyle {
    style: TypedStyle,
    patch: RowPatch,
    patch_words: Box<[u32]>,
    is_pure_patch: bool,
}

impl PackedStyle {
    /// Bakes `style` into a [`PackedStyle`] with pre-encoded scalar [`RowPatch`] words.
    pub fn from_style(style: TypedStyle) -> Self {
        let (patch, is_pure_patch) = bake_row_patch(&style);
        let mut words = Vec::new();
        let encoded = patch.write_words(&mut words);
        let is_pure = is_pure_patch && encoded;
        let patch_words = if encoded {
            words.into_boxed_slice()
        } else {
            Box::new([0])
        };
        Self {
            style,
            patch,
            patch_words,
            is_pure_patch: is_pure,
        }
    }

    /// Convenience constructor wrapping [`Self::from_style`] in an [`Arc`].
    #[inline]
    pub fn new_arc(style: TypedStyle) -> Arc<Self> {
        Arc::new(Self::from_style(style))
    }

    /// Borrows the underlying resolved [`TypedStyle`].
    #[inline]
    pub fn style(&self) -> &TypedStyle {
        &self.style
    }

    /// Borrows the pre-baked scalar [`RowPatch`].
    #[inline]
    pub fn row_patch(&self) -> &RowPatch {
        &self.patch
    }

    /// Borrows a zero-copy [`RowPatchView`] over the pre-encoded flat `u32` words.
    #[inline]
    pub fn patch_view(&self) -> RowPatchView<'_> {
        RowPatchView::from_validated_words(&self.patch_words)
    }

    /// Returns `true` when every property in this style is captured by [`Self::patch_view`]
    /// (allowing single-call `tx.apply_row_patch` with zero resource/string/rule passes).
    #[inline]
    pub const fn is_pure_patch(&self) -> bool {
        self.is_pure_patch
    }

    /// Applies this packed style to `node` using the fast pre-baked [`RowPatchView`] path when
    /// possible, or full [`TypedStyle::apply_to_tx`] when resources/rules/extensions are present.
    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        if self.is_pure_patch {
            if !self.patch_view().is_empty() {
                tx.apply_row_patch(node, self.patch_view());
            }
        } else {
            self.style.apply_to_tx(tx, node);
        }
    }

    /// Applies `self` with diff-clearing against `prev` and `StyleOverrideMask` masking, using the
    /// pre-baked [`RowPatchView`] fast path when `prev` and `overrides` are absent and
    /// `self.is_pure_patch()`.
    #[inline]
    pub fn apply_to_tx_with_prev(
        &self,
        prev: Option<&Self>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_to_tx_with_prev_and_overrides(prev, None, tx, node, overrides);
    }

    /// Full diff-apply contract honoring both `prev` and `prev_overrides` so newly unmasked
    /// scalar/resource/extension fields are rewritten cleanly.
    #[inline]
    pub fn apply_to_tx_with_prev_and_overrides(
        &self,
        prev: Option<&Self>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if prev.is_none() && prev_overrides.is_none() && overrides.is_none() && self.is_pure_patch {
            if !self.patch_view().is_empty() {
                tx.apply_row_patch(node, self.patch_view());
            }
            return;
        }
        if let Some(p) = prev {
            p.style
                .clear_diff_from(Some(&self.style), tx, node, overrides);
        }
        self.style.apply_to_tx_with_prev_and_overrides(
            prev.map(|p| &p.style),
            prev_overrides,
            tx,
            node,
            overrides,
        );
    }

    /// Applies `next` with O(1) [`Arc::ptr_eq`] no-op skip when `prev` points to the exact same
    /// [`PackedStyle`] (zero diff work, zero allocations).
    ///
    /// If any override bit changed since `prev` was applied, call
    /// [`Self::apply_arc_with_prev_and_overrides`] so newly unmasked fields are rewritten even
    /// when `Arc::ptr_eq(prev, next)`.
    ///
    /// Returns `true` if the style was applied, or `false` if skipped via `Arc::ptr_eq`.
    #[inline]
    pub fn apply_arc_with_prev(
        next: &Arc<Self>,
        prev: Option<&Arc<Self>>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) -> bool {
        Self::apply_arc_with_prev_and_overrides(next, prev, overrides, tx, node, overrides)
    }

    /// Full `Arc`-backed diff-apply honoring both `prev_overrides` and `overrides`: skips in O(1)
    /// via `Arc::ptr_eq` only when `prev_overrides == overrides`.
    #[inline]
    pub fn apply_arc_with_prev_and_overrides(
        next: &Arc<Self>,
        prev: Option<&Arc<Self>>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) -> bool {
        let same_overrides = match (prev_overrides, overrides) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if same_overrides
            && let Some(p) = prev
            && Arc::ptr_eq(p, next)
        {
            return false;
        }
        next.apply_to_tx_with_prev_and_overrides(
            prev.map(|p| p.as_ref()),
            prev_overrides,
            tx,
            node,
            overrides,
        );
        true
    }
}

impl From<TypedStyle> for PackedStyle {
    #[inline]
    fn from(style: TypedStyle) -> Self {
        Self::from_style(style)
    }
}

pub(super) fn empty_packed_arc() -> Arc<PackedStyle> {
    static EMPTY: std::sync::LazyLock<Arc<PackedStyle>> =
        std::sync::LazyLock::new(|| PackedStyle::new_arc(TypedStyle::new()));
    Arc::clone(&EMPTY)
}

fn bake_row_patch(style: &TypedStyle) -> (RowPatch, bool) {
    let mut patch = RowPatch::new();
    let mut pure = style.semantic_colors.is_empty();

    let lm = style.layout_mask.bits();
    if lm != 0 {
        let l = &style.layout;
        if lm & L_WIDTH != 0 { patch.set(Layout::WIDTH, dim_to_length(l.width)); }
        if lm & L_HEIGHT != 0 { patch.set(Layout::HEIGHT, dim_to_length(l.height)); }
        if lm & L_MIN_WIDTH != 0 { patch.set(Layout::MIN_WIDTH, dim_to_length(l.min_width)); }
        if lm & L_MIN_HEIGHT != 0 { patch.set(Layout::MIN_HEIGHT, dim_to_length(l.min_height)); }
        if lm & L_MAX_WIDTH != 0 { patch.set(Layout::MAX_WIDTH, dim_to_length(l.max_width)); }
        if lm & L_MAX_HEIGHT != 0 { patch.set(Layout::MAX_HEIGHT, dim_to_length(l.max_height)); }
        if lm & L_FLEX_DIR != 0 { patch.set(Layout::FLEX_DIRECTION, l.flex_direction); }
        if lm & L_JUSTIFY != 0 { patch.set(Layout::JUSTIFY_CONTENT, l.justify_content.into()); }
        if lm & L_ALIGN_ITEMS != 0 { patch.set(Layout::ALIGN_ITEMS, l.align_items.into()); }
        if lm & L_ALIGN_SELF != 0 { patch.set(Layout::ALIGN_SELF, l.align_self); }
        if lm & L_FLEX_GROW != 0 { patch.set(Layout::FLEX_GROW, l.flex_grow); }
        if lm & L_FLEX_SHRINK != 0 { patch.set(Layout::FLEX_SHRINK, l.flex_shrink); }
        if lm & L_GAP != 0 {
            let g = Length::points(l.gap);
            patch.set(Layout::ROW_GAP, g);
            patch.set(Layout::COLUMN_GAP, g);
        }
        if lm & L_PAD_TOP != 0 { patch.set(Layout::PADDING_TOP, Length::points(l.padding.top)); }
        if lm & L_PAD_RIGHT != 0 { patch.set(Layout::PADDING_RIGHT, Length::points(l.padding.right)); }
        if lm & L_PAD_BOTTOM != 0 { patch.set(Layout::PADDING_BOTTOM, Length::points(l.padding.bottom)); }
        if lm & L_PAD_LEFT != 0 { patch.set(Layout::PADDING_LEFT, Length::points(l.padding.left)); }
        if lm & L_MAR_TOP != 0 { patch.set(Layout::MARGIN_TOP, Length::points(l.margin.top)); }
        if lm & L_MAR_RIGHT != 0 { patch.set(Layout::MARGIN_RIGHT, Length::points(l.margin.right)); }
        if lm & L_MAR_BOTTOM != 0 { patch.set(Layout::MARGIN_BOTTOM, Length::points(l.margin.bottom)); }
        if lm & L_MAR_LEFT != 0 { patch.set(Layout::MARGIN_LEFT, Length::points(l.margin.left)); }
    }
    if let Some(fw) = style.flex_wrap {
        patch.set(Layout::FLEX_WRAP, fw);
    }

    let em = style.layout_ext_mask.bits();
    if let Some(ext) = style.layout_ext() {
        if em & E_LAYOUT_TABLE_BITS != 0 {
            if em & E_DISPLAY != 0 { patch.set(Layout::DISPLAY, ext.display); }
            if em & E_POSITION != 0 { patch.set(Layout::POSITION, ext.position); }
            if em & E_FLEX_BASIS != 0 { patch.set(Layout::FLEX_BASIS, dim_to_length(ext.flex_basis)); }
            if em & E_INSET_TOP != 0 { patch.set(Layout::INSET_TOP, dim_to_length(ext.insets.top)); }
            if em & E_INSET_RIGHT != 0 { patch.set(Layout::INSET_RIGHT, dim_to_length(ext.insets.right)); }
            if em & E_INSET_BOTTOM != 0 { patch.set(Layout::INSET_BOTTOM, dim_to_length(ext.insets.bottom)); }
            if em & E_INSET_LEFT != 0 { patch.set(Layout::INSET_LEFT, dim_to_length(ext.insets.left)); }
            if em & E_ASPECT_RATIO != 0
                && let Some(ar) = ext.aspect_ratio
            {
                patch.set(Layout::ASPECT_RATIO, Some(ar));
            }
            if em & E_DIRECTION != 0
                && let Some(dir) = ext.direction
            {
                patch.set(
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
                patch.set(Layout::PADDING_INLINE_LOGICAL, true);
                if let Some(v) = pad_start { patch.set(Layout::PADDING_LEFT, Length::points(v)); }
                if let Some(v) = pad_end { patch.set(Layout::PADDING_RIGHT, Length::points(v)); }
            }
            let mar_start = (em & E_MAR_INLINE_START != 0)
                .then_some(ext.margin_inline.start)
                .flatten();
            let mar_end = (em & E_MAR_INLINE_END != 0)
                .then_some(ext.margin_inline.end)
                .flatten();
            if mar_start.is_some() || mar_end.is_some() {
                patch.set(Layout::MARGIN_INLINE_LOGICAL, true);
                if let Some(v) = mar_start { patch.set(Layout::MARGIN_LEFT, Length::points(v)); }
                if let Some(v) = mar_end { patch.set(Layout::MARGIN_RIGHT, Length::points(v)); }
            }
            if let Some(ref g) = ext.grid {
                if em & E_COL_GAP != 0
                    && let Some(cg) = g.column_gap
                {
                    patch.set(Layout::COLUMN_GAP, Length::points(cg));
                }
                if em & E_ROW_GAP != 0
                    && let Some(rg) = g.row_gap
                {
                    patch.set(Layout::ROW_GAP, Length::points(rg));
                }
            }
            if em & E_CONTAINER_TYPE != 0 { patch.set(Layout::CONTAINER_TYPE, ext.container_type); }
            if em & E_PAD_PHYS_X != 0 {
                patch.set(Layout::PADDING_PHYS_LEFT, ext.padding_phys_x.0);
                patch.set(Layout::PADDING_PHYS_RIGHT, ext.padding_phys_x.1);
            }
        }
        if (em & E_GRID_LAYOUT_ANY) != 0 && ext.grid.is_some() {
            pure = false;
        }
        if (em & E_GRID_ITEM_ANY) != 0 {
            if em & E_GRID_COL_ITEM != 0 {
                patch.set(GridItem::COLUMN_START, ext.grid_item.column.start);
                patch.set(GridItem::COLUMN_END, ext.grid_item.column.end);
            }
            if em & E_GRID_ROW_ITEM != 0 {
                patch.set(GridItem::ROW_START, ext.grid_item.row.start);
                patch.set(GridItem::ROW_END, ext.grid_item.row.end);
            }
        }
    }

    let vm = style.style_mask.bits() & S_VISUAL_BITS;
    if vm != 0 {
        let s = &style.style;
        if vm & S_BG != 0 { patch.set(Visual::BACKGROUND, Rgba::from(s.background)); }
        if vm & S_BORDER_COLOR != 0 { patch.set(Visual::BORDER_COLOR, Rgba::from(s.border_color)); }
        if vm & S_BORDER_WIDTH != 0 { patch.set(Visual::BORDER_WIDTH, s.border_width); }
        if vm & S_BORDER_RADIUS != 0 { patch.set(Visual::BORDER_RADIUS, s.border_radius); }
        if vm & S_CORNER_CURVE != 0 { patch.set(Visual::CORNER_CURVE, s.corner_curve); }
        if vm & S_CORNER_SHAPE != 0 { patch.set(Visual::CORNER_SHAPE, s.corner_shape); }
        if vm & S_BORDER_STYLE != 0 { patch.set(Visual::BORDER_STYLE, s.border_style); }
        if vm & S_OUTLINE_STYLE != 0 { patch.set(Visual::OUTLINE_STYLE, s.outline_style); }
        if vm & S_CORNERS_LOGICAL != 0 { patch.set(Visual::CORNERS_LOGICAL, s.corners_logical); }
        if vm & S_COLOR_SCHEME != 0 { patch.set(Visual::COLOR_SCHEME, s.color_scheme); }
        if vm & S_OUTLINE_COLOR != 0 { patch.set(Visual::OUTLINE_COLOR, Rgba::from(s.outline_color)); }
        if vm & S_OUTLINE_WIDTH != 0 { patch.set(Visual::OUTLINE_WIDTH, s.outline_width); }
        if vm & S_OUTLINE_OFFSET != 0 { patch.set(Visual::OUTLINE_OFFSET, s.outline_offset); }
        if vm & S_OPACITY != 0 { patch.set(Visual::OPACITY, s.opacity); }
        if vm & S_Z_INDEX != 0 { patch.set(Visual::Z_INDEX, s.z_index.map(|z| z.0)); }
    }
    if style.overflow_axes != 0
        && let Some((ox, oy)) = style.overflow
    {
        if style.overflow_axes & OV_X != 0 { patch.set(Visual::OVERFLOW_X, ox); }
        if style.overflow_axes & OV_Y != 0 { patch.set(Visual::OVERFLOW_Y, oy); }
    }
    if let Some(v) = style.visibility { patch.set(Visual::VISIBILITY, v); }
    if let Some(iso) = style.isolation_value() { patch.set(Visual::ISOLATION, iso); }

    let tm = style.style_mask.bits() & S_TYPO_BITS;
    if tm & S_TEXT_COLOR != 0 { patch.set(Typography::COLOR, Rgba::from(style.style.text_color)); }
    if tm & S_FONT_SIZE != 0 { patch.set(Typography::FONT_SIZE, style.style.font_size); }
    if let Some(lh) = style.line_height { patch.set(Typography::LINE_HEIGHT, lh); }
    if let Some(ls) = style.letter_spacing { patch.set(Typography::LETTER_SPACING, ls); }
    if let Some(w) = style.font_weight { patch.set(Typography::FONT_WEIGHT, w); }
    if let Some(fs) = style.font_style { patch.set(Typography::FONT_STYLE, fs); }
    if let Some(ta) = style.text_align { patch.set(Typography::TEXT_ALIGN, ta); }
    if let Some(ws) = style.white_space { patch.set(Typography::WHITE_SPACE, ws); }
    if let Some(ow) = style.overflow_wrap { patch.set(Typography::OVERFLOW_WRAP, ow); }
    if let Some(td) = style.text_decoration { patch.set(Typography::TEXT_DECORATION, td); }
    if let Some(tt) = style.text_transform { patch.set(Typography::TEXT_TRANSFORM, tt); }
    if let Some(us) = style.user_select { patch.set(Typography::USER_SELECT, us); }
    if !style.pack_text_ext(&mut patch) {
        pure = false;
    }

    if let Some(c) = style.cursor { patch.set(Interaction::CURSOR, c); }
    if let Some(pe) = style.pointer_events { patch.set(Interaction::POINTER_EVENTS, Some(pe)); }

    if let Some(ref extra) = style.extra {
        if let Some(tf) = extra.transform {
            patch = patch.transform(tf);
        }
        if let Some(cm) = extra.capture_mode { patch.set(Interaction::CAPTURE_MODE, cm); }
        if let Some(ta) = extra.touch_action { patch.set(Interaction::TOUCH_ACTION, ta); }
        if let Some(o) = extra.hit_outset {
            patch.set(Interaction::HIT_OUTSET_TOP, o.top);
            patch.set(Interaction::HIT_OUTSET_RIGHT, o.right);
            patch.set(Interaction::HIT_OUTSET_BOTTOM, o.bottom);
            patch.set(Interaction::HIT_OUTSET_LEFT, o.left);
        }
        if let Some(sa) = extra.scroll_snap_align { patch.set(Layout::SCROLL_SNAP_ALIGN, sa); }
        if let Some(ss) = extra.scroll_snap_stop { patch.set(Layout::SCROLL_SNAP_STOP, ss); }
        if let Some(g) = extra.is_group { patch.set(Interaction::IS_GROUP, g); }
        if let Some(q) = extra.show_on {
            let (w, env) = pack_media_query(q);
            patch.set(Responsive::SHOW_ON_WIDTHS, w);
            patch.set(Responsive::SHOW_ON_ENV, env);
        }
        if extra.font_family.is_some()
            || extra.font_variations.is_some()
            || extra.box_shadows.is_some()
            || extra.filter.is_some()
            || extra.backdrop_filter.is_some()
            || extra.background_fill.is_some()
            || extra.clip_path.is_some()
            || extra.border_shape.is_some()
            || extra.box_borders.is_some()
            || extra.overscroll_behavior_x.is_some()
            || extra.overscroll_behavior_y.is_some()
            || extra.overflow_anchor.is_some()
            || extra.fading_edge_length.is_some()
            || extra.scroll_snap_axis.is_some()
            || extra.scroll_snap_strictness.is_some()
            || extra.scroll_padding_top.is_some()
            || extra.scroll_padding_right.is_some()
            || extra.scroll_padding_bottom.is_some()
            || extra.scroll_padding_left.is_some()
            || extra.container_name.is_some()
            || extra.anchor.is_some()
            || extra.selector_meta.is_some()
            || extra.is_peer.is_some()
            || extra.style_rules.as_ref().is_some_and(|r| !r.is_empty())
        {
            pure = false;
        }
    }
    if !style.extension.is_empty() {
        pure = false;
    }

    (patch, pure)
}
