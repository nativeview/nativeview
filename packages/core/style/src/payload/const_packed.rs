//! Compile-time pre-validated [`ConstPackedStyle`] (`Copy`, `'static`, 0 heap allocations)
//! with O(1) `ptr::eq` skip, zero-alloc `StyleOverrideMask`-aware application, zero-alloc
//! word-level diff-clearing, and cold-path [`TypedStyle`] interop.

use core::sync::atomic::{AtomicBool, Ordering};

use nativeview_abi::table::{TableKey, MAX_TABLE_WORDS, NO_VAL_WORD};
use nativeview_abi::ColorRgba;
use nativeview_store::{
    FlatResource, NodeId, NvTable, Prop, RowPatch, RowPatchView, ScalarField, Transaction,
    SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::tables::{
    GridItem, GridLayout, Interaction, Layout, Responsive, Transform, Typography, Visual,
};

use crate::mask::overrides::{
    ExtraOverrideMask, StyleOverrideMask, OVERRIDE_BACKGROUND_FILL, OVERRIDE_BORDER_SHAPE,
    OVERRIDE_BOX_BORDERS,
    OVERRIDE_BOX_SHADOWS, OVERRIDE_CAPTURE_MODE, OVERRIDE_CLIP_PATH, OVERRIDE_CURSOR,
    OVERRIDE_FLEX_WRAP, OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE, OVERRIDE_FONT_VARIATIONS,
    OVERRIDE_FONT_WEIGHT, OVERRIDE_HIT_OUTSET, OVERRIDE_IS_GROUP, OVERRIDE_IS_PEER,
    OVERRIDE_LETTER_SPACING, OVERRIDE_LINE_HEIGHT, OVERRIDE_MASK_IMAGE, OVERRIDE_MIX_BLEND_MODE,
    OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y, OVERRIDE_POINTER_EVENTS,
    OVERRIDE_SCROLL_SNAP_ALIGN, OVERRIDE_SCROLL_SNAP_STOP, OVERRIDE_SHOW_ON, OVERRIDE_TEXT_ALIGN,
    OVERRIDE_TEXT_DECORATION, OVERRIDE_TEXT_TRANSFORM, OVERRIDE_TOUCH_ACTION, OVERRIDE_TRANSFORM,
    OVERRIDE_USER_SELECT, OVERRIDE_WHITE_SPACE,
};
use crate::mask::{
    LayoutExtMask, LayoutMask, StyleMask, E_ASPECT_RATIO, E_CALC_EXPRS, E_COL_GAP,
    E_CONTAINER_TYPE, E_DIRECTION, E_DISPLAY, E_FLEX_BASIS, E_GRID_AUTO_COLS, E_GRID_AUTO_FLOW,
    E_GRID_AUTO_ROWS, E_GRID_COLS, E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY,
    E_GRID_ROWS, E_GRID_ROW_ITEM, E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP,
    E_MAR_INLINE_END, E_MAR_INLINE_START, E_ORDER, E_PAD_INLINE_END, E_PAD_INLINE_START,
    E_PAD_PHYS_X, E_POSITION, E_ROW_GAP, L_ALIGN_ITEMS, L_ALIGN_SELF, L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK,
    L_GAP, L_HEIGHT, L_JUSTIFY, L_MAR_BOTTOM, L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAX_HEIGHT,
    L_MAX_WIDTH, L_MIN_HEIGHT, L_MIN_WIDTH, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP,
    L_WIDTH, S_BG, S_BORDER_COLOR, S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_BORDER_STYLE,
    S_BORDER_WIDTH, S_COLOR_SCHEME, S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_RADIUS_MODE,
    S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY,
    S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_Z_INDEX,
};
use crate::{StylePayload, TypedStyle};

static CORE_TABLES_REGISTERED: AtomicBool = AtomicBool::new(false);

#[inline(always)]
fn ensure_core_tables_registered() {
    if !CORE_TABLES_REGISTERED.load(Ordering::Acquire) {
        nativeview_tables::tables::register_core_tables();
        CORE_TABLES_REGISTERED.store(true, Ordering::Release);
    }
}

/// Compile-time pre-validated flat [`RowPatch`] style descriptor (`Copy`, `'static`, 0 heap allocs).
///
/// Emitted into `.rodata` by `tw!`, `class: "..."`, and `recipe!` for pure scalar and
/// semantic-color utility classes — eliminating `OnceLock`, `Arc`, and runtime `TypedStyle`
/// construction entirely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstPackedStyle {
    words: &'static [u32],
    layout_mask: LayoutMask,
    style_mask: StyleMask,
    layout_ext_mask: LayoutExtMask,
    extra_mask: ExtraOverrideMask,
    has_semantic_colors: bool,
    #[cfg(feature = "origins")]
    pub(crate) place: nativeview_store::origins::Place,
    /// The class literals this is made of, when there is more than one.
    #[cfg(feature = "origins")]
    pub(crate) layers: &'static [ConstPackedStyle],
}

