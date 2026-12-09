//! Staged style patches and pending conditional rules (`@media`, `@container`, pseudo-state)
//! attached to [`crate::TypedStyle`].

use std::sync::Arc;

use nativeview_store::RowPatch;
use nativeview_tables::clip::ClipShape;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::wide_color::WideColor;
use nativeview_tables::StylePatchExt;

/// Staged style patch for [`crate::TypedStyle`] responsive, container, and interaction-state rules.
///
/// Wraps a table-generic [`RowPatch`] (forwarding every [`StylePatchExt`] fluent builder directly)
/// plus optional uninterned child resources (`BackgroundFill`, `GridTrack` lists) that are interned
/// via [`nativeview_store::TempResources`] during [`crate::TypedStyle::apply_to_tx`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingStylePatch {
    /// Underlying binary [`RowPatch`] targeting scalar word-table fields.
    pub patch: RowPatch,
    /// Optional uninterned background fill (linear/radial gradient) interned on apply.
    pub background_fill: Option<BackgroundFill>,
    /// Optional uninterned CSS `clip-path` shape interned on apply.
    pub clip_path: Option<ClipShape>,
    /// Optional uninterned OpenType variable-font axis settings interned on apply.
    pub font_variations: Option<FontVariations>,
    /// Optional uninterned CSS Grid column tracks interned on apply.
    pub grid_template_columns: Option<Arc<[GridTrack]>>,
    /// Optional uninterned CSS Grid row tracks interned on apply.
    pub grid_template_rows: Option<Arc<[GridTrack]>>,
}

