//! Per-frame pose resolution for [`super::ProjectionEngine`] ([`ProjectedPose`]): maps every
//! flight back into its node's layout space (parents first), applies `ClipMorph` / position-only
//! fitting, counter-scales `PreserveAspect` nodes, cross-fades shared sources, and hides covered
//! owners.

use nativeview_engine::{
    LayoutRect, NodePublishOverride, OVERRIDE_BORDER_RADIUS, OVERRIDE_CLIP_RECT, OVERRIDE_OPACITY,
    OVERRIDE_ROTATE_DEG, OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y, OVERRIDE_TOP_LAYER_PROMOTE,
    OVERRIDE_TRANSFORM, OVERRIDE_TRANSFORM_ANY_MASK, OVERRIDE_TRANSLATE_X, OVERRIDE_TRANSLATE_Y,
};
use nativeview_physics::alpha_compensated_crossfade;
use nativeview_tables::transform::Transform2D;

use super::engine::{ProjectionEngine, NO_SLOT};
use super::scale_correct::{
    axis_scale, clip_morph, compensated_radius, hero, map_rect, matrix_of, then, unmap_rect, LocalFlip,
};
use super::table::{LayoutAnimMode, SharedContentMode};

pub(super) fn opacity(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 1.0 }
}

/// A node's projection output for one frame, composed by adapters with the node's own values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedPose {
    pub(crate) flip: LocalFlip,
    pub(crate) size: (f32, f32),
    /// Corner radius to publish (already compensated for the node's total scale).
    pub radius: Option<f32>,
    /// Elliptical `(rx, ry)` form of [`Self::radius`] (CSS `border-radius: rx / ry`), exact on
    /// both axes.
    pub radius_xy: Option<(f32, f32)>,
    /// Opacity multiplier (cross-fade, covered owner).
    pub opacity: Option<f32>,
    /// Paint as a top-layer root (`OVERRIDE_TOP_LAYER_PROMOTE`).
    pub promote: bool,
    /// A covered or fading source paints without intercepting input.
    pub inert: bool,
    /// Clip in the node's own border-box space and its corner radius (`OVERRIDE_CLIP_RECT`).
    pub clip: Option<(LayoutRect, f32)>,
}

impl ProjectedPose {
    pub(crate) const NONE: Self = Self {
        flip: LocalFlip::IDENTITY,
        size: (0.0, 0.0),
        radius: None,
        radius_xy: None,
        opacity: None,
        promote: false,
        inert: false,
        clip: None,
    };

    /// Laid-out `(width, height)` the pose applies to.
    #[inline]
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// The identity pose for the same box (a flight that ended).
    #[inline]
    pub fn at_rest(&self) -> Self {
        Self { size: self.size, ..Self::NONE }
    }

    /// `true` when the pose changes nothing.
    #[inline]
    pub fn is_none(&self) -> bool {
        self.flip.is_identity()
            && self.radius.is_none()
            && self.opacity.is_none()
            && !self.inert
            && !self.promote
            && self.clip.is_none()
    }

    /// `true` when the pose moves or scales the node.
    #[inline]
    pub fn has_transform(&self) -> bool {
        !self.flip.is_identity()
    }

    /// The node's transform with this pose applied after `base` (its own animated or authored
    /// transform), around the center of its laid-out box.
    #[inline]
    pub fn transform(&self, base: Option<Transform2D>) -> Option<Transform2D> {
        if self.flip.is_identity() {
            return base;
        }
        Some(self.flip.compose(&base.unwrap_or(Transform2D::IDENTITY), self.size.0, self.size.1))
    }

    /// [`Self::transform`] as one center-origin transform even when the pose does not move the
    /// node (Web keyframes keep a constant `transform-origin`).
    #[inline]
    pub fn center_transform(&self, base: Transform2D) -> Transform2D {
        self.flip.compose(&base, self.size.0, self.size.1)
    }

    /// `base` opacity times this pose's multiplier.
    #[inline]
    pub fn opacity_of(&self, base: f32) -> f32 {
        self.opacity.map_or(base, |o| base * o)
    }

    /// Folds this pose into `ov` (a node's publish override), using `authored_transform` /
    /// `authored_opacity` for channels `ov` does not override itself.
    pub fn apply_to(&self, ov: &mut NodePublishOverride, authored_transform: Transform2D, authored_opacity: f32) {
        if self.has_transform() {
            let mut base = authored_transform;
            if ov.mask & OVERRIDE_TRANSFORM != 0 {
                base = ov.transform;
            } else {
                let t = ov.transform;
                for (bit, dst, src) in [
                    (OVERRIDE_TRANSLATE_X, &mut base.translate_x, t.translate_x),
                    (OVERRIDE_TRANSLATE_Y, &mut base.translate_y, t.translate_y),
                    (OVERRIDE_SCALE_X, &mut base.scale_x, t.scale_x),
                    (OVERRIDE_SCALE_Y, &mut base.scale_y, t.scale_y),
                    (OVERRIDE_ROTATE_DEG, &mut base.rotate_deg, t.rotate_deg),
                ] {
                    if ov.mask & bit != 0 {
                        *dst = src;
                    }
                }
            }
            ov.mask = (ov.mask & !OVERRIDE_TRANSFORM_ANY_MASK) | OVERRIDE_TRANSFORM;
            ov.transform = self.flip.compose(&base, self.size.0, self.size.1);
        }
        if let Some(r) = self.radius {
            ov.mask |= OVERRIDE_BORDER_RADIUS;
            ov.border_radius = r;
        }
        if let Some(o) = self.opacity {
            let base = if ov.mask & OVERRIDE_OPACITY != 0 { ov.opacity } else { authored_opacity };
            ov.mask |= OVERRIDE_OPACITY;
            ov.opacity = (base * o).clamp(0.0, 1.0);
        }
        if self.promote {
            ov.mask |= OVERRIDE_TOP_LAYER_PROMOTE;
        }
        if let Some((rect, radius)) = self.clip {
            ov.mask |= OVERRIDE_CLIP_RECT;
            ov.clip_rect = nativeview_abi::NvLayoutRect { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
            ov.clip_radius = radius;
        }
    }
}

impl ProjectionEngine {
    /// Both halves of a cross-fade use the lead's clock. Check the partner generation
    /// before borrowing it so an old follower cannot adopt a recycled slot.
    pub(super) fn display_flight(&self, n: &super::engine::PNode) -> Option<super::engine::Flight> {
        n.flight.or_else(|| self.node(n.follow)?.flight.filter(|f| f.partner == n.id))
    }