impl ConstPackedStyle {
    /// Empty [`ConstPackedStyle`] writing zero tables.
    pub const EMPTY: Self = Self::from_validated(&[0], 0, 0, 0, 0);

    /// Validates `words` at compile time via [`RowPatch::validate_words`] and constructs a
    /// [`ConstPackedStyle`] descriptor.
    #[inline]
    #[crate::origins(callers)]
    pub const fn from_validated(
        words: &'static [u32],
        layout_mask: u32,
        style_mask: u32,
        layout_ext_mask: u32,
        extra_mask: u64,
    ) -> Self {
        assert!(
            RowPatch::validate_words(words),
            "ConstPackedStyle: invalid flat RowPatch words"
        );
        let has_semantic_colors = RowPatch::words_have_semantic_colors(words);
        Self {
            words,
            layout_mask: LayoutMask::from_bits(layout_mask),
            style_mask: StyleMask::from_bits(style_mask),
            layout_ext_mask: LayoutExtMask::from_bits(layout_ext_mask),
            extra_mask: ExtraOverrideMask::from_bits(extra_mask),
            has_semantic_colors,
            #[cfg(feature = "origins")]
            place: core::panic::Location::caller(),
            #[cfg(feature = "origins")]
            layers: &[],
        }
    }

    /// The style with `layers` as the class literals it is made of (`recipe!`).
    #[cfg(feature = "origins")]
    #[doc(hidden)]
    pub const fn made_of(self, layers: &'static [Self]) -> Self {
        Self { layers, ..self }
    }

