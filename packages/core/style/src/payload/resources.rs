//! Shared resource-interning core ([`StyleResourceRefs`]) and non-patch field detection used by
//! both [`crate::PendingStylePatch::lower_into`] and [`super::StylePayload::from_typed_style`].

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_store::{ResourceId, RowPatch, TempResources, TextRes};
use nativeview_tables::filter::{FilterList, FilterListRes};
use nativeview_tables::font_settings::{FontFeatures, FontVariations};
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack};
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxBorders, BoxShadow, BoxShadows, CalcTable, GridLayout, GridTracks,
    Layout, MaskImage, MaskImageRes, Typography, Visual,
};

use crate::mask::{E_GRID_AUTO_COLS, E_GRID_AUTO_ROWS, E_GRID_COLS, E_GRID_ROWS};
use crate::TypedStyle;

/// Borrowed reference to a grid template track list or CSS `subgrid` sentinel.
pub(crate) enum GridTracksRef<'a> {
    Subgrid,
    Tracks(&'a Arc<[GridTrack]>),
}

/// Borrowed view over every heap-backed style resource lowered into `Res<R>` table words.
///
/// Shared by [`crate::PendingStylePatch::lower_into`] so every resource type (`BackgroundFill`,
/// `BoxShape`, `BoxBorders`, `FontVariations`, `FontFeatures`, `GridTracks`, `CalcTable`,
/// `BoxShadows`, `TextRes`, `FilterListRes`) has a single canonical interning implementation.
#[derive(Default)]
pub(crate) struct StyleResourceRefs<'a> {
    pub background_fill: Option<&'a BackgroundFill>,
    pub clip_path: Option<&'a BoxShape>,
    pub border_shape: Option<Cow<'a, BoxShape>>,
    pub box_borders: Option<&'a BoxBorders>,
    pub font_variations: Option<&'a FontVariations>,
    pub font_features: Option<&'a FontFeatures>,
    pub grid_cols: Option<GridTracksRef<'a>>,
    pub grid_rows: Option<GridTracksRef<'a>>,
    pub grid_auto_cols: Option<&'a [GridSingleTrack]>,
    pub grid_auto_rows: Option<&'a [GridSingleTrack]>,
    pub calc_exprs: Option<&'a CalcTable>,
    pub box_shadows: Option<&'a Arc<[BoxShadow]>>,
    pub font_family: Option<&'a str>,
    pub list_marker: Option<&'a str>,
    pub text_overflow_token: Option<&'a str>,
    pub filter: Option<Cow<'a, FilterList>>,
    pub backdrop_filter: Option<Cow<'a, FilterList>>,
    pub mask_image: Option<Option<&'a MaskImage>>,
}