    /// Recomputes every tracked node's pose, live matrix, and visual rect (parents first).
    pub(crate) fn resolve(&mut self) {
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            self.resolve_node(slot);
        }
    }

    fn resolve_node(&mut self, slot: u32) {
        let Some(n) = self.node(slot) else {
            return;
        };
        let id = n.id;
        let Some(layout) = self.effective_layout(n) else {
            self.set_pose(slot, ProjectedPose::NONE);
            return;
        };
        // The flight driving this node: its own, or the lead's it cross-fades along with.
        let flight = self.display_flight(n);
        let follower = n.flight.is_none() && n.follow != NO_SLOT;
        let promoted = flight.is_some_and(|f| f.promote);
        let pm = self.parent_map(slot, promoted, true);
        let parent_acc = match self.node(n.proj_parent) {
            Some(p) if !promoted => p.acc_scale,
            _ => (1.0, 1.0),
        };
        let mut pose = ProjectedPose { size: (layout.width, layout.height), ..ProjectedPose::NONE };
        let mut acc = parent_acc;
        let view = match flight {
            Some(f) => {
                let rest = map_rect(&self.parent_map(slot, promoted, false), hero(layout, n.radius));
                let cur = if f.fade.is_some() { rest } else { f.f.sample().current_rect };
                let local = unmap_rect(&pm, cur).unwrap_or(hero(layout, n.radius));
                let (psx, psy) = axis_scale(&pm);
                if f.shared && n.spec.shared.content == SharedContentMode::ClipMorph {
                    let fit = clip_morph(local, layout);
                    pose.flip = fit.flip;
                    pose.clip = Some((fit.clip, cur.border_radius / (fit.scale * psx.min(psy))));
                    // The rounded clip owns the corners; the authored radius would round the
                    // uncropped box underneath it.
                    if n.radius > 0.0 {
                        pose.radius = Some(0.0);
                        pose.radius_xy = Some((0.0, 0.0));
                    }
                } else if !f.shared
                    && matches!(n.spec.mode, LayoutAnimMode::Position | LayoutAnimMode::LocalPosition)
                {
                    pose.flip = LocalFlip::position_only(local, layout);
                } else {
                    pose.flip = LocalFlip::between(local, layout);
                }
                if pose.clip.is_none() && (n.radius > 0.0 || cur.border_radius > 0.0) {
                    let total = (psx * pose.flip.scale.0, psy * pose.flip.scale.1);
                    pose.radius = Some(compensated_radius(cur.border_radius, total));
                    pose.radius_xy = Some(nativeview_physics::compensated_border_radius(cur.border_radius, total.0, total.1));
                }
                pose.promote = f.promote;
                if !f.partner.is_null() || f.fade.is_some() {
                    let (src, dst) = alpha_compensated_crossfade(f.progress());
                    pose.opacity = Some(if follower { src } else { dst });
                }
                acc = (parent_acc.0 * pose.flip.scale.0, parent_acc.1 * pose.flip.scale.1);
                cur
            }
            None => {
                if n.spec.mode == LayoutAnimMode::PreserveAspect
                    && ((acc.0 - 1.0).abs() > 1e-5 || (acc.1 - 1.0).abs() > 1e-5)
                {
                    let (ix, iy) = nativeview_physics::inverse_child_scale(acc.0, acc.1);
                    pose.flip = LocalFlip::scale(ix, iy);
                    acc = (1.0, 1.0);
                }
                map_rect(&pm, hero(layout, n.radius))
            }
        };
        if flight.is_none() && n.spec.is_shared() && self.shared.is_covered(n.spec.layout_id, id) {
            pose.opacity = Some(0.0);
        }
        pose.inert = follower || (n.spec.is_shared() && self.shared.is_covered(n.spec.layout_id, id));
        let own = pose.transform(Some(n.base_tf)).unwrap_or(n.base_tf);
        let live = then(&matrix_of(&own, layout), &pm);
        let Some(m) = self.node_mut(slot) else { return };
        m.live = live;
        m.acc_scale = acc;
        m.view = Some(view);
        self.set_pose(slot, pose);
    }

    fn set_pose(&mut self, slot: u32, pose: ProjectedPose) {
        let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::as_mut) else { return };
        if n.pose == pose {
            return;
        }
        let old = core::mem::replace(&mut n.pose, pose);
        self.changed.push(n.id);
        if old.promote != pose.promote {
            self.promotions_changed = true;
        }
        if !old.is_none() && pose.is_none() {
            self.settled.push(n.id);
        }
    }
}