    /// Raw validated flat `u32` word slice.
    #[inline(always)]
    pub const fn words(&self) -> &'static [u32] {
        self.words
    }

    /// Zero-copy [`RowPatchView`] over [`Self::words`].
    #[inline(always)]
    pub const fn patch_view(&self) -> RowPatchView<'static> {
        RowPatchView::from_validated_words(self.words)
    }

    /// Returns `true` when this descriptor writes zero table operations.
    #[inline(always)]
    pub const fn is_empty(&self) -> bool {
        self.patch_view().is_empty()
    }

    /// Returns `true` when any word operation encodes [`nativeview_store::WordOpKind::SemanticColor`].
    #[inline(always)]
    pub const fn has_semantic_colors(&self) -> bool {
        self.has_semantic_colors
    }

    /// Core `LayoutMask` bits written by this descriptor.
    #[inline(always)]
    pub const fn layout_mask(&self) -> LayoutMask {
        self.layout_mask
    }

    /// Core `StyleMask` bits written by this descriptor.
    #[inline(always)]
    pub const fn style_mask(&self) -> StyleMask {
        self.style_mask
    }

    /// Extended `LayoutExtMask` bits written by this descriptor.
    #[inline(always)]
    pub const fn layout_ext_mask(&self) -> LayoutExtMask {
        self.layout_ext_mask
    }

    /// Extra `OVERRIDE_*` bits written by this descriptor.
    #[inline(always)]
    pub const fn extra_mask(&self) -> u64 {
        self.extra_mask.bits()
    }

    /// Returns `true` if any field written by `self` overlaps a standalone override in `ov`
    /// (including logical-vs-physical padding/margin/gap cross-overrides).
    #[inline]
    pub const fn conflicts_with_overrides(&self, ov: &StyleOverrideMask) -> bool {
        let lm = self.layout_mask.bits();
        let em = self.layout_ext_mask.bits();
        let ov_lm = ov.layout.bits();
        let ov_em = ov.layout_ext.bits();
        if (lm & ov_lm) != 0
            || (self.style_mask.bits() & ov.effective_style_bits()) != 0
            || (em & ov_em) != 0
            || self.extra_mask.intersects(ov.extra)
        {
            return true;
        }
        ((lm & L_PAD_LEFT) != 0 && (ov_em & (E_PAD_INLINE_START | E_PAD_PHYS_X)) != 0)
            || ((lm & L_PAD_RIGHT) != 0 && (ov_em & (E_PAD_INLINE_END | E_PAD_PHYS_X)) != 0)
            || ((lm & L_MAR_LEFT) != 0 && (ov_em & E_MAR_INLINE_START) != 0)
            || ((lm & L_MAR_RIGHT) != 0 && (ov_em & E_MAR_INLINE_END) != 0)
            || ((lm & L_GAP) != 0 && (ov_em & (E_ROW_GAP | E_COL_GAP)) != 0)
            || ((em & (E_PAD_INLINE_START | E_PAD_PHYS_X)) != 0 && (ov_lm & L_PAD_LEFT) != 0)
            || ((em & (E_PAD_INLINE_END | E_PAD_PHYS_X)) != 0 && (ov_lm & L_PAD_RIGHT) != 0)
            || ((em & E_MAR_INLINE_START) != 0 && (ov_lm & L_MAR_LEFT) != 0)
            || ((em & E_MAR_INLINE_END) != 0 && (ov_lm & L_MAR_RIGHT) != 0)
            || ((em & (E_ROW_GAP | E_COL_GAP)) != 0 && (ov_lm & L_GAP) != 0)
    }

    /// Applies `self` directly onto `node` via a single zero-allocation `tx.apply_row_patch`.
    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.apply_to_tx_with_palette(tx, node, None, None);
    }

    /// Applies `self` onto `node` with optional fallback semantic palette and standalone
    /// [`StyleOverrideMask`] masking (zero heap allocations on both unmasked and masked paths).
    #[inline]
    pub fn apply_to_tx_with_palette(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if self.is_empty() {
            return;
        }
        #[cfg(feature = "origins")]
        let _style = self.shown_on(tx, node);
        ensure_core_tables_registered();
        match overrides {
            Some(ov) if self.conflicts_with_overrides(ov) => {
                tx.apply_row_patch_masked_with_palette(
                    node,
                    self.patch_view(),
                    fallback_palette,
                    &mut |key, out| override_word_masks(key, ov, out),
                );
            }
            _ => {
                tx.apply_trusted_const_patch(
                    node,
                    self.patch_view(),
                    self.has_semantic_colors,
                    fallback_palette,
                );
            }
        }
    }

    /// Applies `self` with O(1) pointer-identity skip when `prev` points to the same static word
    /// slice, `prev_overrides == overrides`, and no dynamic fallback palette needs re-resolution;
    /// otherwise runs fused single-pass two-pointer merge-join switch (unmasked fast path) or
    /// masked diff-clear + apply. Returns `true` when applied, `false` when skipped.
    #[inline]
    pub fn apply_with_prev(
        &self,
        prev: Option<&ConstPackedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        overrides: Option<&StyleOverrideMask>,
    ) -> bool {
        let same_overrides = prev_overrides == overrides;
        let palette_may_have_changed = self.has_semantic_colors && fallback_palette.is_some();
        if same_overrides
            && !palette_may_have_changed
            && let Some(p) = prev
            && core::ptr::eq(p.words.as_ptr(), self.words.as_ptr())
            && p.words.len() == self.words.len()
            && self.is_from_the_place_of(p)
        {
            return false;
        }
        if let Some(p) = prev {
            let unmasked = match overrides {
                None => true,
                Some(ov) => ov.is_empty(),
            };
            if unmasked {
                #[cfg(feature = "origins")]
                let _style = {
                    drop(p.gone_from(tx, node));
                    self.shown_on(tx, node)
                };
                ensure_core_tables_registered();
                let mut detach_cb = |key: TableKey| can_detach_style_table(key, None);
                tx.switch_trusted_const_patch(
                    node,
                    p.patch_view(),
                    self.patch_view(),
                    self.has_semantic_colors,
                    fallback_palette,
                    &mut detach_cb,
                );
                return true;
            }
            p.clear_diff_from(Some(self), tx, node, overrides);
        }
        self.apply_to_tx_with_palette(tx, node, fallback_palette, overrides);
        true
    }

    /// Zero-allocation word-level diff-clear against `next` (or full clear when `next` is `None`),
    /// restoring exact [`nativeview_store::TableDesc::defaults`], clearing dropped inherited
    /// word-0 explicit bits, and unbinding dropped semantic colors in `TokenTable`.
    #[inline]
    pub fn clear_diff_from(
        &self,
        next: Option<&ConstPackedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if self.is_empty() {
            return;
        }
        #[cfg(feature = "origins")]
        let _style = self.gone_from(tx, node);
        ensure_core_tables_registered();
        let next_view = next.map(Self::patch_view);
        let mut detach_cb = |key: TableKey| can_detach_style_table(key, overrides);
        if let Some(ov) = overrides
            && (self.conflicts_with_overrides(ov) || !ov.is_empty())
        {
            let mut mask_cb = |key: TableKey, out: &mut [u32; MAX_TABLE_WORDS]| {
                override_word_masks(key, ov, out);
            };
            tx.clear_row_patch_diff(
                node,
                self.patch_view(),
                next_view,
                Some(&mut mask_cb),
                Some(&mut detach_cb),
            );
            return;
        }
        tx.clear_row_patch_diff(
            node,
            self.patch_view(),
            next_view,
            None,
            Some(&mut detach_cb),
        );
    }

    /// Clears fields written by `self` that are not written by `next` (`TypedStyle`), used for
    /// mixed reactive transitions (`ConstPacked -> Owned/Packed/Static`).
    pub fn clear_diff_against_typed(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let Some(next_style) = next else {
            self.clear_diff_from(None, tx, node, overrides);
            return;
        };
        #[cfg(feature = "origins")]
        let _style = self.gone_from(tx, node);
        let payload = StylePayload::from_typed_style(next_style);
        let mut next_words = Vec::new();
        let next_view = if payload.patch.write_words(&mut next_words) {
            Some(RowPatchView::from_validated_words(&next_words))
        } else {
            None
        };
        ensure_core_tables_registered();
        let mut detach_cb = |key: TableKey| can_detach_style_table(key, overrides);
        if let Some(ov) = overrides
            && !ov.is_empty()
        {
            let mut mask_cb = |key: TableKey, out: &mut [u32; MAX_TABLE_WORDS]| {
                override_word_masks(key, ov, out);
            };
            tx.clear_row_patch_diff(
                node,
                self.patch_view(),
                next_view,
                Some(&mut mask_cb),
                Some(&mut detach_cb),
            );
            return;
        }
        tx.clear_row_patch_diff(
            node,
            self.patch_view(),
            next_view,
            None,
            Some(&mut detach_cb),
        );
    }

    /// Decodes this flat [`ConstPackedStyle`] back into an equivalent [`TypedStyle`] (cold path
    /// used by [`crate::StyleSpec::resolve`], [`crate::StyleSpec::merge`], and mixed transitions).
    #[inline]
    pub fn to_typed_style(
        &self,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    ) -> TypedStyle {
        let style = super::decode::decode_patch_to_typed_style(self.patch_view(), palette);
        #[cfg(feature = "origins")]
        let style = self.origins_of_decoded(style);
        style
    }
}