impl StyleResourceRefs<'_> {
    /// Interns every present resource in `self` through `scope` and writes its `ResourceId` into
    /// `patch` (mapping empty/none sentinels to `ResourceId::NONE`).
    pub(crate) fn intern_into_patch(&self, patch: &mut RowPatch, scope: &mut TempResources<'_>) {
        if let Some(fill) = self.background_fill {
            patch.set_res_id(
                Visual::BACKGROUND_FILL,
                scope.intern(&BackgroundFillRes(fill.clone())),
            );
        }
        if let Some(shape) = self.clip_path {
            let id = if shape.is_none() {
                ResourceId::NONE
            } else {
                scope.intern(&BoxShapeRes(shape.clone()))
            };
            patch.set_res_id(Visual::CLIP_PATH, id);
        }
        if let Some(ref shape) = self.border_shape {
            let id = if shape.is_none() {
                ResourceId::NONE
            } else {
                scope.intern(&BoxShapeRes(shape.as_ref().clone()))
            };
            patch.set_res_id(Visual::BORDER_SHAPE, id);
        }
        if let Some(borders) = self.box_borders {
            let id = if borders.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(borders)
            };
            patch.set_res_id(Visual::BOX_BORDERS, id);
        }
        if let Some(vars) = self.font_variations {
            let id = if vars.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(vars)
            };
            patch.set_res_id(Typography::FONT_VARIATIONS, id);
        }
        if let Some(feats) = self.font_features {
            let id = if feats.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(feats)
            };
            patch.set_res_id(Typography::FONT_FEATURES, id);
        }
        if let Some(ref cols) = self.grid_cols {
            let id = match cols {
                GridTracksRef::Subgrid => scope.intern(&GridTracks::subgrid()),
                GridTracksRef::Tracks(t) => {
                    if t.is_empty() {
                        ResourceId::NONE
                    } else {
                        scope.intern(&GridTracks::new(Arc::clone(t)))
                    }
                }
            };
            patch.set_res_id(GridLayout::TEMPLATE_COLUMNS, id);
        }
        if let Some(ref rows) = self.grid_rows {
            let id = match rows {
                GridTracksRef::Subgrid => scope.intern(&GridTracks::subgrid()),
                GridTracksRef::Tracks(t) => {
                    if t.is_empty() {
                        ResourceId::NONE
                    } else {
                        scope.intern(&GridTracks::new(Arc::clone(t)))
                    }
                }
            };
            patch.set_res_id(GridLayout::TEMPLATE_ROWS, id);
        }
        if let Some(acols) = self.grid_auto_cols {
            let id = if acols.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(&GridTracks::from_single(acols))
            };
            patch.set_res_id(GridLayout::AUTO_COLUMNS, id);
        }
        if let Some(arows) = self.grid_auto_rows {
            let id = if arows.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(&GridTracks::from_single(arows))
            };
            patch.set_res_id(GridLayout::AUTO_ROWS, id);
        }
        if let Some(ct) = self.calc_exprs {
            let id = if ct.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(ct)
            };
            patch.set_res_id(Layout::CALC_EXPRS, id);
        }
        if let Some(shadows) = self.box_shadows {
            let id = if shadows.is_empty() {
                ResourceId::NONE
            } else {
                scope.intern(&BoxShadows(Arc::clone(shadows)))
            };
            patch.set_res_id(Visual::BOX_SHADOWS, id);
        }
        for (text_opt, prop) in [
            (self.font_family, Typography::FONT_FAMILY),
            (self.list_marker, Typography::LIST_MARKER),
            (self.text_overflow_token, Typography::TEXT_OVERFLOW_TOKEN),
        ] {
            if let Some(text) = text_opt {
                let id = if text.is_empty() {
                    ResourceId::NONE
                } else {
                    scope.intern_with::<TextRes>(|out| TextRes::write_str(out, text))
                };
                patch.set_res_id(prop, id);
            }
        }
        for (list_opt, prop) in [
            (&self.filter, Visual::FILTER),
            (&self.backdrop_filter, Visual::BACKDROP_FILTER),
        ] {
            if let Some(list) = list_opt {
                let id = if list.is_empty() {
                    ResourceId::NONE
                } else {
                    scope.intern(&FilterListRes(**list))
                };
                patch.set_res_id(prop, id);
            }
        }
        if let Some(mask_opt) = self.mask_image {
            let id = match mask_opt {
                Some(mask) => scope.intern(&MaskImageRes(mask.clone())),
                None => ResourceId::NONE,
            };
            patch.set_res_id(Visual::MASK_IMAGE, id);
        }
    }
}

/// Authoritative check returning `true` when `style` carries any field that cannot be applied
/// solely by a pre-baked static scalar/semantic `RowPatch` (heap resources, `Scroll` sync,
/// `Str` fields, conditional `style_rules`, `selector_meta`, or `StyleExtension`s).
pub(crate) fn typed_style_has_non_patch_fields(style: &TypedStyle) -> bool {
    if !style.extension.is_empty() {
        return true;
    }
    let em = style.layout_ext_mask.bits();
    if (em & (E_GRID_COLS | E_GRID_ROWS | E_GRID_AUTO_COLS | E_GRID_AUTO_ROWS)) != 0
        && style.layout_ext().is_some_and(|e| e.grid.is_some())
    {
        return true;
    }
    let Some(ref extra) = style.extra else {
        return false;
    };
    if let Some(ref te) = extra.text_ext
        && (te.marker.is_some() || te.text_overflow_token.is_some() || te.font_features.is_some())
    {
        return true;
    }
    extra.font_family.is_some()
        || extra.font_variations.is_some()
        || extra.box_shadows.is_some()
        || extra.filter.is_some()
        || extra.backdrop_filter.is_some()
        || extra.mask_image.is_some()
        || extra.background_fill.is_some()
        || extra.clip_path.is_some()
        || extra.border_shape.is_some()
        || extra.box_borders.is_some()
        || extra.stripe_edit.is_some()
        || extra.calc_exprs.is_some()
        || extra.scrollbars.is_some()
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
        || extra.style_rules.as_ref().is_some_and(|r| !r.is_empty())
}
