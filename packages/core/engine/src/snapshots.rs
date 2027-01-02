//! Value-type resolved snapshots ([`VisualSnapshot`], [`LayoutSnapshot`]) and zero-alloc
//! [`RowPatch`] / [`RowPatchView`] snapshot application helpers.

use nativeview_abi::{
    ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify, ZIndex,
};
use nativeview_store::{prop_written, NvTable, RowPatch, RowPatchView, Word};

use nativeview_tables::layout_ext::{LayoutDirection, LayoutExt, LogicalInlineEdges};
use nativeview_tables::tables::{
    AlignSelf, BlendMode, BorderCornerJoin, BorderStyle, ColorSchemeHint, CornerCurve,
    CornerRadiusMode, CornerShapeKind, Direction, GridItem, Layout, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

/// Resolved value-type snapshot of core visual + typography properties (used by motion
/// interpolation and pseudo-state resolution; derived directly from `NodeStore` word tables).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualSnapshot {
    /// Background fill color.
    pub background: ColorRgba,
    /// Foreground text color.
    pub text_color: ColorRgba,
    /// Border stroke color.
    pub border_color: ColorRgba,
    /// Border stroke width in logical points.
    pub border_width: f32,
    /// Uniform corner radius in logical points.
    pub border_radius: f32,
    /// Corner curve geometry (`Circular` arc vs `Continuous` G2 squircle).
    pub corner_curve: CornerCurve,
    /// Composable uniform corner shape (`Round`, `Squircle`, `Bevel`, `Scoop`, `Notch`, `Square`).
    pub corner_shape: CornerShapeKind,
    /// Uniform border stroke style (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
    pub border_style: BorderStyle,
    /// Outline stroke style (`Solid`, `Dashed`, `Dotted`, `Double`, `None`).
    pub outline_style: BorderStyle,
    /// When `true`, `border_shape` `BoxShape::Rect` corners encode logical `[SS, SE, EE, ES]`.
    pub corners_logical: bool,
    /// Whether corner radii are explicit or concentrically derived from the enclosing container.
    pub corner_radius_mode: CornerRadiusMode,
    /// Whether isolated 1-sided / opposite-sided solid borders clip straight (`FlatClip`) or curve (`FollowCurve`).
    pub border_corner_join: BorderCornerJoin,
    /// Per-subtree color-scheme hint for native OS controls and scrollbars.
    pub color_scheme: ColorSchemeHint,
    /// Layout-neutral outline color.
    pub outline_color: ColorRgba,
    /// Layout-neutral outline stroke thickness in logical points.
    pub outline_width: f32,
    /// Layout-neutral outline offset from the border box edge.
    pub outline_offset: f32,
    /// Element opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// CSS `mix-blend-mode` compositing mode (`BlendMode::Normal` = default).
    pub mix_blend_mode: BlendMode,
    /// Effective font size in logical points.
    pub font_size: f32,
    /// Optional explicit stacking context `z-index`.
    pub z_index: Option<ZIndex>,
}

impl VisualSnapshot {
    /// Keeps only inherited text styling: the snapshot of a node that generates no box.
    #[inline]
    pub fn without_box_paint(self) -> Self {
        Self {
            text_color: self.text_color,
            font_size: self.font_size,
            ..Self::default()
        }
    }
}

impl Default for VisualSnapshot {
    fn default() -> Self {
        Self {
            background: ColorRgba::TRANSPARENT,
            text_color: ColorRgba::BLACK,
            border_color: ColorRgba::TRANSPARENT,
            border_width: 0.0,
            border_radius: 0.0,
            corner_curve: CornerCurve::Circular,
            corner_shape: CornerShapeKind::Round,
            border_style: BorderStyle::Solid,
            outline_style: BorderStyle::Solid,
            corners_logical: false,
            corner_radius_mode: CornerRadiusMode::Explicit,
            border_corner_join: BorderCornerJoin::FlatClip,
            color_scheme: ColorSchemeHint::Auto,
            outline_color: ColorRgba::TRANSPARENT,
            outline_width: 0.0,
            outline_offset: 0.0,
            opacity: 1.0,
            mix_blend_mode: BlendMode::Normal,
            font_size: 16.0,
            z_index: None,
        }
    }
}

