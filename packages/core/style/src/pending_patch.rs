//! Staged style patches and pending conditional rules (`@media`, `@container`, pseudo-state)
//! attached to [`crate::TypedStyle`].

use std::sync::Arc;

use nativeview_store::RowPatch;
use nativeview_tables::clip::ClipShape;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::font_variation::{FontAxisTag, FontVariations};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::shape::{
    BoxShape, Callout, Corner, CornerKind, CornerSpec, Cutout, DimCoord, Edge, EdgeNotch,
};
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
    /// Optional uninterned unified `border-shape` interned on apply.
    pub border_shape: Option<BoxShape>,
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
            border_shape: None,
            font_variations: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }

    /// Returns `true` if any uninterned fill, clip-path, border-shape, or grid track resources are staged.
    #[inline]
    pub fn has_pending_resources(&self) -> bool {
        self.background_fill.is_some()
            || self.clip_path.is_some()
            || self.border_shape.is_some()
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

    /// Stages uniform `Visual::border_radius`, also updating any staged [`BoxShape::Rect`] corners.
    #[inline]
    pub fn radius(mut self, r: f32) -> Self {
        let clean = crate::TypedStyle::sanitize(r).max(0.0);
        self.patch.set(nativeview_tables::tables::Visual::BORDER_RADIUS, clean);
        if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape {
            for c in corners.iter_mut() { c.radius = DimCoord::px(clean); }
        }
        self
    }

    /// Stages `Visual::corner_curve`, also updating any staged [`BoxShape::Rect`] corner kinds.
    #[inline]
    pub fn corner_curve(mut self, curve: nativeview_tables::tables::CornerCurve) -> Self {
        self.patch.set(nativeview_tables::tables::Visual::CORNER_CURVE, curve);
        if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape {
            let kind = crate::paint::corner_kind_for_curve(curve);
            for c in corners.iter_mut() { c.kind = kind; }
        }
        self
    }

    /// Shorthand for [`Self::corner_curve`] with `CornerCurve::Continuous`.
    #[inline]
    pub fn squircle(self) -> Self {
        self.corner_curve(nativeview_tables::tables::CornerCurve::Continuous)
    }

    /// Stages a unified [`BoxShape`] override on this patch.
    #[inline]
    pub fn border_shape(mut self, shape: BoxShape) -> Self {
        self.border_shape = Some(shape);
        self
    }

    /// Stages uniform [`CornerKind`] on `border_shape`, preserving any staged `border_radius`.
    #[inline]
    pub fn corner_shape(mut self, kind: CornerKind) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.corner_shape(kind));
        self
    }
    /// Stages explicit per-corner specs `[TL, TR, BR, BL]` on `border_shape`.
    #[inline]
    pub fn corners(mut self, tl: CornerSpec, tr: CornerSpec, br: CornerSpec, bl: CornerSpec) -> Self {
        self.border_shape = Some(BoxShape::corners(tl, tr, br, bl));
        self
    }
    /// Stages a single corner's radius (logical px) on `border_shape`.
    #[inline]
    pub fn corner_radius(mut self, corner: Corner, radius: f32) -> Self {
        let r = crate::TypedStyle::sanitize(radius).max(0.0);
        let mut shape = self.take_or_promote_border_shape();
        if let BoxShape::Rect { ref mut corners } | BoxShape::Inset { ref mut corners, .. } = shape {
            corners[corner as usize].radius = DimCoord::px(r);
        }
        self.border_shape = Some(shape);
        self
    }
    /// Stages a single corner's [`CornerKind`] on `border_shape`.
    #[inline]
    pub fn corner_kind(mut self, corner: Corner, kind: CornerKind) -> Self {
        let mut shape = self.take_or_promote_border_shape();
        if let BoxShape::Rect { ref mut corners } | BoxShape::Inset { ref mut corners, .. } = shape {
            corners[corner as usize].kind = kind;
        }
        self.border_shape = Some(shape);
        self
    }
    /// Stages a corner [`Cutout`] on `border_shape`.
    #[inline]
    pub fn cutout(mut self, corner: Corner, cutout: Cutout) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.cutout(corner, cutout));
        self
    }
    /// Stages an [`EdgeNotch`] on `border_shape`.
    #[inline]
    pub fn edge_notch(mut self, edge: Edge, notch: EdgeNotch) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.edge_notch(edge, notch));
        self
    }
    /// Stages a [`Callout`] on `border_shape`.
    #[inline]
    pub fn callout(mut self, edge: Edge, callout: Callout) -> Self {
        let base = self.take_or_promote_border_shape();
        self.border_shape = Some(base.callout(edge, callout));
        self
    }

    fn take_or_promote_border_shape(&mut self) -> BoxShape {
        match self.border_shape.take() {
            Some(s) if !s.is_none() => s,
            _ => {
                let mut vis = nativeview_tables::VisualSnapshot::default();
                nativeview_tables::apply_patch_to_visual(&self.patch, &mut vis);
                let r = vis.border_radius.max(0.0);
                let kind = crate::paint::corner_kind_for_curve(vis.corner_curve);
                BoxShape::Rect { corners: [CornerSpec::new(r, kind); 4] }
            }
        }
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
        crate::paint::upsert_font_variation(&mut self.font_variations, tag, value);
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

    /// Stages top padding in logical points.
    #[inline]
    pub fn padding_top(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::PADDING_TOP, nativeview_store::Length::points(crate::TypedStyle::sanitize(v).max(0.0))); self }
    /// Stages right padding in logical points.
    #[inline]
    pub fn padding_right(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::PADDING_RIGHT, nativeview_store::Length::points(crate::TypedStyle::sanitize(v).max(0.0))); self }
    /// Stages bottom padding in logical points.
    #[inline]
    pub fn padding_bottom(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::PADDING_BOTTOM, nativeview_store::Length::points(crate::TypedStyle::sanitize(v).max(0.0))); self }
    /// Stages left padding in logical points.
    #[inline]
    pub fn padding_left(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::PADDING_LEFT, nativeview_store::Length::points(crate::TypedStyle::sanitize(v).max(0.0))); self }
    /// Stages horizontal padding (`left` and `right`) in logical points.
    #[inline]
    pub fn padding_x(self, v: f32) -> Self { self.padding_left(v).padding_right(v) }
    /// Stages vertical padding (`top` and `bottom`) in logical points.
    #[inline]
    pub fn padding_y(self, v: f32) -> Self { self.padding_top(v).padding_bottom(v) }
    /// Stages top margin in logical points.
    #[inline]
    pub fn margin_top(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::MARGIN_TOP, nativeview_store::Length::points(crate::TypedStyle::sanitize(v))); self }
    /// Stages right margin in logical points.
    #[inline]
    pub fn margin_right(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::MARGIN_RIGHT, nativeview_store::Length::points(crate::TypedStyle::sanitize(v))); self }
    /// Stages bottom margin in logical points.
    #[inline]
    pub fn margin_bottom(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::MARGIN_BOTTOM, nativeview_store::Length::points(crate::TypedStyle::sanitize(v))); self }
    /// Stages left margin in logical points.
    #[inline]
    pub fn margin_left(mut self, v: f32) -> Self { self.patch.set(nativeview_tables::tables::Layout::MARGIN_LEFT, nativeview_store::Length::points(crate::TypedStyle::sanitize(v))); self }
    /// Stages horizontal margin (`left` and `right`) in logical points.
    #[inline]
    pub fn margin_x(self, v: f32) -> Self { self.margin_left(v).margin_right(v) }
    /// Stages vertical margin (`top` and `bottom`) in logical points.
    #[inline]
    pub fn margin_y(self, v: f32) -> Self { self.margin_top(v).margin_bottom(v) }

    /// Stages `Layout::align_self`.
    #[inline]
    pub fn align_self(mut self, align: nativeview_tables::tables::AlignSelf) -> Self {
        self.patch.set(nativeview_tables::tables::Layout::ALIGN_SELF, align);
        self
    }

    /// Stages `GridItem::column_start`.
    #[inline]
    pub fn grid_column_start(mut self, line: nativeview_store::GridLine) -> Self {
        self.patch.set(nativeview_tables::tables::GridItem::COLUMN_START, line);
        self
    }

    /// Stages `GridItem::column_end`.
    #[inline]
    pub fn grid_column_end(mut self, line: nativeview_store::GridLine) -> Self {
        self.patch.set(nativeview_tables::tables::GridItem::COLUMN_END, line);
        self
    }

    /// Stages `GridItem::row_start`.
    #[inline]
    pub fn grid_row_start(mut self, line: nativeview_store::GridLine) -> Self {
        self.patch.set(nativeview_tables::tables::GridItem::ROW_START, line);
        self
    }

    /// Stages `GridItem::row_end`.
    #[inline]
    pub fn grid_row_end(mut self, line: nativeview_store::GridLine) -> Self {
        self.patch.set(nativeview_tables::tables::GridItem::ROW_END, line);
        self
    }

    /// Stages `Visual::visibility`.
    #[inline]
    pub fn visibility(mut self, vis: nativeview_tables::tables::Visibility) -> Self {
        self.patch.set(nativeview_tables::tables::Visual::VISIBILITY, vis);
        self
    }

    /// Stages `Typography::line_height` in logical points.
    #[inline]
    pub fn line_height_px(mut self, px: f32) -> Self {
        self.patch.set(
            nativeview_tables::tables::Typography::LINE_HEIGHT,
            nativeview_store::Length::points(crate::TypedStyle::sanitize(px).max(0.0)),
        );
        self
    }

    /// Stages unitless `Typography::line_height` multiplier.
    #[inline]
    pub fn line_height_ratio(mut self, ratio: f32) -> Self {
        self.patch.set(
            nativeview_tables::tables::Typography::LINE_HEIGHT,
            nativeview_store::Length::percent(crate::TypedStyle::sanitize(ratio * 100.0).max(0.0)),
        );
        self
    }

    /// Stages `Typography::white_space`.
    #[inline]
    pub fn white_space(mut self, mode: nativeview_tables::tables::WhiteSpace) -> Self {
        self.patch.set(nativeview_tables::tables::Typography::WHITE_SPACE, mode);
        self
    }

    /// Stages `Typography::overflow_wrap`.
    #[inline]
    pub fn overflow_wrap(mut self, wrap: nativeview_tables::tables::OverflowWrap) -> Self {
        self.patch.set(nativeview_tables::tables::Typography::OVERFLOW_WRAP, wrap);
        self
    }

    /// Stages `Interaction::pointer_events`.
    #[inline]
    pub fn pointer_events(mut self, mode: nativeview_tables::tables::PointerEvents) -> Self {
        self.patch
            .set(nativeview_tables::tables::Interaction::POINTER_EVENTS, Some(mode));
        self
    }

    /// Stages `Interaction::touch_action`.
    #[inline]
    pub fn touch_action(mut self, action: nativeview_tables::tables::TouchAction) -> Self {
        self.patch
            .set(nativeview_tables::tables::Interaction::TOUCH_ACTION, action);
        self
    }

    /// Stages `Interaction::is_group`.
    #[inline]
    pub fn group(mut self) -> Self {
        self.patch
            .set(nativeview_tables::tables::Interaction::IS_GROUP, true);
        self
    }

    /// Stages `Transform::translate_x`.
    #[inline]
    pub fn translate_x(mut self, x: f32) -> Self {
        self.patch.set(
            nativeview_tables::tables::Transform::TRANSLATE_X,
            crate::TypedStyle::sanitize(x),
        );
        self
    }

    /// Stages `Transform::translate_y`.
    #[inline]
    pub fn translate_y(mut self, y: f32) -> Self {
        self.patch.set(
            nativeview_tables::tables::Transform::TRANSLATE_Y,
            crate::TypedStyle::sanitize(y),
        );
        self
    }

    /// Stages `Transform::scale_x`.
    #[inline]
    pub fn scale_x(mut self, sx: f32) -> Self {
        self.patch.set(
            nativeview_tables::tables::Transform::SCALE_X,
            if sx.is_finite() { sx } else { 1.0 },
        );
        self
    }

    /// Stages `Transform::scale_y`.
    #[inline]
    pub fn scale_y(mut self, sy: f32) -> Self {
        self.patch.set(
            nativeview_tables::tables::Transform::SCALE_Y,
            if sy.is_finite() { sy } else { 1.0 },
        );
        self
    }

    /// Stages `Transform::origin_x` and `Transform::origin_y`.
    #[inline]
    pub fn transform_origin(mut self, ox: f32, oy: f32) -> Self {
        self.patch
            .set(
                nativeview_tables::tables::Transform::ORIGIN_X,
                if ox.is_finite() { ox } else { 0.5 },
            )
            .set(
                nativeview_tables::tables::Transform::ORIGIN_Y,
                if oy.is_finite() { oy } else { 0.5 },
            );
        self
    }

    /// Stages `Scroll::overscroll_behavior_x` and `Scroll::overscroll_behavior_y`.
    #[inline]
    pub fn overscroll_behavior(mut self, mode: nativeview_tables::tables::OverscrollBehavior) -> Self {
        self.patch
            .set(nativeview_tables::tables::Scroll::OVERSCROLL_BEHAVIOR_X, mode)
            .set(nativeview_tables::tables::Scroll::OVERSCROLL_BEHAVIOR_Y, mode);
        self
    }

    /// Stages `Scroll::overscroll_behavior_x`.
    #[inline]
    pub fn overscroll_behavior_x(mut self, mode: nativeview_tables::tables::OverscrollBehavior) -> Self {
        self.patch
            .set(nativeview_tables::tables::Scroll::OVERSCROLL_BEHAVIOR_X, mode);
        self
    }

    /// Stages `Scroll::overscroll_behavior_y`.
    #[inline]
    pub fn overscroll_behavior_y(mut self, mode: nativeview_tables::tables::OverscrollBehavior) -> Self {
        self.patch
            .set(nativeview_tables::tables::Scroll::OVERSCROLL_BEHAVIOR_Y, mode);
        self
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
        if let Some(ref shape) = self.border_shape {
            let id = if shape.is_none() {
                nativeview_store::ResourceId::NONE
            } else {
                scope.intern(&nativeview_tables::shape::BoxShapeRes(shape.clone()))
            };
            patch.set_res_id(Visual::BORDER_SHAPE, id);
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
            border_shape: None,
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
