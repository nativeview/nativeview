//! Deferred `border_shape` edits on a [`PendingStylePatch`], resolved against the node's base
//! shape when the rule is lowered, so `hover:corner-scoop` keeps the base `rounded-xl` radius and
//! `hover:rounded-2xl` updates a base `corner-scoop` shape instead of being shadowed by it.

use nativeview_engine::shape::{BoxShapeExt, Callout, Cutout, EdgeNotch};
use nativeview_tables::shape::{BoxShape, Corner, CornerKind, CornerSpec, DimCoord, RectShape};
use nativeview_tables::filter::FilterList;
use nativeview_tables::tables::{BoxBorders, CornerCurve, CornerShapeKind, Side, Visual};

use super::PendingStylePatch;
use crate::paint::{corner_kind_for_curve, set_shape_corner_kind, set_shape_corner_radius};

/// A `border_shape` edit staged without an explicit shape on the patch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ShapeEdit {
    CornerShape(CornerKind),
    CornerRadius(Corner, f32),
    SideRadius(u8, f32),
    CornerKind(Corner, CornerKind),
    Cutout(Corner, Cutout),
    EdgeNotch(Side, EdgeNotch),
    Callout(Side, Callout),
}

impl ShapeEdit {
    pub(super) fn apply(self, mut shape: BoxShape) -> BoxShape {
        match self {
            Self::CornerShape(kind) => shape.corner_shape(kind),
            Self::CornerRadius(corner, r) => set_shape_corner_radius(shape, corner, r),
            Self::SideRadius(mask, r) => {
                if let BoxShape::Rect { ref mut corners } | BoxShape::Inset { ref mut corners, .. } =
                    shape
                {
                    for (i, corner) in corners.iter_mut().enumerate() {
                        if (mask & (1u8 << i)) != 0 {
                            corner.radius = DimCoord::px(r.max(0.0));
                        }
                    }
                }
                shape
            }
            Self::CornerKind(corner, kind) => set_shape_corner_kind(shape, corner, kind),
            Self::Cutout(corner, cutout) => shape.cutout(corner, cutout),
            Self::EdgeNotch(side, notch) => shape.edge_notch(side, notch),
            Self::Callout(side, callout) => shape.callout(side, callout),
        }
    }
}

/// The base style values a rule's relative edits start from: the `border_shape` corner edits
/// start from the style's explicit `border_shape`, else a rect of its `border_radius` /
/// `corner_curve`; filter function edits start from its `filter` / `backdrop_filter` lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RuleBase<'a> {
    pub(crate) shape: Option<&'a BoxShape>,
    pub(crate) radius: f32,
    pub(crate) curve: CornerCurve,
    pub(crate) corner_shape: CornerShapeKind,
    pub(crate) filter: Option<&'a FilterList>,
    pub(crate) backdrop_filter: Option<&'a FilterList>,
    pub(crate) box_borders: Option<&'a BoxBorders>,
    pub(crate) extensions: &'a crate::ext::StyleExtensions,
}

impl RuleBase<'_> {
    /// Owned base shape: the explicit shape, else a uniform rect of `radius` / `corner_shape` / `curve`.
    pub(crate) fn to_shape(self) -> BoxShape {
        match self.shape {
            Some(s) if !s.is_none() => s.clone(),
            _ => {
                let kind = if self.corner_shape != CornerShapeKind::Round {
                    self.corner_shape.to_corner_kind()
                } else {
                    corner_kind_for_curve(self.curve)
                };
                BoxShape::Rect { corners: [CornerSpec::new(self.radius, kind); 4] }
            }
        }
    }

    fn has_rect_shape(self) -> bool {
        matches!(self.shape, Some(BoxShape::Rect { .. }))
    }
}

impl PendingStylePatch {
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

    /// Explicitly clears CSS `clip-path` to `none` (`BoxShape::None`) on this patch.
    #[inline]
    pub fn clip_path_none(self) -> Self {
        self.clip_path(BoxShape::None)
    }