/// Resolved value-type snapshot of core box-layout properties (derived from `tables::Layout`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutSnapshot {
    /// Preferred outer width (`Dimension::Auto` when unconstrained).
    pub width: Dimension,
    /// Preferred outer height (`Dimension::Auto` when unconstrained).
    pub height: Dimension,
    /// Minimum outer width constraint.
    pub min_width: Dimension,
    /// Minimum outer height constraint.
    pub min_height: Dimension,
    /// Maximum outer width constraint.
    pub max_width: Dimension,
    /// Maximum outer height constraint.
    pub max_height: Dimension,
    /// Flex container main-axis direction.
    pub flex_direction: FlexDirection,
    /// Flex container main-axis content alignment.
    pub justify_content: FlexJustify,
    /// Flex container default cross-axis item alignment.
    pub align_items: FlexAlign,
    /// Item-level cross-axis alignment override (`align-self`).
    pub align_self: AlignSelf,
    /// Flex grow factor.
    pub flex_grow: f32,
    /// Flex shrink factor.
    pub flex_shrink: f32,
    /// Uniform flex/grid gutter gap in logical points.
    pub gap: f32,
    /// Resolved physical padding edge insets.
    pub padding: EdgeInsets,
    /// Resolved physical margin edge insets.
    pub margin: EdgeInsets,
}

impl Default for LayoutSnapshot {
    fn default() -> Self {
        Self {
            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_width: Dimension::Auto,
            max_height: Dimension::Auto,
            flex_direction: FlexDirection::Column,
            justify_content: FlexJustify::FlexStart,
            align_items: FlexAlign::Stretch,
            align_self: AlignSelf::Auto,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            gap: 0.0,
            padding: EdgeInsets::default(),
            margin: EdgeInsets::default(),
        }
    }
}

fn apply_visual_and_typo_words(
    v_words: &[Word],
    v_mask: &[u32],
    has_v: bool,
    t_words: &[Word],
    t_mask: &[u32],
    has_t: bool,
    style: &mut VisualSnapshot,
) {
    if has_v {
        if prop_written(v_mask, Visual::BACKGROUND) {
            style.background = ColorRgba::from(Visual::BACKGROUND.get(v_words));
        }
        if prop_written(v_mask, Visual::BORDER_WIDTH) {
            style.border_width = Visual::BORDER_WIDTH.get(v_words);
        }
        if prop_written(v_mask, Visual::BORDER_COLOR) {
            style.border_color = ColorRgba::from(Visual::BORDER_COLOR.get(v_words));
        }
        if prop_written(v_mask, Visual::BORDER_RADIUS) {
            style.border_radius = Visual::BORDER_RADIUS.get(v_words);
        }
        if prop_written(v_mask, Visual::CORNER_CURVE) {
            style.corner_curve = Visual::CORNER_CURVE.get(v_words);
        }
        if prop_written(v_mask, Visual::CORNER_SHAPE) {
            style.corner_shape = Visual::CORNER_SHAPE.get(v_words);
        }
        if prop_written(v_mask, Visual::BORDER_STYLE) {
            style.border_style = Visual::BORDER_STYLE.get(v_words);
        }
        if prop_written(v_mask, Visual::OUTLINE_STYLE) {
            style.outline_style = Visual::OUTLINE_STYLE.get(v_words);
        }
        if prop_written(v_mask, Visual::CORNERS_LOGICAL) {
            style.corners_logical = Visual::CORNERS_LOGICAL.get(v_words);
        }
        if prop_written(v_mask, Visual::CORNER_RADIUS_MODE) {
            style.corner_radius_mode = Visual::CORNER_RADIUS_MODE.get(v_words);
        }
        if prop_written(v_mask, Visual::BORDER_CORNER_JOIN) {
            style.border_corner_join = Visual::BORDER_CORNER_JOIN.get(v_words);
        }
        if prop_written(v_mask, Visual::COLOR_SCHEME) {
            style.color_scheme = Visual::COLOR_SCHEME.get(v_words);
        }
        if prop_written(v_mask, Visual::OUTLINE_WIDTH) {
            style.outline_width = Visual::OUTLINE_WIDTH.get(v_words);
        }
        if prop_written(v_mask, Visual::OUTLINE_COLOR) {
            style.outline_color = ColorRgba::from(Visual::OUTLINE_COLOR.get(v_words));
        }
        if prop_written(v_mask, Visual::OUTLINE_OFFSET) {
            style.outline_offset = Visual::OUTLINE_OFFSET.get(v_words);
        }
        if prop_written(v_mask, Visual::OPACITY) {
            style.opacity = Visual::OPACITY.get(v_words);
        }
        if prop_written(v_mask, Visual::MIX_BLEND_MODE) {
            style.mix_blend_mode = Visual::MIX_BLEND_MODE.get(v_words);
        }
        if prop_written(v_mask, Visual::Z_INDEX) {
            style.z_index = Visual::Z_INDEX.get(v_words).map(ZIndex);
        }
    }
    if has_t {
        if prop_written(t_mask, Typography::COLOR) {
            style.text_color = ColorRgba::from(Typography::COLOR.get(t_words));
        }
        if prop_written(t_mask, Typography::FONT_SIZE) {
            style.font_size = Typography::FONT_SIZE.get(t_words);
        }
    }
}