#[inline]
fn can_detach_style_table(key: TableKey, overrides: Option<&StyleOverrideMask>) -> bool {
    let Some(ov) = overrides else {
        return key == Layout::DESC.key
            || key == Visual::DESC.key
            || key == Typography::DESC.key
            || key == Transform::DESC.key
            || key == GridLayout::DESC.key
            || key == GridItem::DESC.key;
    };
    if key == Layout::DESC.key {
        !ov.has_any_layout_table_override()
    } else if key == Visual::DESC.key {
        !ov.has_any_visual_table_override()
    } else if key == Typography::DESC.key {
        !ov.has_any_typography_table_override()
    } else if key == Transform::DESC.key {
        !ov.has_transform()
    } else if key == GridLayout::DESC.key {
        (ov.layout_ext.bits() & E_GRID_LAYOUT_ANY) == 0
    } else if key == GridItem::DESC.key {
        (ov.layout_ext.bits() & E_GRID_ITEM_ANY) == 0
    } else {
        false
    }
}

#[inline]
fn mark_prop_mask<T: NvTable, V: ScalarField>(
    out: &mut [u32; MAX_TABLE_WORDS],
    prop: Prop<T, V>,
) {
    out[prop.word() as usize] |= prop.mask();
    if prop.val_word() != NO_VAL_WORD {
        out[prop.val_word() as usize] = u32::MAX;
    }
    let eb = prop.explicit_bit();
    if eb < 32 {
        out[0] |= 1u32 << eb;
    }
}

