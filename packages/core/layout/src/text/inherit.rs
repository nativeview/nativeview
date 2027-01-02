//! Typography inheritance: one node's [`ResolvedTextStyle`] from its parent's and its own
//! explicit `Typography` fields, shared by every layout engine.
//!
//! A node's own row and a `@media` / `@container` patch over it are two [`TypographyFields`]
//! sources folded by the same [`fold_typography`], so validation and derived values (the
//! superscript / subscript size and baseline shift) can never diverge between them.

use nativeview_store::{
    FlatResource, NodeId, NodeStore, NvTable, Prop, ResProp, ResourceId, Rgba, RowPatchView, ScalarField,
    Word,
};
use nativeview_tables::tables::{Typography, VerticalAlign};

use crate::measure::ResolvedTextStyle;

/// The explicit `Typography` fields of one cascade step.
pub(crate) trait TypographyFields {
    /// The explicit value of scalar `prop`.
    fn prop<V: ScalarField>(&self, prop: Prop<Typography, V>) -> Option<V>;
    /// The explicit resource id of `prop`.
    fn res<R: FlatResource>(&self, prop: ResProp<Typography, R>) -> Option<ResourceId>;
    /// The explicit text color.
    fn color(&self) -> Option<Rgba> {
        self.prop(Typography::COLOR)
    }
}

/// A node's own `Typography` row.
struct RowFields<'a> {
    store: &'a NodeStore,
    id: NodeId,
    words: &'a [Word],
}

impl RowFields<'_> {
    #[inline]
    fn explicit(&self, mask: u32) -> bool {
        self.words.first().is_some_and(|w| w & mask != 0)
    }
}

impl TypographyFields for RowFields<'_> {
    #[inline]
    fn prop<V: ScalarField>(&self, prop: Prop<Typography, V>) -> Option<V> {
        self.explicit(prop.explicit_mask()).then(|| prop.get(self.words))
    }

    #[inline]
    fn res<R: FlatResource>(&self, prop: ResProp<Typography, R>) -> Option<ResourceId> {
        self.explicit(prop.explicit_mask()).then(|| prop.get(self.words))
    }

    #[inline]
    fn color(&self) -> Option<Rgba> {
        let own = self.prop(Typography::COLOR)?;
        Some(
            self.store
                .semantic_color_bindings(self.id)
                .and_then(|b| self.store.resolve_semantic_color(self.id, b.text_color))
                .map(Rgba::from)
                .unwrap_or(own),
        )
    }
}

/// Palette-aware [`RowPatchView`] adapter for [`fold_typography`].
pub(crate) struct PatchTypographyFields<'a> {
    pub(crate) patch: RowPatchView<'a>,
    pub(crate) palette: Option<&'a [nativeview_abi::ColorRgba; nativeview_store::SEMANTIC_COLOR_COUNT]>,
}

impl TypographyFields for PatchTypographyFields<'_> {
    #[inline]
    fn prop<V: ScalarField>(&self, prop: Prop<Typography, V>) -> Option<V> {
        self.patch.get_prop_with_palette(prop, self.palette)
    }

    #[inline]
    fn res<R: FlatResource>(&self, prop: ResProp<Typography, R>) -> Option<ResourceId> {
        self.patch.get_res_id(prop)
    }
}

/// Folds every scalar and resource field `src` sets onto `style` (strings and list markers are
/// source specific). Invalid (`< 0` or non-finite) sizes and spacings keep the inherited value.
/// `vertical-align: super | sub` adds its baseline shift over the parent's size and, unless `src`
/// also sets a font size, scales the inherited size by [`VerticalAlign::SCRIPT_FONT_SCALE`].
#[inline]
pub(crate) fn fold_typography(style: &mut ResolvedTextStyle, src: &impl TypographyFields) {
    let parent_font_size = style.font_size;
    if let Some(c) = src.color() {
        style.color = c;
    }
    let font_size = src.prop(Typography::FONT_SIZE).filter(|fs| fs.is_finite() && *fs >= 0.0);
    if let Some(fs) = font_size {
        style.font_size = fs;
    }
    if let Some(fw) = src.prop(Typography::FONT_WEIGHT) {
        style.font_weight = fw;
    }
    if let Some(lh) = src
        .prop(Typography::LINE_HEIGHT)
        .filter(|lh| lh.is_auto() || (lh.value().is_finite() && lh.value() >= 0.0))
    {
        style.line_height = lh;
    }
    if let Some(ls) = src.prop(Typography::LETTER_SPACING).filter(|ls| ls.is_finite()) {
        style.letter_spacing = ls;
    }
    if let Some(ml) = src.prop(Typography::MAX_LINES) {
        style.max_lines = ml.map_or(0, |n| u32::from(n.get()));
    }
    macro_rules! copy {
        ($($field:ident = $prop:ident),* $(,)?) => {$(
            if let Some(v) = src.prop(Typography::$prop) {
                style.$field = v;
            }
        )*};
    }
    copy!(
        font_style = FONT_STYLE,
        white_space = WHITE_SPACE,
        text_wrap = TEXT_WRAP,
        word_break = WORD_BREAK,
        overflow_wrap = OVERFLOW_WRAP,
        text_align = TEXT_ALIGN,
        text_decoration = TEXT_DECORATION,
        text_decoration_style = TEXT_DECORATION_STYLE,
        text_decoration_color = TEXT_DECORATION_COLOR,
        text_decoration_thickness = TEXT_DECORATION_THICKNESS,
        text_underline_offset = TEXT_UNDERLINE_OFFSET,
        text_transform = TEXT_TRANSFORM,
    );
    if let Some(mode) = src.prop(Typography::TEXT_OVERFLOW) {
        style.text_overflow.mode = mode;
    }
    if let Some(va) = src.prop(Typography::VERTICAL_ALIGN)
        && va.is_script()
    {
        style.baseline_shift += va.baseline_shift(parent_font_size);
        if font_size.is_none() {
            style.font_size = parent_font_size * VerticalAlign::SCRIPT_FONT_SCALE;
        }
    }
    if let Some(fam) = src.res(Typography::FONT_FAMILY) {
        style.font_family = fam;
    }
    if let Some(fv) = src.res(Typography::FONT_VARIATIONS) {
        style.font_variations = fv;
    }
    if let Some(ff) = src.res(Typography::FONT_FEATURES) {
        style.font_features = ff;
    }
    if let Some(tok) = src.res(Typography::TEXT_OVERFLOW_TOKEN) {
        style.text_overflow.token = tok;
    }
}

/// Resolves one node's inherited [`ResolvedTextStyle`] from its parent's resolved typography and
/// any explicit fields on `id`'s [`Typography`] row. Shared by every layout engine so invalid
/// (`< 0` or non-finite) sizes and spacings fall back identically across Taffy and Yoga.
#[inline]
pub fn resolve_inherited_text(
    store: &NodeStore,
    id: NodeId,
    mut parent: ResolvedTextStyle,
) -> ResolvedTextStyle {
    let Some(words) = store.words(id, Typography::slot()) else {
        return parent;
    };
    fold_typography(&mut parent, &RowFields { store, id, words });
    let Some(t) = store.try_row::<Typography>(id) else {
        return parent;
    };
    parent.list.inherit(store, &t);
    parent
}