fn apply_layout_words(l_words: &[Word], l_mask: &[u32], layout: &mut LayoutSnapshot) {
    if prop_written(l_mask, Layout::FLEX_DIRECTION) {
        layout.flex_direction = Layout::FLEX_DIRECTION.get(l_words);
    }
    if prop_written(l_mask, Layout::JUSTIFY_CONTENT) {
        layout.justify_content = Layout::JUSTIFY_CONTENT.get(l_words);
    }
    if prop_written(l_mask, Layout::ALIGN_ITEMS) {
        layout.align_items = Layout::ALIGN_ITEMS.get(l_words);
    }
    if prop_written(l_mask, Layout::ALIGN_SELF) {
        layout.align_self = Layout::ALIGN_SELF.get(l_words);
    }
    if prop_written(l_mask, Layout::FLEX_GROW) {
        layout.flex_grow = Layout::FLEX_GROW.get(l_words);
    }
    if prop_written(l_mask, Layout::FLEX_SHRINK) {
        layout.flex_shrink = Layout::FLEX_SHRINK.get(l_words);
    }
    if prop_written(l_mask, Layout::ROW_GAP) {
        layout.gap = Layout::ROW_GAP.get(l_words).value();
    } else if prop_written(l_mask, Layout::COLUMN_GAP) {
        layout.gap = Layout::COLUMN_GAP.get(l_words).value();
    }
    if prop_written(l_mask, Layout::WIDTH) {
        layout.width = Layout::WIDTH.get(l_words).to_dimension();
    }
    if prop_written(l_mask, Layout::HEIGHT) {
        layout.height = Layout::HEIGHT.get(l_words).to_dimension();
    }
    if prop_written(l_mask, Layout::MIN_WIDTH) {
        layout.min_width = Layout::MIN_WIDTH.get(l_words).to_dimension();
    }
    if prop_written(l_mask, Layout::MAX_WIDTH) {
        layout.max_width = Layout::MAX_WIDTH.get(l_words).to_dimension();
    }
    if prop_written(l_mask, Layout::MIN_HEIGHT) {
        layout.min_height = Layout::MIN_HEIGHT.get(l_words).to_dimension();
    }
    if prop_written(l_mask, Layout::MAX_HEIGHT) {
        layout.max_height = Layout::MAX_HEIGHT.get(l_words).to_dimension();
    }
    if prop_written(l_mask, Layout::PADDING_TOP) {
        layout.padding.top = Layout::PADDING_TOP.get(l_words).value();
    }
    if prop_written(l_mask, Layout::PADDING_RIGHT) {
        layout.padding.right = Layout::PADDING_RIGHT.get(l_words).value();
    }
    if prop_written(l_mask, Layout::PADDING_BOTTOM) {
        layout.padding.bottom = Layout::PADDING_BOTTOM.get(l_words).value();
    }
    if prop_written(l_mask, Layout::PADDING_LEFT) {
        layout.padding.left = Layout::PADDING_LEFT.get(l_words).value();
    }
    if prop_written(l_mask, Layout::MARGIN_TOP) {
        layout.margin.top = Layout::MARGIN_TOP.get(l_words).value();
    }
    if prop_written(l_mask, Layout::MARGIN_RIGHT) {
        layout.margin.right = Layout::MARGIN_RIGHT.get(l_words).value();
    }
    if prop_written(l_mask, Layout::MARGIN_BOTTOM) {
        layout.margin.bottom = Layout::MARGIN_BOTTOM.get(l_words).value();
    }
    if prop_written(l_mask, Layout::MARGIN_LEFT) {
        layout.margin.left = Layout::MARGIN_LEFT.get(l_words).value();
    }
}