    /// Stages uniform `Visual::border_radius`, updating any staged [`BoxShape::Rect`] corners and
    /// resetting `Visual::corner_radius_mode` to `Explicit`.
    #[inline]
    pub fn radius(mut self, r: f32) -> Self {
        let clean = crate::TypedStyle::sanitize(r).max(0.0);
        self.patch.set(Visual::BORDER_RADIUS, clean);
        self.patch.set(
            Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape {
            for c in corners.iter_mut() {
                c.radius = DimCoord::px(clean);
            }
        }
        self
    }

    /// Stages `Visual::corner_curve`, also updating any staged [`BoxShape::Rect`] corner kinds.
    #[inline]
    pub fn corner_curve(mut self, curve: CornerCurve) -> Self {
        if curve != CornerCurve::Circular {
            nativeview_tables::usage::BOX_SHAPE.mark();
        }
        self.patch.set(Visual::CORNER_CURVE, curve);
        self.patch.set(Visual::CORNER_SHAPE, CornerShapeKind::Round);
        if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape {
            let kind = corner_kind_for_curve(curve);
            for c in corners.iter_mut() {
                c.kind = kind;
            }
        }
        self
    }

    /// Shorthand for [`Self::corner_curve`] with `CornerCurve::Continuous`.
    #[inline]
    pub fn squircle(self) -> Self {
        self.corner_curve(CornerCurve::Continuous)
    }

    /// Stages a unified [`BoxShape`] override on this patch (resetting `corner_radius_mode` to
    /// `Explicit`).
    #[inline]
    pub fn border_shape(mut self, shape: BoxShape) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        self.patch.set(
            Visual::CORNER_RADIUS_MODE,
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
        self.patch.set(Visual::CORNER_SHAPE, CornerShapeKind::Round);
        self.edit_shape(ShapeEdit::CornerShape(kind))
    }

    /// Stages explicit per-corner specs `[TL, TR, BR, BL]` on `border_shape`.
    #[inline]
    pub fn corners(
        mut self,
        tl: CornerSpec,
        tr: CornerSpec,
        br: CornerSpec,
        bl: CornerSpec,
    ) -> Self {
        self.patch.set(Visual::CORNER_SHAPE, CornerShapeKind::Round);
        self.patch.set(Visual::CORNERS_LOGICAL, false);
        self.patch.set(
            Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        self.border_shape(BoxShape::corners(tl, tr, br, bl))
    }

    /// Stages a single corner's radius (logical px) on `border_shape`.
    #[inline]
    pub fn corner_radius(mut self, corner: Corner, radius: f32) -> Self {
        self.patch.set(Visual::CORNERS_LOGICAL, false);
        self.patch.set(
            Visual::CORNER_RADIUS_MODE,
            nativeview_tables::tables::CornerRadiusMode::Explicit,
        );
        self.edit_shape(ShapeEdit::CornerRadius(corner, radius))
    }

    /// Stages a single corner's [`CornerKind`] on `border_shape`.
    #[inline]
    pub fn corner_kind(mut self, corner: Corner, kind: CornerKind) -> Self {
        self.patch.set(Visual::CORNER_SHAPE, CornerShapeKind::Round);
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

    /// Applies `edit` to the explicitly staged shape, or queues it onto the node's base shape.
    pub(super) fn edit_shape(mut self, edit: ShapeEdit) -> Self {
        nativeview_tables::usage::BOX_SHAPE.mark();
        match self.border_shape.take() {
            Some(s) if !s.is_none() => self.border_shape = Some(edit.apply(s)),
            _ => self.shape_edits.push(edit),
        }
        self
    }

    /// `true` when the lowered `border_shape`, `box_borders` stripe edit, filter list, or patch
    /// extension depends on the base style.
    pub(crate) fn depends_on_base(&self) -> bool {
        !self.extensions.is_empty()
            || self.stripe_edit.is_some()
            || self.filter.as_ref().is_some_and(|r| r.relative)
            || self.backdrop_filter.as_ref().is_some_and(|r| r.relative)
            || self.border_shape.is_none()
            && (!self.shape_edits.is_empty()
                || self.patch.get_prop(Visual::BORDER_RADIUS).is_some()
                || self.patch.get_prop(Visual::CORNER_CURVE).is_some())
    }

    /// The effective `border_shape` produced when this rule is active on top of `base`, composing
    /// scalar `Visual::corner_shape`, `border_radius`, `corner_curve`, and any explicit or
    /// per-corner `BoxShape`. Returns `None` when plain scalar `border_radius` + `Round` suffices.
    pub fn resolved_border_shape(&self, base: &crate::TypedStyle) -> Option<BoxShape> {
        let rb = base.rule_base();
        let explicit = self.resolve_border_shape(rb);
        let radius = self.patch.get_prop(Visual::BORDER_RADIUS).unwrap_or(rb.radius);
        let curve = self.patch.get_prop(Visual::CORNER_CURVE).unwrap_or(rb.curve);
        let corner_shape = self.patch.get_prop(Visual::CORNER_SHAPE).unwrap_or(rb.corner_shape);
        let shape_ref = explicit.as_ref().or(rb.shape);
        if let Some(shape) = shape_ref {
            if let Some(mut rect) = RectShape::of(shape) {
                if corner_shape == CornerShapeKind::Square {
                    for c in &mut rect.corners {
                        c.radius = DimCoord::ZERO;
                        c.kind = CornerKind::Round;
                    }
                    return Some(rect.to_box_shape());
                } else if corner_shape != CornerShapeKind::Round {
                    let k = corner_shape.to_corner_kind();
                    for c in &mut rect.corners {
                        c.kind = k;
                    }
                    return Some(rect.to_box_shape());
                }
            }
            return explicit;
        }
        RectShape::resolve_composed(radius, corner_shape, curve, false, false, None)
            .map(RectShape::to_box_shape)
    }

    pub(crate) fn resolve_border_shape(&self, base: RuleBase<'_>) -> Option<BoxShape> {
        if !nativeview_tables::usage::box_shape_used() {
            return None;
        }
        if let Some(ref s) = self.border_shape {
            return Some(s.clone());
        }
        let is_concentric = self.patch.get_prop(Visual::CORNER_RADIUS_MODE)
            == Some(nativeview_tables::tables::CornerRadiusMode::Concentric);
        let radius = (!is_concentric)
            .then(|| self.patch.get_prop(Visual::BORDER_RADIUS))
            .flatten();
        let curve = self.patch.get_prop(Visual::CORNER_CURVE);
        let rect_override = base.has_rect_shape() && (radius.is_some() || curve.is_some());
        if self.shape_edits.is_empty() && !rect_override {
            return None;
        }
        let has_radius_only_edits = self
            .shape_edits
            .iter()
            .all(|e| matches!(e, ShapeEdit::CornerRadius(..) | ShapeEdit::SideRadius(..)));
        let mut shape = if has_radius_only_edits && base.shape.is_none() {
            BoxShape::Rect { corners: [CornerSpec::new(base.radius, CornerKind::Round); 4] }
        } else {
            base.to_shape()
        };
        if let BoxShape::Rect { ref mut corners } = shape {
            for c in corners.iter_mut() {
                if let Some(r) = radius { c.radius = DimCoord::px(r.max(0.0)); }
                if let Some(cv) = curve { c.kind = corner_kind_for_curve(cv); }
            }
        }
        Some(self.shape_edits.iter().fold(shape, |s, &e| e.apply(s)))
    }
}