/// Fills `out` with the exact per-word bitmasks blocked by standalone fast-lane `ov` for table
/// `key` (zero heap allocations).
pub(crate) fn override_word_masks(
    key: TableKey,
    ov: &StyleOverrideMask,
    out: &mut [u32; MAX_TABLE_WORDS],
) {
    if key == Layout::DESC.key {
        let lm = ov.layout.bits();
        let em = ov.layout_ext.bits();
        let ex = ov.extra;
        if lm & L_WIDTH != 0 { mark_prop_mask(out, Layout::WIDTH); }
        if lm & L_HEIGHT != 0 { mark_prop_mask(out, Layout::HEIGHT); }
        if lm & L_MIN_WIDTH != 0 { mark_prop_mask(out, Layout::MIN_WIDTH); }
        if lm & L_MIN_HEIGHT != 0 { mark_prop_mask(out, Layout::MIN_HEIGHT); }
        if lm & L_MAX_WIDTH != 0 { mark_prop_mask(out, Layout::MAX_WIDTH); }
        if lm & L_MAX_HEIGHT != 0 { mark_prop_mask(out, Layout::MAX_HEIGHT); }
        if lm & L_FLEX_DIR != 0 { mark_prop_mask(out, Layout::FLEX_DIRECTION); }
        if lm & L_JUSTIFY != 0 { mark_prop_mask(out, Layout::JUSTIFY_CONTENT); }
        if lm & L_ALIGN_ITEMS != 0 { mark_prop_mask(out, Layout::ALIGN_ITEMS); }
        if lm & L_ALIGN_SELF != 0 { mark_prop_mask(out, Layout::ALIGN_SELF); }
        if lm & L_FLEX_GROW != 0 { mark_prop_mask(out, Layout::FLEX_GROW); }
        if lm & L_FLEX_SHRINK != 0 { mark_prop_mask(out, Layout::FLEX_SHRINK); }
        if lm & L_GAP != 0 || em & E_ROW_GAP != 0 { mark_prop_mask(out, Layout::ROW_GAP); }
        if lm & L_GAP != 0 || em & E_COL_GAP != 0 { mark_prop_mask(out, Layout::COLUMN_GAP); }
        if lm & L_PAD_TOP != 0 { mark_prop_mask(out, Layout::PADDING_TOP); }
        if lm & L_PAD_RIGHT != 0 || em & E_PAD_INLINE_END != 0 { mark_prop_mask(out, Layout::PADDING_RIGHT); }
        if lm & L_PAD_BOTTOM != 0 { mark_prop_mask(out, Layout::PADDING_BOTTOM); }
        if lm & L_PAD_LEFT != 0 || em & E_PAD_INLINE_START != 0 { mark_prop_mask(out, Layout::PADDING_LEFT); }
        if lm & L_MAR_TOP != 0 { mark_prop_mask(out, Layout::MARGIN_TOP); }
        if lm & L_MAR_RIGHT != 0 || em & E_MAR_INLINE_END != 0 { mark_prop_mask(out, Layout::MARGIN_RIGHT); }
        if lm & L_MAR_BOTTOM != 0 { mark_prop_mask(out, Layout::MARGIN_BOTTOM); }
        if lm & L_MAR_LEFT != 0 || em & E_MAR_INLINE_START != 0 { mark_prop_mask(out, Layout::MARGIN_LEFT); }
        if ex & OVERRIDE_FLEX_WRAP != 0 { mark_prop_mask(out, Layout::FLEX_WRAP); }
        if ex & OVERRIDE_SCROLL_SNAP_ALIGN != 0 { mark_prop_mask(out, Layout::SCROLL_SNAP_ALIGN); }
        if ex & OVERRIDE_SCROLL_SNAP_STOP != 0 { mark_prop_mask(out, Layout::SCROLL_SNAP_STOP); }
        if em & E_DISPLAY != 0 { mark_prop_mask(out, Layout::DISPLAY); }
        if em & E_POSITION != 0 { mark_prop_mask(out, Layout::POSITION); }
        if em & E_FLEX_BASIS != 0 { mark_prop_mask(out, Layout::FLEX_BASIS); }
        if em & E_INSET_TOP != 0 { mark_prop_mask(out, Layout::INSET_TOP); }
        if em & E_INSET_RIGHT != 0 { mark_prop_mask(out, Layout::INSET_RIGHT); }
        if em & E_INSET_BOTTOM != 0 { mark_prop_mask(out, Layout::INSET_BOTTOM); }
        if em & E_INSET_LEFT != 0 { mark_prop_mask(out, Layout::INSET_LEFT); }
        if em & E_ASPECT_RATIO != 0 { mark_prop_mask(out, Layout::ASPECT_RATIO); }
        if em & E_DIRECTION != 0 { mark_prop_mask(out, Layout::DIRECTION); }
        if em & (E_PAD_INLINE_START | E_PAD_INLINE_END) != 0
            || lm & (L_PAD_LEFT | L_PAD_RIGHT) != 0
        {
            mark_prop_mask(out, Layout::PADDING_INLINE_LOGICAL);
        }
        if em & (E_MAR_INLINE_START | E_MAR_INLINE_END) != 0
            || lm & (L_MAR_LEFT | L_MAR_RIGHT) != 0
        {
            mark_prop_mask(out, Layout::MARGIN_INLINE_LOGICAL);
        }
        if em & E_CONTAINER_TYPE != 0 { mark_prop_mask(out, Layout::CONTAINER_TYPE); }
        if em & E_ORDER != 0 { mark_prop_mask(out, Layout::ORDER); }
        if em & E_CALC_EXPRS != 0 {
            out[Layout::CALC_EXPRS.word() as usize] = u32::MAX;
        }
        if em & E_PAD_PHYS_X != 0 || lm & L_PAD_LEFT != 0 {
            mark_prop_mask(out, Layout::PADDING_PHYS_LEFT);
        }
        if em & E_PAD_PHYS_X != 0 || lm & L_PAD_RIGHT != 0 {
            mark_prop_mask(out, Layout::PADDING_PHYS_RIGHT);
        }
    } else if key == Visual::DESC.key {
        let sm = ov.effective_style_bits();
        let ex = ov.extra;
        if sm & S_BG != 0 { mark_prop_mask(out, Visual::BACKGROUND); }
        if sm & S_BORDER_COLOR != 0 { mark_prop_mask(out, Visual::BORDER_COLOR); }
        if sm & S_BORDER_WIDTH != 0 { mark_prop_mask(out, Visual::BORDER_WIDTH); }
        if sm & S_BORDER_RADIUS != 0 { mark_prop_mask(out, Visual::BORDER_RADIUS); }
        if sm & S_CORNER_CURVE != 0 { mark_prop_mask(out, Visual::CORNER_CURVE); }
        if sm & S_CORNER_SHAPE != 0 { mark_prop_mask(out, Visual::CORNER_SHAPE); }
        if sm & S_BORDER_STYLE != 0 { mark_prop_mask(out, Visual::BORDER_STYLE); }
        if sm & S_OUTLINE_STYLE != 0 { mark_prop_mask(out, Visual::OUTLINE_STYLE); }
        if sm & S_CORNERS_LOGICAL != 0 { mark_prop_mask(out, Visual::CORNERS_LOGICAL); }
        if sm & S_CORNER_RADIUS_MODE != 0 { mark_prop_mask(out, Visual::CORNER_RADIUS_MODE); }
        if sm & S_BORDER_CORNER_JOIN != 0 { mark_prop_mask(out, Visual::BORDER_CORNER_JOIN); }
        if sm & S_COLOR_SCHEME != 0 { mark_prop_mask(out, Visual::COLOR_SCHEME); }
        if sm & S_OUTLINE_COLOR != 0 { mark_prop_mask(out, Visual::OUTLINE_COLOR); }
        if sm & S_OUTLINE_WIDTH != 0 { mark_prop_mask(out, Visual::OUTLINE_WIDTH); }
        if sm & S_OUTLINE_OFFSET != 0 { mark_prop_mask(out, Visual::OUTLINE_OFFSET); }
        if sm & S_OPACITY != 0 { mark_prop_mask(out, Visual::OPACITY); }
        if sm & S_Z_INDEX != 0 { mark_prop_mask(out, Visual::Z_INDEX); }
        if ex & OVERRIDE_OVERFLOW_X != 0 { mark_prop_mask(out, Visual::OVERFLOW_X); }
        if ex & OVERRIDE_OVERFLOW_Y != 0 { mark_prop_mask(out, Visual::OVERFLOW_Y); }
        if ex & OVERRIDE_MIX_BLEND_MODE != 0 { mark_prop_mask(out, Visual::MIX_BLEND_MODE); }
        if ex & OVERRIDE_BOX_SHADOWS != 0 {
            out[Visual::BOX_SHADOWS.word() as usize] = u32::MAX;
        }
        if ex & OVERRIDE_BACKGROUND_FILL != 0 {
            out[Visual::BACKGROUND_FILL.word() as usize] = u32::MAX;
        }
        if ex & OVERRIDE_CLIP_PATH != 0 {
            out[Visual::CLIP_PATH.word() as usize] = u32::MAX;
        }
        if ex & OVERRIDE_BORDER_SHAPE != 0 {
            out[Visual::BORDER_SHAPE.word() as usize] = u32::MAX;
        }
        if ex & OVERRIDE_BOX_BORDERS != 0 {
            out[Visual::BOX_BORDERS.word() as usize] = u32::MAX;
        }
        if ex & OVERRIDE_MASK_IMAGE != 0 {
            out[Visual::MASK_IMAGE.word() as usize] = u32::MAX;
        }
    } else if key == Typography::DESC.key {
        let sm = ov.effective_style_bits();
        let ex = ov.extra;
        if sm & S_TEXT_COLOR != 0 { mark_prop_mask(out, Typography::COLOR); }
        if sm & S_FONT_SIZE != 0 { mark_prop_mask(out, Typography::FONT_SIZE); }
        if ex & OVERRIDE_LINE_HEIGHT != 0 { mark_prop_mask(out, Typography::LINE_HEIGHT); }
        if ex & OVERRIDE_LETTER_SPACING != 0 { mark_prop_mask(out, Typography::LETTER_SPACING); }
        if ex & OVERRIDE_FONT_WEIGHT != 0 { mark_prop_mask(out, Typography::FONT_WEIGHT); }
        if ex & OVERRIDE_FONT_STYLE != 0 { mark_prop_mask(out, Typography::FONT_STYLE); }
        if ex & OVERRIDE_TEXT_ALIGN != 0 { mark_prop_mask(out, Typography::TEXT_ALIGN); }
        if ex & OVERRIDE_WHITE_SPACE != 0 { mark_prop_mask(out, Typography::WHITE_SPACE); }
        if ex & OVERRIDE_OVERFLOW_WRAP != 0 { mark_prop_mask(out, Typography::OVERFLOW_WRAP); }
        if ex & OVERRIDE_TEXT_DECORATION != 0 { mark_prop_mask(out, Typography::TEXT_DECORATION); }
        if ex & OVERRIDE_TEXT_TRANSFORM != 0 { mark_prop_mask(out, Typography::TEXT_TRANSFORM); }
        if ex & OVERRIDE_USER_SELECT != 0 { mark_prop_mask(out, Typography::USER_SELECT); }
        if ex & OVERRIDE_FONT_FAMILY != 0 {
            out[Typography::FONT_FAMILY.word() as usize] = u32::MAX;
            out[0] |= Typography::FONT_FAMILY.explicit_mask();
        }
        if ex & OVERRIDE_FONT_VARIATIONS != 0 {
            out[Typography::FONT_VARIATIONS.word() as usize] = u32::MAX;
            out[0] |= Typography::FONT_VARIATIONS.explicit_mask();
        }
    } else if key == Interaction::DESC.key {
        let ex = ov.extra;
        if ex & OVERRIDE_CURSOR != 0 { mark_prop_mask(out, Interaction::CURSOR); }
        if ex & OVERRIDE_CAPTURE_MODE != 0 { mark_prop_mask(out, Interaction::CAPTURE_MODE); }
        if ex & OVERRIDE_TOUCH_ACTION != 0 { mark_prop_mask(out, Interaction::TOUCH_ACTION); }
        if ex & OVERRIDE_HIT_OUTSET != 0 {
            mark_prop_mask(out, Interaction::HIT_OUTSET_TOP);
            mark_prop_mask(out, Interaction::HIT_OUTSET_RIGHT);
            mark_prop_mask(out, Interaction::HIT_OUTSET_BOTTOM);
            mark_prop_mask(out, Interaction::HIT_OUTSET_LEFT);
        }
        if ex & OVERRIDE_POINTER_EVENTS != 0 { mark_prop_mask(out, Interaction::POINTER_EVENTS); }
        if ex & OVERRIDE_IS_GROUP != 0 { mark_prop_mask(out, Interaction::IS_GROUP); }
        if ex & OVERRIDE_IS_PEER != 0 { mark_prop_mask(out, Interaction::IS_PEER); }
    } else if key == Transform::DESC.key {
        if ov.extra & OVERRIDE_TRANSFORM != 0 {
            for w in out.iter_mut().take(Transform::DESC.words()) {
                *w = u32::MAX;
            }
        }
    } else if key == GridItem::DESC.key {
        let em = ov.layout_ext.bits();
        if em & E_GRID_COL_ITEM != 0 {
            mark_prop_mask(out, GridItem::COLUMN_START);
            mark_prop_mask(out, GridItem::COLUMN_END);
        }
        if em & E_GRID_ROW_ITEM != 0 {
            mark_prop_mask(out, GridItem::ROW_START);
            mark_prop_mask(out, GridItem::ROW_END);
        }
    } else if key == GridLayout::DESC.key {
        let em = ov.layout_ext.bits();
        if em & E_GRID_AUTO_FLOW != 0 {
            mark_prop_mask(out, GridLayout::AUTO_FLOW);
        }
        if em & E_GRID_COLS != 0 {
            out[GridLayout::TEMPLATE_COLUMNS.word() as usize] = u32::MAX;
        }
        if em & E_GRID_ROWS != 0 {
            out[GridLayout::TEMPLATE_ROWS.word() as usize] = u32::MAX;
        }
        if em & E_GRID_AUTO_COLS != 0 {
            out[GridLayout::AUTO_COLUMNS.word() as usize] = u32::MAX;
        }
        if em & E_GRID_AUTO_ROWS != 0 {
            out[GridLayout::AUTO_ROWS.word() as usize] = u32::MAX;
        }
    } else if key == Responsive::DESC.key && ov.extra & OVERRIDE_SHOW_ON != 0 {
        mark_prop_mask(out, Responsive::SHOW_ON_WIDTHS);
        mark_prop_mask(out, Responsive::SHOW_ON_ENV);
    }
}