fn apply_layout_ext_words(
    l_words: &[Word],
    l_mask: &[u32],
    has_l: bool,
    gi_words: &[Word],
    gi_mask: &[u32],
    has_gi: bool,
    ext: &mut LayoutExt,
) {
    if has_l {
        if prop_written(l_mask, Layout::DISPLAY) {
            ext.display = Layout::DISPLAY.get(l_words);
        }
        if prop_written(l_mask, Layout::FLEX_BASIS) {
            ext.flex_basis = Layout::FLEX_BASIS.get(l_words).to_dimension();
        }
        if prop_written(l_mask, Layout::ASPECT_RATIO)
            && let Some(ar) = Layout::ASPECT_RATIO.get(l_words)
        {
            ext.aspect_ratio = Some(ar);
        }
        if prop_written(l_mask, Layout::POSITION) {
            ext.position = Layout::POSITION.get(l_words);
        }
        if prop_written(l_mask, Layout::INSET_TOP) {
            ext.insets.top = Layout::INSET_TOP.get(l_words).to_dimension();
        }
        if prop_written(l_mask, Layout::INSET_RIGHT) {
            ext.insets.right = Layout::INSET_RIGHT.get(l_words).to_dimension();
        }
        if prop_written(l_mask, Layout::INSET_BOTTOM) {
            ext.insets.bottom = Layout::INSET_BOTTOM.get(l_words).to_dimension();
        }
        if prop_written(l_mask, Layout::INSET_LEFT) {
            ext.insets.left = Layout::INSET_LEFT.get(l_words).to_dimension();
        }
        if prop_written(l_mask, Layout::COLUMN_GAP) {
            ext.grid_mut().column_gap = Some(Layout::COLUMN_GAP.get(l_words).value());
        }
        if prop_written(l_mask, Layout::ROW_GAP) {
            ext.grid_mut().row_gap = Some(Layout::ROW_GAP.get(l_words).value());
        }
        if prop_written(l_mask, Layout::DIRECTION) {
            ext.direction = match Layout::DIRECTION.get(l_words) {
                Direction::Ltr => Some(LayoutDirection::Ltr),
                Direction::Rtl => Some(LayoutDirection::Rtl),
                Direction::Inherit => None,
            };
        }
        if prop_written(l_mask, Layout::PADDING_INLINE_LOGICAL) {
            if Layout::PADDING_INLINE_LOGICAL.get(l_words) {
                if prop_written(l_mask, Layout::PADDING_LEFT) {
                    ext.padding_inline.start = Some(Layout::PADDING_LEFT.get(l_words).value());
                }
                if prop_written(l_mask, Layout::PADDING_RIGHT) {
                    ext.padding_inline.end = Some(Layout::PADDING_RIGHT.get(l_words).value());
                }
            } else {
                ext.padding_inline = LogicalInlineEdges::default();
            }
        }
        if prop_written(l_mask, Layout::PADDING_PHYS_LEFT) {
            let v = Layout::PADDING_PHYS_LEFT.get(l_words);
            ext.padding_phys_x.0 = if v.is_finite() { v.max(0.0) } else { 0.0 };
        }
        if prop_written(l_mask, Layout::PADDING_PHYS_RIGHT) {
            let v = Layout::PADDING_PHYS_RIGHT.get(l_words);
            ext.padding_phys_x.1 = if v.is_finite() { v.max(0.0) } else { 0.0 };
        }
        if prop_written(l_mask, Layout::MARGIN_INLINE_LOGICAL) {
            if Layout::MARGIN_INLINE_LOGICAL.get(l_words) {
                if prop_written(l_mask, Layout::MARGIN_LEFT) {
                    ext.margin_inline.start = Some(Layout::MARGIN_LEFT.get(l_words).value());
                }
                if prop_written(l_mask, Layout::MARGIN_RIGHT) {
                    ext.margin_inline.end = Some(Layout::MARGIN_RIGHT.get(l_words).value());
                }
            } else {
                ext.margin_inline = LogicalInlineEdges::default();
            }
        }
    }
    if has_gi {
        if prop_written(gi_mask, GridItem::COLUMN_START) {
            ext.grid_item.column.start = GridItem::COLUMN_START.get(gi_words);
        }
        if prop_written(gi_mask, GridItem::COLUMN_END) {
            ext.grid_item.column.end = GridItem::COLUMN_END.get(gi_words);
        }
        if prop_written(gi_mask, GridItem::ROW_START) {
            ext.grid_item.row.start = GridItem::ROW_START.get(gi_words);
        }
        if prop_written(gi_mask, GridItem::ROW_END) {
            ext.grid_item.row.end = GridItem::ROW_END.get(gi_words);
        }
    }
}