impl PendingStylePatch {
    /// Creates an empty [`PendingStylePatch`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            patch: RowPatch::new(),
            background_fill: None,
            clip_path: None,
            font_variations: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }

    /// Returns `true` if any uninterned fill, clip-path, or grid track resources are staged.
    #[inline]
    pub fn has_pending_resources(&self) -> bool {
        self.background_fill.is_some()
            || self.clip_path.is_some()
            || self.font_variations.is_some()
            || self.grid_template_columns.is_some()
            || self.grid_template_rows.is_some()
    }

    /// Returns `true` if neither the row patch nor staged resources have any changes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.patch.is_empty() && !self.has_pending_resources()
    }

    /// Stages a [`BackgroundFill`] override on this patch.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    /// Stages a wide-gamut or HDR solid background fill override.
    #[inline]
    pub fn background_wide(mut self, color: WideColor) -> Self {
        self.background_fill = Some(BackgroundFill::wide_solid(color));
        self
    }

    /// Stages a Display P3 solid background fill override.
    #[inline]
    pub fn background_display_p3(self, r: f32, g: f32, b: f32, a: f32) -> Self {
        self.background_wide(WideColor::display_p3_alpha(r, g, b, a))
    }

    /// Stages a linear gradient [`BackgroundFill`] override at `angle_deg`.
    #[inline]
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    /// Stages a radial gradient [`BackgroundFill`] override.
    #[inline]
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    /// Stages a [`ClipShape`] `clip-path` override on this patch.
    #[inline]
    pub fn clip_path(mut self, shape: ClipShape) -> Self {
        self.clip_path = Some(shape);
        self
    }

    /// Stages OpenType variable-font axis settings (`font-variation-settings`) on this patch.
    #[inline]
    pub fn font_variations(mut self, variations: FontVariations) -> Self {
        self.font_variations = Some(variations);
        self
    }

    /// Stages or updates one OpenType variable-font axis on this patch.
    #[inline]
    pub fn font_variation(mut self, tag: FontAxisTag, value: f32) -> Self {
        if let Some(axis) = FontVariationAxis::new(tag, value) {
            let next = match &self.font_variations {
                Some(prev) => prev.with_axis(axis),
                None => FontVariations::from_axes([axis]),
            };
            self.font_variations = Some(next);
        }
        self
    }

    /// Stages CSS Grid column track definitions.
    #[inline]
    pub fn grid_cols(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_columns = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages CSS Grid row track definitions.
    #[inline]
    pub fn grid_rows(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_rows = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages a layout-neutral focus ring (`outline-width` + `outline-color`).
    #[inline]
    pub fn ring(self, width: f32, color: nativeview_abi::ColorRgba) -> Self {
        self.outline(width, color)
    }

    /// Stages focus-ring offset (`outline-offset`) in logical points.
    #[inline]
    pub fn ring_offset(self, px: f32) -> Self {
        self.outline_offset(px)
    }

    /// Explicitly removes any focus ring (`outline: 0 transparent; outline-offset: 0`).
    #[inline]
    pub fn ring_none(self) -> Self {
        self.outline(0.0, nativeview_abi::ColorRgba::TRANSPARENT)
            .outline_offset(0.0)
    }

    pub(crate) fn lower_into(&self, scope: &mut nativeview_store::TempResources<'_>) -> RowPatch {
        use nativeview_tables::clip::ClipShapeRes;
        use nativeview_tables::tables::{
            BackgroundFillRes, GridLayout, GridTracks, Typography, Visual,
        };
        let mut patch = self.patch.clone();
        if let Some(ref fill) = self.background_fill {
            patch.set_res_id(Visual::BACKGROUND_FILL, scope.intern(&BackgroundFillRes(fill.clone())));
        }
        if let Some(ref shape) = self.clip_path {
            let id = if shape.is_none() {
                nativeview_store::ResourceId::NONE
            } else {
                scope.intern(&ClipShapeRes(shape.clone()))
            };
            patch.set_res_id(Visual::CLIP_PATH, id);
        }
        if let Some(ref vars) = self.font_variations {
            let id = if vars.is_empty() {
                nativeview_store::ResourceId::NONE
            } else {
                scope.intern(vars)
            };
            patch.set_res_id(Typography::FONT_VARIATIONS, id);
        }
        if let Some(ref cols) = self.grid_template_columns {
            patch.set_res_id(GridLayout::TEMPLATE_COLUMNS, scope.intern(&GridTracks(Arc::clone(cols))));
        }
        if let Some(ref rows) = self.grid_template_rows {
            patch.set_res_id(GridLayout::TEMPLATE_ROWS, scope.intern(&GridTracks(Arc::clone(rows))));
        }
        patch
    }
}

impl From<RowPatch> for PendingStylePatch {
    #[inline]
    fn from(patch: RowPatch) -> Self {
        Self {
            patch,
            background_fill: None,
            clip_path: None,
            font_variations: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }
}

impl StylePatchExt for PendingStylePatch {
    #[inline(always)]
    fn row_patch(&self) -> &RowPatch {
        &self.patch
    }

    #[inline(always)]
    fn row_patch_mut(&mut self) -> &mut RowPatch {
        &mut self.patch
    }
}

/// Staged `(MediaQuery, PendingStylePatch)` rule attached to [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingResponsiveRule {
    /// Viewport/environment media query triggering this rule.
    pub query: MediaQuery,
    /// Style patch applied while `query` matches.
    pub patch: PendingStylePatch,
}

/// Staged `(optional name, ContainerQuery, PendingStylePatch)` `@container` rule attached to
/// [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingContainerRule {
    /// Optional ancestor `container-name` filter (`None` matches the nearest container).
    pub name: Option<std::sync::Arc<str>>,
    /// Size query evaluated against the matching ancestor query container.
    pub query: ContainerQuery,
    /// Style patch applied while `query` matches.
    pub patch: PendingStylePatch,
}

/// Staged `(InteractionState, PendingStylePatch)` rule attached to [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingStateRule {
    /// Interaction pseudo-state bitmask (e.g. `HOVER`, `ACTIVE`, `FOCUS_VISIBLE`).
    pub state: InteractionState,
    /// Style patch applied while `state` is active.
    pub patch: PendingStylePatch,
}
