//! Zero-allocation [`StyleCascade`] resolution for [`BoxBorders`] (per-side borders & decoupled
//! focus rings) and dynamically composed [`RectShape`]s (`corner_shape` + `border_radius` +
//! `corners_logical` + `border_shape`).

use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::shape::{BoxShapeRes, CornerKind, DimCoord, RectShape};
use nativeview_tables::tables::{
    BorderCornerJoin, BoxBorders, CornerCurve, CornerRadiusMode, CornerShapeKind,
    ResolvedBoxBorders, Visual,
};

use super::super::cascade_support::ResponsivePatches;
use super::StyleCascade;

impl<R: ResponsivePatches + ?Sized> StyleCascade<'_, R> {
    /// Resolves the cascaded [`BoxBorders`] of `id` (merging base `Visual::box_borders` and every
    /// matching rule patch in cascade order, applying shorthand clears on `BORDER_WIDTH` /
    /// `BORDER_COLOR` / `BORDER_STYLE`, and resolving active semantic color palettes). Zero allocs.
    pub fn effective_box_borders(&self, store: &NodeStore, id: NodeId) -> Option<BoxBorders> {
        if !store.is_live(id) {
            return None;
        }
        let is_rtl = self.is_rtl(store, id);
        let mut acc: Option<BoxBorders> = None;
        let apply_patch = |acc: &mut Option<BoxBorders>, pv: nativeview_store::RowPatchView<'_>| {
            if !pv.has_table::<Visual>() {
                return;
            }
            if let Some(ref mut bb) = *acc {
                if pv.get_prop(Visual::BORDER_WIDTH).is_some() {
                    bb.clear_side_widths();
                }
                if pv.get_prop(Visual::BORDER_COLOR).is_some() {
                    bb.clear_side_colors();
                }
                if pv.get_prop(Visual::BORDER_STYLE).is_some() {
                    bb.clear_side_styles();
                }
            }
            if let Some(rid) = pv.get_res_id(Visual::BOX_BORDERS) {
                if rid.is_none() {
                    *acc = None;
                } else if let Some(view) = store.resource::<BoxBorders>(rid) {
                    let patch_bb = view.to_owned();
                    match acc {
                        Some(cur) => cur.merge_from(&patch_bb, is_rtl),
                        None => *acc = Some(patch_bb),
                    }
                }
            }
        };
        // 1. Parent-authored `CHILDREN_NOT_FIRST` (`divide-*`) rules apply BELOW the child's own
        //    base row (matching Web CSS `:where(...)` specificity).
        self.responsive.visit_style_rules_scoped(
            store,
            id,
            self.interaction,
            crate::responsive::RuleVisitScope::ParentDivideOnly,
            &mut |_, pv| apply_patch(&mut acc, pv),
        );
        // 2. Child's own base `Visual` row overrides parent `divide-*`.
        let v = store.row::<Visual>(id);
        if let Some(ref mut bb) = acc {
            if v.border_width() > 0.0 {
                bb.clear_side_widths();
            }
            if v.border_color() != Rgba::TRANSPARENT {
                bb.clear_side_colors();
            }
            if v.border_style() != nativeview_tables::tables::BorderStyle::Solid {
                bb.clear_side_styles();
            }
        }
        let base_id = v.box_borders();
        if !base_id.is_none()
            && let Some(view) = store.resource::<BoxBorders>(base_id)
        {
            let base_bb = view.to_owned();
            match acc {
                Some(ref mut cur) => cur.merge_from(&base_bb, is_rtl),
                None => acc = Some(base_bb),
            }
        }
        // 3. Child's own matching `StyleRules` patches apply on top.
        self.responsive.visit_style_rules_scoped(
            store,
            id,
            self.interaction,
            crate::responsive::RuleVisitScope::OwnOnly,
            &mut |_, pv| apply_patch(&mut acc, pv),
        );
        if let Some(ref mut bb) = acc {
            if bb.is_empty() {
                return None;
            }
            if let Some(palette) = store.resolve_node_palette(id) {
                bb.resolve_palette(&palette.colors, false);
            }
        }
        acc
    }

    /// Resolves complete physical per-side borders and optional focus ring for `id` against
    /// `visual` (scalar defaults), `is_rtl`, and `id`'s active semantic palette. Zero allocs.
    #[inline]
    pub fn effective_resolved_box_borders(
        &self,
        store: &NodeStore,
        id: NodeId,
        visual: &VisualSnapshot,
    ) -> ResolvedBoxBorders {
        let bb = self.effective_box_borders(store, id);
        let is_rtl = self.is_rtl(store, id);
        let palette = store.resolve_node_palette(id).map(|p| &p.colors);
        let join = self
            .patched(store, id, Visual::BORDER_CORNER_JOIN)
            .unwrap_or(visual.border_corner_join);
        BoxBorders::resolve_with_join(
            visual.border_width,
            Rgba::from(visual.border_color),
            visual.border_style,
            bb.as_ref(),
            is_rtl,
            palette,
            join == BorderCornerJoin::FollowCurve,
        )
    }

    /// Dynamically composes a [`RectShape`] from `(border_radius, corner_shape, corner_curve,
    /// corners_logical, border_shape)` in exact cascade order so independent rules like
    /// `@md:rounded-t-xl` + `hover:corner-scoop` compose cleanly without clobbering each other.
    ///
    /// Returns `Some(rect)` when a dynamically composed/synthesized `Rect` or `Inset` shape
    /// replaces the raw `Visual::border_shape` resource (or synthesizes one from scalar
    /// `corner_shape` + `border_radius`); returns `None` when the raw `Visual::border_shape`
    /// resource or scalar `border_radius`/`corner_curve` stands unmodified. Zero allocs.
    pub fn effective_composed_rect_shape(&self, store: &NodeStore, id: NodeId) -> Option<RectShape> {
        if !store.is_live(id) {
            return None;
        }
        let v = store.row::<Visual>(id);
        let mut radius = v.border_radius();
        let mut corner_shape = v.corner_shape();
        let mut corner_curve = v.corner_curve();
        let mut corners_logical = v.corners_logical();
        let mut corner_radius_mode = v.corner_radius_mode();
        let mut shape_id = v.border_shape();
        let mut rect_override: Option<RectShape> = None;
        let mut rect_dirty = false;

        self.visit(store, id, |_, pv| {
            if !pv.has_table::<Visual>() {
                return;
            }
            if let Some(mode) = pv.get_prop(Visual::CORNER_RADIUS_MODE) {
                corner_radius_mode = mode;
            }
            if let Some(rid) = pv.get_res_id(Visual::BORDER_SHAPE) {
                shape_id = rid;
                rect_override = (!rid.is_none())
                    .then(|| store.resource::<BoxShapeRes>(rid).and_then(RectShape::of_view))
                    .flatten();
                rect_dirty = false;
            }
            if let Some(r) = pv.get_prop(Visual::BORDER_RADIUS) {
                radius = r;
                if let Some(ref mut rect) = rect_override
                    && pv.get_res_id(Visual::BORDER_SHAPE).is_none()
                {
                    let clean = if r.is_finite() && r > 0.0 { r } else { 0.0 };
                    for c in &mut rect.corners {
                        c.radius = DimCoord::px(clean);
                    }
                    rect_dirty = true;
                }
            }
            if let Some(cc) = pv.get_prop(Visual::CORNER_CURVE) {
                corner_curve = cc;
                if pv.get_prop(Visual::CORNER_SHAPE).is_none() {
                    corner_shape = match cc {
                        CornerCurve::Circular => CornerShapeKind::Round,
                        CornerCurve::Continuous => CornerShapeKind::Squircle,
                    };
                }
                if let Some(ref mut rect) = rect_override
                    && pv.get_res_id(Visual::BORDER_SHAPE).is_none()
                {
                    let kind = corner_shape.resolve_with_curve(cc);
                    for c in &mut rect.corners {
                        c.kind = kind;
                    }
                    rect_dirty = true;
                }
            }
            if let Some(cs) = pv.get_prop(Visual::CORNER_SHAPE) {
                corner_shape = cs;
                if pv.get_prop(Visual::CORNER_CURVE).is_none() {
                    corner_curve = if cs == CornerShapeKind::Squircle {
                        CornerCurve::Continuous
                    } else {
                        CornerCurve::Circular
                    };
                }
                if let Some(ref mut rect) = rect_override
                    && pv.get_res_id(Visual::BORDER_SHAPE).is_none()
                {
                    if cs == CornerShapeKind::Square {
                        for c in &mut rect.corners {
                            c.radius = DimCoord::ZERO;
                            c.kind = CornerKind::Round;
                        }
                    } else {
                        let kind = cs.resolve_with_curve(corner_curve);
                        for c in &mut rect.corners {
                            c.kind = kind;
                        }
                    }
                    rect_dirty = true;
                }
            }
            if let Some(cl) = pv.get_prop(Visual::CORNERS_LOGICAL) {
                corners_logical = cl;
            }
        });

        if corner_radius_mode == CornerRadiusMode::Concentric
            && let Some(mut rect) = self.responsive.resolved_concentric(id)
        {
            if corner_shape == CornerShapeKind::Square {
                for c in &mut rect.corners {
                    c.radius = DimCoord::ZERO;
                    c.kind = CornerKind::Round;
                }
            } else if corner_shape != CornerShapeKind::Round {
                let kind = corner_shape.to_corner_kind();
                for c in &mut rect.corners {
                    c.kind = kind;
                }
            } else if corner_curve == CornerCurve::Continuous {
                for c in &mut rect.corners {
                    c.kind = CornerKind::Squircle;
                }
            }
            return Some(rect);
        }

        let is_rtl = corners_logical && self.is_rtl(store, id);
        if let Some(mut rect) = rect_override {
            if is_rtl {
                rect.mirror_rtl();
                rect_dirty = true;
            }
            return rect_dirty.then_some(rect);
        }

        let base_view = (!shape_id.is_none())
            .then(|| store.resource::<BoxShapeRes>(shape_id))
            .flatten();
        RectShape::resolve_composed(
            radius,
            corner_shape,
            corner_curve,
            corners_logical,
            is_rtl,
            base_view,
        )
    }
}