/// Stack buffer size for one `Visual` row (and its write mask) in patch snapshots.
pub const VISUAL_WORDS_MAX: usize = 24;
/// Stack buffer size for one `Typography` row (and its write mask) in patch snapshots.
pub const TYPOGRAPHY_WORDS_MAX: usize = 17;

const _: () = {
    assert!(Visual::DESC.words() <= VISUAL_WORDS_MAX);
    assert!(Typography::DESC.words() <= TYPOGRAPHY_WORDS_MAX);
    assert!(Layout::DESC.words() <= 32);
    assert!(GridItem::DESC.words() <= 8);
    assert!(Transform::DESC.words() <= 16);
};

/// Zero-cost abstraction over owned [`RowPatch`] and borrowed [`RowPatchView`] so every
/// snapshot-application helper is implemented once and monomorphized inline.
trait PatchSource {
    fn apply_table<T: NvTable>(&self, words: &mut [Word]) -> bool;
    fn apply_table_with_mask<T: NvTable>(&self, words: &mut [Word], mask: &mut [u32]) -> bool;
    fn apply_table_with_mask_and_palette<T: NvTable>(
        &self,
        palette: Option<&[nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
        words: &mut [Word],
        mask: &mut [u32],
    ) -> bool;
}

impl PatchSource for RowPatch {
    #[inline(always)]
    fn apply_table<T: NvTable>(&self, words: &mut [Word]) -> bool {
        RowPatch::apply_table::<T>(self, words)
    }

    #[inline(always)]
    fn apply_table_with_mask<T: NvTable>(&self, words: &mut [Word], mask: &mut [u32]) -> bool {
        RowPatch::apply_table_with_mask::<T>(self, words, mask)
    }

    #[inline(always)]
    fn apply_table_with_mask_and_palette<T: NvTable>(
        &self,
        palette: Option<&[nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
        words: &mut [Word],
        mask: &mut [u32],
    ) -> bool {
        RowPatch::apply_table_with_mask_and_palette::<T>(self, palette, words, mask)
    }
}

impl PatchSource for RowPatchView<'_> {
    #[inline(always)]
    fn apply_table<T: NvTable>(&self, words: &mut [Word]) -> bool {
        RowPatchView::apply_table::<T>(*self, words)
    }

    #[inline(always)]
    fn apply_table_with_mask<T: NvTable>(&self, words: &mut [Word], mask: &mut [u32]) -> bool {
        RowPatchView::apply_table_with_mask::<T>(*self, words, mask)
    }

