//! Deferred `border_shape` edits on a [`PendingStylePatch`], resolved against the node's base
//! shape when the rule is lowered, so `hover:corner-scoop` keeps the base `rounded-xl` radius and
//! `hover:rounded-2xl` updates a base `corner-scoop` shape instead of being shadowed by it.

use nativeview_engine::shape::{BoxShapeExt, Callout, Cutout, EdgeNotch};
use nativeview_tables::shape::{BoxShape, Corner, CornerKind, CornerSpec, DimCoord};
use nativeview_tables::filter::FilterList;
use nativeview_tables::tables::{CornerCurve, Side, Visual};

use super::PendingStylePatch;
use crate::paint::{corner_kind_for_curve, set_shape_corner_kind, set_shape_corner_radius};

/// A `border_shape` edit staged without an explicit shape on the patch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ShapeEdit {
    CornerShape(CornerKind),
    CornerRadius(Corner, f32),
    CornerKind(Corner, CornerKind),
    Cutout(Corner, Cutout),
    EdgeNotch(Side, EdgeNotch),
    Callout(Side, Callout),
}

impl ShapeEdit {
    fn apply(self, shape: BoxShape) -> BoxShape {
        match self {
            Self::CornerShape(kind) => shape.corner_shape(kind),
            Self::CornerRadius(corner, r) => set_shape_corner_radius(shape, corner, r),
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
    pub(crate) filter: Option<&'a FilterList>,
    pub(crate) backdrop_filter: Option<&'a FilterList>,
    pub(crate) extensions: &'a crate::ext::StyleExtensions,
}

impl RuleBase<'_> {
    /// Owned base shape: the explicit shape, else a uniform rect of `radius` / `curve`.
    pub(crate) fn to_shape(self) -> BoxShape {
        match self.shape {
            Some(s) if !s.is_none() => s.clone(),
            _ => BoxShape::Rect { corners: [CornerSpec::new(self.radius, corner_kind_for_curve(self.curve)); 4] },
        }
    }

    fn has_rect_shape(self) -> bool {
        matches!(self.shape, Some(BoxShape::Rect { .. }))
    }
}

impl PendingStylePatch {
    /// Applies `edit` to the explicitly staged shape, or queues it onto the node's base shape.
    pub(super) fn edit_shape(mut self, edit: ShapeEdit) -> Self {
        match self.border_shape.take() {
            Some(s) if !s.is_none() => self.border_shape = Some(edit.apply(s)),
            _ => self.shape_edits.push(edit),
        }
        self
    }

    /// `true` when the lowered `border_shape`, filter list, or patch extension depends on the base style.
    pub(crate) fn depends_on_base(&self) -> bool {
        !self.extensions.is_empty()
            || self.filter.as_ref().is_some_and(|r| r.relative)
            || self.backdrop_filter.as_ref().is_some_and(|r| r.relative)
            || self.border_shape.is_none()
            && (!self.shape_edits.is_empty()
                || self.patch.get_prop(Visual::BORDER_RADIUS).is_some()
                || self.patch.get_prop(Visual::CORNER_CURVE).is_some())
    }

    /// The `border_shape` this rule stages on a node styled by `base`: the explicit staged shape,
    /// else the base shape with this patch's radius, curve and corner edits applied. `None` when
    /// the rule leaves the base shape untouched.
    pub fn resolved_border_shape(&self, base: &crate::TypedStyle) -> Option<BoxShape> {
        self.resolve_border_shape(base.rule_base())
    }

    pub(crate) fn resolve_border_shape(&self, base: RuleBase<'_>) -> Option<BoxShape> {
        if let Some(ref s) = self.border_shape {
            return Some(s.clone());
        }
        let radius = self.patch.get_prop(Visual::BORDER_RADIUS);
        let curve = self.patch.get_prop(Visual::CORNER_CURVE);
        let rect_override = base.has_rect_shape() && (radius.is_some() || curve.is_some());
        if self.shape_edits.is_empty() && !rect_override {
            return None;
        }
        let mut shape = base.to_shape();
        if let BoxShape::Rect { ref mut corners } = shape {
            for c in corners.iter_mut() {
                if let Some(r) = radius { c.radius = DimCoord::px(r.max(0.0)); }
                if let Some(cv) = curve { c.kind = corner_kind_for_curve(cv); }
            }
        }
        Some(self.shape_edits.iter().fold(shape, |s, &e| e.apply(s)))
    }
}
