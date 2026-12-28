//! Staged style patches and pending conditional rules (`@media`, `@container`, pseudo-state)
//! attached to [`crate::TypedStyle`].

mod borders;
mod commit;
mod rule;
mod shape;

pub use rule::PendingRule;
pub(crate) use rule::push_coalesced_rule;

use std::borrow::Cow;
use std::sync::Arc;

pub(crate) use commit::{commit_staged_rules, staged_rules_unchanged};
pub(crate) use shape::RuleBase;
use shape::ShapeEdit;

use nativeview_store::RowPatch;
use nativeview_tables::font_settings::{FontFeatures, FontTag, FontVariations};
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack};
use nativeview_tables::paint::{
    BackgroundFill, ConicGradient, GradientStop, LinearGradient, RadialGradient,
};
use nativeview_engine::shape::{Callout, Cutout, EdgeNotch};
use nativeview_tables::shape::{BoxShape, Corner, CornerKind, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    BoxBorders, BoxShadow, CalcTable, CornerShapeKind, GridAutoFlow, MaskImage, Side,
};
use nativeview_tables::wide_color::WideColor;

use crate::filter::FilterRule;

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
    pub clip_path: Option<BoxShape>,
    /// Optional uninterned unified `border-shape` interned on apply.
    pub border_shape: Option<BoxShape>,
    /// Optional uninterned per-side border overrides and decoupled focus ring interned on apply.
    pub box_borders: Option<BoxBorders>,
    /// Corner/cutout edits staged without an explicit `border_shape`, applied at apply time onto
    /// the base style's shape.
    shape_edits: Vec<ShapeEdit>,
    /// Optional uninterned OpenType variable-font axis settings interned on apply.
    pub font_variations: Option<FontVariations>,
    /// Optional uninterned OpenType feature settings interned on apply.
    pub font_features: Option<FontFeatures>,
    /// Optional uninterned CSS Grid column tracks interned on apply.
    pub grid_template_columns: Option<Arc<[GridTrack]>>,
    /// Optional uninterned CSS Grid row tracks interned on apply.
    pub grid_template_rows: Option<Arc<[GridTrack]>>,
    /// Stages `grid-template-columns: subgrid` on this patch.
    pub grid_cols_subgrid: bool,
    /// Stages `grid-template-rows: subgrid` on this patch.
    pub grid_rows_subgrid: bool,
    /// Optional uninterned `grid-auto-columns` tracks interned on apply.
    pub grid_auto_columns: Option<Arc<[GridSingleTrack]>>,
    /// Optional uninterned `grid-auto-rows` tracks interned on apply.
    pub grid_auto_rows: Option<Arc<[GridSingleTrack]>>,
    /// Optional uninterned `Layout::calc_exprs` table merged by `field_id` on apply.
    pub calc_exprs: Option<CalcTable>,
    /// Optional uninterned `box-shadow` list (`Some(empty)` clears shadows on hover/media).
    pub box_shadows: Option<Arc<[BoxShadow]>>,
    /// Optional uninterned `Typography::font_family` stack (`Res<TextRes>`, `""` resets to default).
    pub font_family: Option<Cow<'static, str>>,
    /// Optional uninterned `Typography::list_marker` template (`Res<TextRes>`, `""` clears).
    pub list_marker: Option<Cow<'static, str>>,
    /// Optional uninterned `Typography::text_overflow_token` string (`Res<TextRes>`, `""` clips).
    pub text_overflow_token: Option<Cow<'static, str>>,
    /// Staged `filter` list or function edits onto the base list.
    pub(crate) filter: Option<Box<FilterRule>>,
    /// Staged `backdrop-filter` list or function edits onto the base list.
    pub(crate) backdrop_filter: Option<Box<FilterRule>>,
    /// Optional uninterned `Visual::mask_image` (`Some(None)` = explicit `mask-none`).
    pub mask_image: Option<Option<MaskImage>>,
    /// Sparse table-agnostic module patch extensions (e.g. `MotionStyleSpec` lowering `nv.motion`).
    pub(crate) extensions: crate::ext::StyleExtensions,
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
            box_borders: None,
            shape_edits: Vec::new(),
            font_variations: None,
            font_features: None,
            grid_template_columns: None,
            grid_template_rows: None,
            grid_cols_subgrid: false,
            grid_rows_subgrid: false,
            grid_auto_columns: None,
            grid_auto_rows: None,
            calc_exprs: None,
            box_shadows: None,
            font_family: None,
            list_marker: None,
            text_overflow_token: None,
            filter: None,
            backdrop_filter: None,
            mask_image: None,
            extensions: crate::ext::StyleExtensions::Empty,
        }
    }

    /// Borrows the attached [`crate::StyleExtension`] of concrete type `T`, if present on this patch.
    #[inline]
    pub fn extension<T: crate::StyleExtension>(&self) -> Option<&T> {
        self.extensions.get::<T>()
    }

    /// Mutably borrows (or default-inserts) the attached [`crate::StyleExtension`] of concrete
    /// type `T` on this patch.
    #[inline]
    pub fn extension_mut<T: crate::StyleExtension + Default>(&mut self) -> &mut T {
        self.extensions.get_or_default::<T>()
    }

    /// Returns `true` if any uninterned fill, clip-path, border-shape, text-res, or grid track resources are staged.
    #[inline]
    pub fn has_pending_resources(&self) -> bool {
        self.background_fill.is_some()
            || self.clip_path.is_some()
            || self.border_shape.is_some()
            || self.box_borders.is_some()
            || !self.shape_edits.is_empty()
            || self.font_variations.is_some()
            || self.font_features.is_some()
            || self.grid_template_columns.is_some()
            || self.grid_template_rows.is_some()
            || self.grid_cols_subgrid
            || self.grid_rows_subgrid
            || self.grid_auto_columns.is_some()
            || self.grid_auto_rows.is_some()
            || self.calc_exprs.is_some()
            || self.box_shadows.is_some()
            || self.font_family.is_some()
            || self.list_marker.is_some()
            || self.text_overflow_token.is_some()
            || self.filter.is_some()
            || self.backdrop_filter.is_some()
            || self.mask_image.is_some()
            || !self.extensions.is_empty()
    }

    /// Returns `true` if neither the row patch nor staged resources have any changes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.patch.is_empty() && !self.has_pending_resources()
    }

    /// Stages a [`BackgroundFill`] override on this patch.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(fill);
        self
    }

    /// Stages a wide-gamut or HDR solid background fill override.
    #[inline]
    pub fn background_wide(mut self, color: WideColor) -> Self {
        self.background_fill = Some(BackgroundFill::wide_solid(color));
        nativeview_tables::usage::BACKGROUND_FILL.mark();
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
        nativeview_tables::usage::BACKGROUND_FILL.mark();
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
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    /// Stages a conic (sweep) gradient [`BackgroundFill`] override (`start_angle_rad` clockwise
    /// from 12 o'clock).
    #[inline]
    pub fn conic_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        start_angle_rad: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        nativeview_tables::usage::BACKGROUND_FILL.mark();
        self.background_fill = Some(BackgroundFill::Conic(ConicGradient::new(
            center_x,
            center_y,
            start_angle_rad,
            stops,
        )));
        self
    }

    /// Alias for [`Self::conic_gradient`].
    #[inline]
    pub fn bg_conic(
        self,
        center_x: f32,
        center_y: f32,
        start_angle_rad: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.conic_gradient(center_x, center_y, start_angle_rad, stops)
    }

    /// Stages a [`BoxShape`] `clip-path` override on this patch.
    #[inline]
    pub fn clip_path(mut self, shape: BoxShape) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        self.clip_path = Some(shape);
        self
    }

    /// Stages a CSS `clip-path: path('<svg_d>')` override on this patch.
    #[inline]
    pub fn clip_path_svg(self, d: impl AsRef<str>) -> Self {
        self.clip_path(BoxShape::from_svg_path(d.as_ref()))
    }

    /// Stages uniform `Visual::border_radius`, updating any staged [`BoxShape::Rect`] corners and
    /// resetting `Visual::corner_radius_mode` to `Explicit`.
    #[inline]
    pub fn radius(mut self, r: f32) -> Self {
        let clean = crate::TypedStyle::sanitize(r).max(0.0);
        self.patch.set(nativeview_tables::tables::Visual::BORDER_RADIUS, clean);
        self.patch.set(
            nativeview_tables::tables::Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape {
            for c in corners.iter_mut() { c.radius = DimCoord::px(clean); }
        }
        self
    }

    /// Stages `Visual::corner_curve`, also updating any staged [`BoxShape::Rect`] corner kinds.
    #[inline]
    pub fn corner_curve(mut self, curve: nativeview_tables::tables::CornerCurve) -> Self {
        if curve != nativeview_tables::tables::CornerCurve::Circular {
            nativeview_tables::usage::BOX_SHAPE.mark();
        }
        self.patch.set(nativeview_tables::tables::Visual::CORNER_CURVE, curve);
        self.patch.set(nativeview_tables::tables::Visual::CORNER_SHAPE, CornerShapeKind::Round);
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

    /// Stages a unified [`BoxShape`] override on this patch (resetting `corner_radius_mode` to
    /// `Explicit`).
    #[inline]
    pub fn border_shape(mut self, shape: BoxShape) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        self.patch.set(
            nativeview_tables::tables::Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        self.border_shape = Some(shape);
        self.shape_edits.clear();
        self
    }

    /// Stages uniform [`CornerKind`]: keyword shapes write directly to `Visual::CORNER_SHAPE`
    /// so independent rules compose dynamically; parameterized shapes promote `border_shape`.
    #[inline]
    pub fn corner_shape(mut self, kind: CornerKind) -> Self {
        if let Some(ref s) = self.border_shape
            && !s.is_none()
            && !matches!(s, BoxShape::Rect { .. } | BoxShape::Inset { .. })
        {
            nativeview_tables::usage::BOX_SHAPE.mark();
            self.border_shape = Some(s.clone().corner_shape(kind));
            return self;
        }
        if let Some(csk) = CornerShapeKind::from_corner_kind(kind) {
            return self.corner_shape_kind(csk);
        }
        self.patch.set(nativeview_tables::tables::Visual::CORNER_SHAPE, CornerShapeKind::Round);
        self.edit_shape(ShapeEdit::CornerShape(kind))
    }
    /// Stages explicit per-corner specs `[TL, TR, BR, BL]` on `border_shape`.
    #[inline]
    pub fn corners(mut self, tl: CornerSpec, tr: CornerSpec, br: CornerSpec, bl: CornerSpec) -> Self {
        self.patch.set(nativeview_tables::tables::Visual::CORNER_SHAPE, CornerShapeKind::Round);
        self.patch.set(nativeview_tables::tables::Visual::CORNERS_LOGICAL, false);
        self.patch.set(
            nativeview_tables::tables::Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        self.border_shape(BoxShape::corners(tl, tr, br, bl))
    }
    /// Stages a single corner's radius (logical px) on `border_shape`.
    #[inline]
    pub fn corner_radius(mut self, corner: Corner, radius: f32) -> Self {
        self.patch.set(nativeview_tables::tables::Visual::CORNERS_LOGICAL, false);
        self.patch.set(
            nativeview_tables::tables::Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        self.edit_shape(ShapeEdit::CornerRadius(corner, radius))
    }
    /// Stages a single corner's [`CornerKind`] on `border_shape`.
    #[inline]
    pub fn corner_kind(mut self, corner: Corner, kind: CornerKind) -> Self {
        self.patch.set(nativeview_tables::tables::Visual::CORNER_SHAPE, CornerShapeKind::Round);
        self.edit_shape(ShapeEdit::CornerKind(corner, kind))
    }
    /// Stages a corner [`Cutout`] on `border_shape`.
    #[inline]
    pub fn cutout(self, corner: Corner, cutout: Cutout) -> Self {
        self.edit_shape(ShapeEdit::Cutout(corner, cutout))
    }
    /// Stages an [`EdgeNotch`] on `border_shape`.
    #[inline]
    pub fn edge_notch(self, side: Side, notch: EdgeNotch) -> Self {
        self.edit_shape(ShapeEdit::EdgeNotch(side, notch))
    }
    /// Stages a [`Callout`] on `border_shape`.
    #[inline]
    pub fn callout(self, side: Side, callout: Callout) -> Self {
        self.edit_shape(ShapeEdit::Callout(side, callout))
    }

    /// Stages OpenType variable-font axis settings (`font-variation-settings`) on this patch.
    #[inline]
    pub fn font_variations(mut self, variations: FontVariations) -> Self {
        nativeview_tables::usage::FONT_SETTINGS.mark();
        self.font_variations = Some(variations);
        self
    }

    /// Stages or updates one OpenType variable-font axis on this patch.
    #[inline]
    pub fn font_variation(mut self, tag: FontTag, value: f32) -> Self {
        crate::paint::upsert_font_variation(&mut self.font_variations, tag, value);
        self
    }

    pub(crate) fn font_features_mut(&mut self) -> &mut Option<FontFeatures> {
        &mut self.font_features
    }

    /// Stages `Layout::order` (`order: <n>`) on this patch.
    #[inline]
    pub fn order(mut self, order: i32) -> Self {
        self.patch.set(nativeview_tables::tables::Layout::ORDER, order);
        self
    }

    /// Stages `Typography::text_wrap` (`text-wrap: wrap | nowrap | balance | pretty`) on this patch.
    #[inline]
    pub fn text_wrap(mut self, mode: nativeview_tables::tables::TextWrap) -> Self {
        self.patch.set(nativeview_tables::tables::Typography::TEXT_WRAP, mode);
        self
    }

    /// Stages CSS Grid column track definitions.
    #[inline]
    pub fn grid_cols(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_cols_subgrid = false;
        self.grid_template_columns = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages CSS Grid row track definitions.
    #[inline]
    pub fn grid_rows(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_rows_subgrid = false;
        self.grid_template_rows = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages `grid-template-columns: subgrid`.
    #[inline]
    pub fn grid_cols_subgrid(mut self) -> Self {
        self.grid_template_columns = None;
        self.grid_cols_subgrid = true;
        self
    }

    /// Stages `grid-template-rows: subgrid`.
    #[inline]
    pub fn grid_rows_subgrid(mut self) -> Self {
        self.grid_template_rows = None;
        self.grid_rows_subgrid = true;
        self
    }

    /// Stages `grid-auto-columns` track sizing definitions.
    #[inline]
    pub fn grid_auto_cols(mut self, tracks: impl Into<Vec<GridSingleTrack>>) -> Self {
        self.grid_auto_columns = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages `grid-auto-rows` track sizing definitions.
    #[inline]
    pub fn grid_auto_rows(mut self, tracks: impl Into<Vec<GridSingleTrack>>) -> Self {
        self.grid_auto_rows = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages `grid-auto-flow` placement mode.
    #[inline]
    pub fn grid_auto_flow(mut self, flow: GridAutoFlow) -> Self {
        self.patch.set(nativeview_tables::tables::GridLayout::AUTO_FLOW, flow);
        self
    }

    /// Stages a single `box-shadow` override on this patch (e.g. hover elevation).
    #[inline]
    pub fn box_shadow(mut self, shadow: BoxShadow) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(Arc::from([shadow]));
        self
    }

    /// Stages multiple `box-shadow` layers on this patch (`empty` clears shadows to `none`).
    #[inline]
    pub fn box_shadows(mut self, shadows: impl Into<Vec<BoxShadow>>) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(Arc::from(shadows.into()));
        self
    }

    /// Stages pre-shared `Arc<[BoxShadow]>` layers on this patch without cloning the slice.
    #[inline]
    pub fn box_shadows_arc(mut self, shadows: Arc<[BoxShadow]>) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(shadows);
        self
    }

    /// Explicitly clears `box-shadow` to `none` when this patch is active.
    #[inline]
    pub fn clear_box_shadows(mut self) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.box_shadows = Some(Arc::from([]));
        self
    }

    /// Stages a `Typography::font_family` stack (`Res<TextRes>`) on this patch (`""` resets to
    /// the host default font).
    #[inline]
    pub fn font_family(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    /// Stages a `Typography::list_marker` template (`Res<TextRes>`) on this patch (`""` restores
    /// the default marker).
    #[inline]
    pub fn list_marker(mut self, template: impl Into<Cow<'static, str>>) -> Self {
        nativeview_tables::usage::LIST_STYLE.mark();
        self.list_marker = Some(template.into());
        self
    }

    /// Stages `Typography::text_overflow = TextOverflow::Token` and its `Typography::text_overflow_token`
    /// string (`Res<TextRes>`) on this patch (`""` clips).
    #[inline]
    pub fn text_overflow_token(mut self, token: impl Into<Cow<'static, str>>) -> Self {
        self.patch.set(
            nativeview_tables::tables::Typography::TEXT_OVERFLOW,
            nativeview_tables::tables::TextOverflow::Token,
        );
        self.text_overflow_token = Some(token.into());
        self
    }

    /// Stages `Visual::mask_image` on this patch.
    #[inline]
    pub fn mask_image(mut self, mask: MaskImage) -> Self {
        nativeview_tables::usage::MASK_IMAGE.mark();
        self.mask_image = Some(Some(mask));
        self
    }

    /// Explicitly clears `Visual::mask_image` (`mask-none`) when this patch is active.
    #[inline]
    pub fn mask_none(mut self) -> Self {
        nativeview_tables::usage::MASK_IMAGE.mark();
        self.mask_image = Some(None);
        self
    }

    /// Stages a linear gradient `mask-image` on this patch.
    #[inline]
    pub fn mask_linear(self, angle_deg: f32, stops: impl Into<Arc<[GradientStop]>>) -> Self {
        self.mask_image(MaskImage::linear(angle_deg, stops))
    }

    /// Stages a radial gradient `mask-image` on this patch.
    #[inline]
    pub fn mask_radial(
        self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(MaskImage::radial(cx, cy, rx, ry, stops))
    }

    /// Stages a conic gradient `mask-image` on this patch.
    #[inline]
    pub fn mask_conic(
        self,
        cx: f32,
        cy: f32,
        start_angle_rad: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        self.mask_image(MaskImage::conic(cx, cy, start_angle_rad, stops))
    }

    /// Stages a validated URI `mask-image` on this patch.
    #[inline]
    pub fn mask_url(self, uri: impl Into<Arc<str>>) -> Self {
        self.mask_image(MaskImage::image(uri))
    }

    /// Stages a cutout `mask-image` punching transparent holes (`clip_to_box: false`).
    #[inline]
    pub fn mask_cutout(self, shapes: impl Into<Arc<[BoxShape]>>) -> Self {
        self.mask_image(MaskImage::cutout(shapes))
    }

    /// Stages a clipped cutout `mask-image` punching transparent holes (`clip_to_box: true`).
    #[inline]
    pub fn mask_cutout_clipped(self, shapes: impl Into<Arc<[BoxShape]>>) -> Self {
        self.mask_image(MaskImage::cutout_clipped(shapes))
    }

    /// Stages a single-shape cutout `mask-image` on this patch.
    #[inline]
    pub fn mask_cutout_one(self, shape: BoxShape) -> Self {
        self.mask_image(MaskImage::cutout_one(shape))
    }

    pub(crate) fn lower_into(
        &self,
        base: RuleBase<'_>,
        scope: &mut nativeview_store::TempResources<'_>,
    ) -> RowPatch {
        use crate::payload::resources::{GridTracksRef, StyleResourceRefs};

        let mut patch = self.patch.clone();
        let resources = StyleResourceRefs {
            background_fill: self.background_fill.as_ref(),
            clip_path: self.clip_path.as_ref(),
            border_shape: self.resolve_border_shape(base).map(Cow::Owned),
            box_borders: self.box_borders.as_ref(),
            font_variations: self.font_variations.as_ref(),
            font_features: self.font_features.as_ref(),
            grid_cols: if self.grid_cols_subgrid {
                Some(GridTracksRef::Subgrid)
            } else {
                self.grid_template_columns
                    .as_ref()
                    .map(GridTracksRef::Tracks)
            },
            grid_rows: if self.grid_rows_subgrid {
                Some(GridTracksRef::Subgrid)
            } else {
                self.grid_template_rows
                    .as_ref()
                    .map(GridTracksRef::Tracks)
            },
            grid_auto_cols: self.grid_auto_columns.as_deref(),
            grid_auto_rows: self.grid_auto_rows.as_deref(),
            calc_exprs: self.calc_exprs.as_ref(),
            box_shadows: self.box_shadows.as_ref(),
            font_family: self.font_family.as_deref(),
            list_marker: self.list_marker.as_deref(),
            text_overflow_token: self.text_overflow_token.as_deref(),
            filter: self.filter.as_ref().map(|r| Cow::Owned(r.resolve(base.filter))),
            backdrop_filter: self
                .backdrop_filter
                .as_ref()
                .map(|r| Cow::Owned(r.resolve(base.backdrop_filter))),
            mask_image: self.mask_image.as_ref().map(|opt| opt.as_ref()),
        };
        resources.intern_into_patch(&mut patch, scope);
        for ext_box in self.extensions.as_slice() {
            let base_ext = base
                .extensions
                .find_by_type_id(ext_box.ext_type_id())
                .map(|b| b.0.as_ref());
            ext_box.0.lower_into_patch(base_ext, &mut patch, scope);
        }
        patch
    }
}