    #[inline(always)]
    fn apply_table_with_mask_and_palette<T: NvTable>(
        &self,
        palette: Option<&[nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
        words: &mut [Word],
        mask: &mut [u32],
    ) -> bool {
        RowPatchView::apply_table_with_mask_and_palette::<T>(*self, palette, words, mask)
    }
}

fn apply_to_visual<P: PatchSource>(
    patch: &P,
    palette: Option<&[nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
    style: &mut VisualSnapshot,
) {
    let vn = Visual::DESC.words();
    let tn = Typography::DESC.words();
    let mut vw = [0u32; VISUAL_WORDS_MAX];
    let mut vm = [0u32; VISUAL_WORDS_MAX];
    vw[..vn].copy_from_slice(Visual::DESC.defaults);
    let has_v = patch.apply_table_with_mask_and_palette::<Visual>(palette, &mut vw[..vn], &mut vm[..vn]);
    let mut tw = [0u32; TYPOGRAPHY_WORDS_MAX];
    let mut tm = [0u32; TYPOGRAPHY_WORDS_MAX];
    tw[..tn].copy_from_slice(Typography::DESC.defaults);
    let has_t = patch.apply_table_with_mask_and_palette::<Typography>(palette, &mut tw[..tn], &mut tm[..tn]);
    apply_visual_and_typo_words(&vw[..vn], &vm[..vn], has_v, &tw[..tn], &tm[..tn], has_t, style);
}

fn apply_to_layout<P: PatchSource>(patch: &P, layout: &mut LayoutSnapshot) {
    let ln = Layout::DESC.words();
    let mut lw = [0u32; 32];
    let mut lm = [0u32; 32];
    lw[..ln].copy_from_slice(Layout::DESC.defaults);
    if patch.apply_table_with_mask::<Layout>(&mut lw[..ln], &mut lm[..ln]) {
        apply_layout_words(&lw[..ln], &lm[..ln], layout);
    }
}

fn apply_to_layout_ext<P: PatchSource>(patch: &P, ext: &mut LayoutExt) {
    let ln = Layout::DESC.words();
    let gin = GridItem::DESC.words();
    let mut lw = [0u32; 32];
    let mut lm = [0u32; 32];
    lw[..ln].copy_from_slice(Layout::DESC.defaults);
    let has_l = patch.apply_table_with_mask::<Layout>(&mut lw[..ln], &mut lm[..ln]);
    let mut giw = [0u32; 8];
    let mut gim = [0u32; 8];
    giw[..gin].copy_from_slice(GridItem::DESC.defaults);
    let has_gi = patch.apply_table_with_mask::<GridItem>(&mut giw[..gin], &mut gim[..gin]);
    apply_layout_ext_words(&lw[..ln], &lm[..ln], has_l, &giw[..gin], &gim[..gin], has_gi, ext);
}

fn transform_from<P: PatchSource>(patch: &P) -> Option<Transform2D> {
    let mut w = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
    w.copy_from_slice(Transform::DESC.defaults);
    if !patch.apply_table::<Transform>(&mut w) {
        return None;
    }
    Some(Transform2D::from_words(&w))
}

/// Applies all present visual + typography overrides from `patch` onto `style`.
#[inline]
pub fn apply_patch_view_to_visual(patch: RowPatchView<'_>, style: &mut VisualSnapshot) {
    apply_to_visual(&patch, None, style);
}

/// Palette-aware counterpart to [`apply_patch_view_to_visual`], resolving
/// `WordOpKind::SemanticColor` ops against `palette` with zero allocations.
#[inline]
pub fn apply_patch_view_to_visual_with_palette(
    patch: RowPatchView<'_>,
    palette: Option<&[nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
    style: &mut VisualSnapshot,
) {
    apply_to_visual(&patch, palette, style);
}

/// Applies all present layout overrides from `patch` onto `layout`.
#[inline]
pub fn apply_patch_view_to_layout(patch: RowPatchView<'_>, layout: &mut LayoutSnapshot) {
    apply_to_layout(&patch, layout);
}

/// Applies all present extended-layout overrides from `patch` onto `ext`.
#[inline]
pub fn apply_patch_view_to_layout_ext(patch: RowPatchView<'_>, ext: &mut LayoutExt) {
    apply_to_layout_ext(&patch, ext);
}

/// Extracts a [`Transform2D`] override from a [`RowPatchView`], if any transform field was patched.
#[inline]
pub fn transform_from_patch_view(patch: RowPatchView<'_>) -> Option<Transform2D> {
    transform_from(&patch)
}

/// Applies all present visual + typography overrides from owned `patch` onto `style`.
#[inline]
pub fn apply_patch_to_visual(patch: &RowPatch, style: &mut VisualSnapshot) {
    apply_to_visual(patch, None, style);
}

/// Palette-aware counterpart to [`apply_patch_to_visual`].
#[inline]
pub fn apply_patch_to_visual_with_palette(
    patch: &RowPatch,
    palette: Option<&[nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
    style: &mut VisualSnapshot,
) {
    apply_to_visual(patch, palette, style);
}

/// Applies all present layout overrides from owned `patch` onto `layout`.
#[inline]
pub fn apply_patch_to_layout(patch: &RowPatch, layout: &mut LayoutSnapshot) {
    apply_to_layout(patch, layout);
}

/// Applies all present extended-layout overrides from owned `patch` onto `ext`.
#[inline]
pub fn apply_patch_to_layout_ext(patch: &RowPatch, ext: &mut LayoutExt) {
    apply_to_layout_ext(patch, ext);
}

/// Extracts a [`Transform2D`] override from an owned [`RowPatch`], if any transform field was patched.
#[inline]
pub fn transform_from_patch(patch: &RowPatch) -> Option<Transform2D> {
    transform_from(patch)
}
