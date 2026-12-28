//! Top-down concentric corner radius propagation (`CornerRadiusMode::Concentric`) and
//! paint-only incremental invalidation for [`TaffyStoreLayout`].
//!
//! When `concentric_node_count == 0 && !has_resolved`, every entry point is an O(1) no-op with
//! zero heap allocations.

use nativeview_abi::DisplayCornerRadii;
use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::shape::{BoxShapeRes, BoxShapeView, CornerKind, CornerSpec, RectShape};
use nativeview_tables::tables::{
    Accessibility, CornerCurve, CornerRadiusMode, CornerShapeKind, Interaction, Position,
    Responsive, Visual,
};

use super::container::scope::{ContainerScope, GenSlots, scope_with_anchors};
use super::responsive::sync::NodeStyleFlags;
use super::responsive::{RuleLists, responsive_rules_any, visit_node_style_rules};
use super::{TaffyStoreLayout, UnroundedBox};

/// `Visual` words whose edits can change concentric radius resolution for the edited node or its
/// concentric descendants.
pub(super) const VISUAL_CONCENTRIC_WORD_MASK: u32 = Visual::BORDER_RADIUS.word_mask()
    | Visual::CORNER_CURVE.word_mask()
    | Visual::CORNER_SHAPE.word_mask()
    | Visual::CORNERS_LOGICAL.word_mask()
    | Visual::CORNER_RADIUS_MODE.word_mask()
    | Visual::BORDER_SHAPE.word_mask();

/// Nearest enclosing rounded ancestor (or host display corners at the root) propagated top-down
/// during commit rounding and paint-only concentric passes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ConcentricParent {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) radii: [f32; 4],
    pub(super) kinds: [CornerKind; 4],
    pub(super) is_display_root: bool,
}

impl Default for ConcentricParent {
    #[inline]
    fn default() -> Self {
        Self {
            x: 0.0, y: 0.0, w: 0.0, h: 0.0,
            radii: [0.0; 4], kinds: [CornerKind::Round; 4], is_display_root: false,
        }
    }
}

/// Bitwise equality on [`RectShape`] so `-0.0` vs `+0.0` never causes spurious diffs.
#[inline]
fn same_rect_shape(a: RectShape, b: RectShape) -> bool {
    a.insets == b.insets
        && a.corners.iter().zip(&b.corners).all(|(x, y)| {
            x.kind == y.kind
                && x.radius.px.to_bits() == y.radius.px.to_bits()
                && x.radius.pct.to_bits() == y.radius.pct.to_bits()
        })
}

/// Concentric resolution state owned by [`TaffyStoreLayout`].
#[derive(Default)]
pub(super) struct ConcentricState {
    pub(super) display_corners: DisplayCornerRadii,
    pub(super) node_count: u32,
    pub(super) dirty: bool,
    pub(super) has_resolved: bool,
    pub(super) resolved: GenSlots<RectShape>,
    pub(super) changed: Vec<NodeId>,
    pub(super) epoch: u64,
    pub(super) changed_marks: Vec<u32>,
    pub(super) changed_epoch: u32,
    pub(super) walk_stack:
        Vec<(NodeId, f32, f32, bool, ContainerScope, bool, ConcentricParent)>,
}

impl ConcentricState {
    #[inline]
    pub(super) fn is_active(&self) -> bool {
        self.node_count > 0 || self.has_resolved
    }

    #[inline]
    pub(super) fn root_parent(&self, vw: f32, vh: f32) -> ConcentricParent {
        let (dc, w, h) = (self.display_corners, vw.max(0.0), vh.max(0.0));
        let max_r = 0.5 * w.min(h);
        let raw = dc.as_array();
        let kind = if dc.is_continuous() { CornerKind::Squircle } else { CornerKind::Round };
        ConcentricParent {
            x: 0.0, y: 0.0, w, h,
            radii: [raw[0].min(max_r), raw[1].min(max_r), raw[2].min(max_r), raw[3].min(max_r)],
            kinds: [kind; 4],
            is_display_root: true,
        }
    }

    pub(super) fn begin_pass(&mut self, cap: usize, clear_changed: bool) {
        if clear_changed {
            self.changed.clear();
            self.changed_epoch = self.changed_epoch.wrapping_add(1).max(1);
            if self.changed_epoch == 1 {
                self.changed_marks.fill(0);
            }
        }
        if self.is_active() {
            self.resolved.ensure_len(cap);
            if self.changed_marks.len() < cap {
                self.changed_marks.resize(cap, 0);
            }
        }
    }

    #[inline]
    fn record_changed(&mut self, id: NodeId) {
        let idx = id.index();
        if idx >= self.changed_marks.len() {
            self.changed_marks.resize(idx + 1, 0);
        }
        if self.changed_marks[idx] != self.changed_epoch {
            self.changed_marks[idx] = self.changed_epoch;
            self.changed.push(id);
            self.epoch = self.epoch.wrapping_add(1).max(1);
        }
    }

    #[inline]
    pub(super) fn set_resolved(&mut self, id: NodeId, next: RectShape) {
        self.has_resolved = true;
        if self.resolved.get(id).is_none_or(|prev| !same_rect_shape(prev, next)) {
            self.resolved.set(id, next);
            self.record_changed(id);
        }
    }

    #[inline]
    pub(super) fn clear_resolved(&mut self, id: NodeId) {
        if self.resolved.get(id).is_some() {
            self.resolved.clear_slot(id.index());
            self.record_changed(id);
        }
    }

    #[inline]
    pub(super) fn clear_slot_silent(&mut self, idx: usize) {
        self.resolved.clear_slot(idx);
    }

    pub(super) fn invalidate_all(&mut self) {
        self.node_count = 0;
        self.dirty = true;
        self.has_resolved = false;
        self.resolved.reset_all();
        self.changed.clear();
    }

    pub(super) fn reset(&mut self) {
        self.node_count = 0;
        self.dirty = false;
        self.has_resolved = false;
        self.resolved.release();
        self.changed.clear();
        self.changed_marks.clear();
        self.changed_epoch = 0;
        self.walk_stack.clear();
    }
}

/// Whether `id` is, or through any `StyleRules` patch may become, `CornerRadiusMode::Concentric`.
#[inline]
pub(super) fn node_may_be_concentric(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && !store.is_inline(id)
        && (store
            .try_row::<Visual>(id)
            .is_some_and(|v| v.corner_radius_mode() == CornerRadiusMode::Concentric)
            || responsive_rules_any(store, id, RuleLists::All, |pv| {
                pv.get_prop(Visual::CORNER_RADIUS_MODE) == Some(CornerRadiusMode::Concentric)
            }))
}

#[inline]
fn sanitize_pos(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

impl TaffyStoreLayout {
    /// Updates the host display's physical corner radii; returns `true` when changed.
    pub fn set_display_corners(&mut self, corners: DisplayCornerRadii) -> bool {
        let clean = corners.sanitized();
        if self.concentric.display_corners == clean {
            return false;
        }
        self.concentric.display_corners = clean;
        if self.concentric.is_active() || self.counts_dirty {
            self.concentric.dirty = true;
        }
        true
    }

    /// Returns the currently configured host display corner radii.
    #[inline]
    pub fn display_corners(&self) -> DisplayCornerRadii {
        self.concentric.display_corners
    }

    /// Returns the latest resolved concentric [`RectShape`] for `id`, if any.
    #[inline]
    pub fn resolved_concentric(&self, id: NodeId) -> Option<RectShape> {
        self.concentric.resolved.get(id)
    }

    /// Exact set of nodes whose resolved concentric [`RectShape`] changed in the latest pass.
    #[inline]
    pub fn changed_concentric(&self) -> &[NodeId] {
        &self.concentric.changed
    }

    /// Monotonic epoch bumped whenever any resolved concentric [`RectShape`] changes.
    #[inline]
    pub fn concentric_epoch(&self) -> u64 {
        self.concentric.epoch
    }

    /// Maintains `concentric.node_count` and sets `concentric.dirty` when `NodeStyleFlags::CONCENTRIC` flips.
    #[inline]
    pub(super) fn sync_concentric_flag(&mut self, idx: usize, was: NodeStyleFlags, now: NodeStyleFlags) {
        if was.contains(NodeStyleFlags::CONCENTRIC) != now.contains(NodeStyleFlags::CONCENTRIC) {
            if now.contains(NodeStyleFlags::CONCENTRIC) {
                self.concentric.node_count += 1;
            } else {
                self.concentric.node_count = self.concentric.node_count.saturating_sub(1);
            }
            self.concentric.dirty = true;
            let _ = idx;
        }
    }

    /// Flags `concentric.dirty` for paint-only `Visual` radius/curve/shape/mode edits when
    /// concentric nodes exist (or previously existed).
    pub(super) fn sync_concentric_visual_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        for &id in &changes.removed {
            self.concentric.clear_slot_silent(id.index());
        }
        if !self.concentric.is_active() {
            return;
        }
        if !changes.removed.is_empty()
            || !changes.created.is_empty()
            || !changes.children.is_empty()
            || changes.table(Responsive::slot()).is_some()
            || changes.table(Accessibility::slot()).is_some()
            || changes.table(Interaction::slot()).is_some()
        {
            self.concentric.dirty = true;
            return;
        }
        if let Some(td) = changes.table(Visual::slot())
            && (!td.detached.is_empty()
                || td.masks.iter().any(|&m| (m & VISUAL_CONCENTRIC_WORD_MASK) != 0))
        {
            self.concentric.dirty = true;
        }
        let _ = store;
    }

    /// Marks `concentric.dirty` when an interactive pseudo-state transition may affect concentric
    /// radius resolution.
    #[inline]
    pub(super) fn mark_concentric_dirty_on_interaction(&mut self, dirty_nodes: &[NodeId]) {
        if self.concentric.is_active() && !dirty_nodes.is_empty() {
            self.concentric.dirty = true;
        }
    }

    /// Resolves `id`'s concentric [`RectShape`] (if `CornerRadiusMode::Concentric`) and returns
    /// the [`ConcentricParent`] inherited by `id`'s children.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_node_concentric(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        scope: ContainerScope,
        interaction: Option<&InteractionTracker>,
        parent: ConcentricParent,
        cx: f32,
        cy: f32,
        bw: f32,
        bh: f32,
        is_contents: bool,
        hidden: bool,
    ) -> ConcentricParent {
        if !self.concentric.is_active() {
            return parent;
        }
        if is_contents || hidden {
            self.concentric.clear_resolved(id);
            return parent;
        }

        let (mut mode, mut radius, mut corner_shape, mut corner_curve, mut corners_logical, mut shape_id) =
            store.try_row::<Visual>(id).map_or(
                (CornerRadiusMode::Explicit, 0.0, CornerShapeKind::Round, CornerCurve::Circular, false, ResourceId::NONE),
                |v| (v.corner_radius_mode(), v.border_radius(), v.corner_shape(), v.corner_curve(), v.corners_logical(), v.border_shape()),
            );

        if store.has::<Responsive>(id) {
            visit_node_style_rules(
                store, id, Some(&self.media_env), scope, Some(&self.container_records),
                interaction, nativeview_tables::rules::RuleSummaryMask::AFFECTS_VISUAL,
                |_, pv| {
                    if !pv.has_table::<Visual>() { return; }
                    if let Some(m) = pv.get_prop(Visual::CORNER_RADIUS_MODE) { mode = m; }
                    if let Some(r) = pv.get_prop(Visual::BORDER_RADIUS) { radius = r; }
                    if let Some(cs) = pv.get_prop(Visual::CORNER_SHAPE) {
                        corner_shape = cs;
                        if pv.get_prop(Visual::CORNER_CURVE).is_none() {
                            corner_curve = if cs == CornerShapeKind::Squircle {
                                CornerCurve::Continuous
                            } else {
                                CornerCurve::Circular
                            };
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
                    }
                    if let Some(cl) = pv.get_prop(Visual::CORNERS_LOGICAL) { corners_logical = cl; }
                    if let Some(rid) = pv.get_res_id(Visual::BORDER_SHAPE) { shape_id = rid; }
                },
            );
        }

        let w = bw.max(0.0);
        let h = bh.max(0.0);
        let min_dim = w.min(h);
        let max_r = 0.5 * min_dim;

        if mode == CornerRadiusMode::Concentric {
            let floor_r = sanitize_pos(radius).min(max_r);
            let dl = (cx - parent.x).max(0.0);
            let dt = (cy - parent.y).max(0.0);
            let dr = ((parent.x + parent.w) - (cx + w)).max(0.0);
            let db = ((parent.y + parent.h) - (cy + h)).max(0.0);
            let insets = [dl.max(dt), dr.max(dt), dr.max(db), dl.max(db)];
            let mut radii = [0.0f32; 4];
            for i in 0..4 {
                let outer = parent.radii[i];
                radii[i] = if parent.is_display_root {
                    (outer - insets[i]).max(floor_r).min(max_r)
                } else if outer <= 0.0 {
                    0.0
                } else {
                    let eff_floor = floor_r.min(outer);
                    (outer - insets[i]).max(eff_floor).min(max_r)
                };
            }
            let kinds = if corner_shape == CornerShapeKind::Square {
                radii = [0.0; 4];
                [CornerKind::Round; 4]
            } else if corner_shape != CornerShapeKind::Round {
                [corner_shape.to_corner_kind(); 4]
            } else if corner_curve == CornerCurve::Continuous {
                [CornerKind::Squircle; 4]
            } else {
                parent.kinds
            };
            let rect = RectShape {
                insets: None,
                corners: [
                    CornerSpec::new(radii[0], kinds[0]),
                    CornerSpec::new(radii[1], kinds[1]),
                    CornerSpec::new(radii[2], kinds[2]),
                    CornerSpec::new(radii[3], kinds[3]),
                ],
            };
            self.concentric.set_resolved(id, rect);
            return ConcentricParent { x: cx, y: cy, w, h, radii, kinds, is_display_root: false };
        }

        // Explicit mode: clear any stale concentric slot and either seed children or pass through.
        self.concentric.clear_resolved(id);
        if corner_shape == CornerShapeKind::Square {
            return ConcentricParent {
                x: cx, y: cy, w, h, radii: [0.0; 4], kinds: [CornerKind::Round; 4],
                is_display_root: false,
            };
        }
        let shape_view = (!shape_id.is_none())
            .then(|| store.resource::<BoxShapeRes>(shape_id))
            .flatten();
        let is_rtl = corners_logical && self.resolved_rtl.get(id.index()).copied().unwrap_or(false);
        let resolve_rect_corners =
            |corners: [CornerSpec; 4], md: f32, mr: f32| -> ([f32; 4], [CornerKind; 4]) {
                let mut radii = corners.map(|c| c.radius.resolve(md).max(0.0).min(mr));
                let mut kinds = if corner_shape != CornerShapeKind::Round {
                    [corner_shape.to_corner_kind(); 4]
                } else if corner_curve == CornerCurve::Continuous {
                    corners.map(|c| {
                        if c.kind == CornerKind::Round { CornerKind::Squircle } else { c.kind }
                    })
                } else {
                    corners.map(|c| c.kind)
                };
                if is_rtl {
                    radii.swap(0, 1);
                    radii.swap(2, 3);
                    kinds.swap(0, 1);
                    kinds.swap(2, 3);
                }
                (radii, kinds)
            };
        let explicit = match shape_view {
            Some(BoxShapeView::Rect { corners }) => {
                let (radii, kinds) = resolve_rect_corners(corners, min_dim, max_r);
                Some((cx, cy, w, h, radii, kinds))
            }
            Some(BoxShapeView::Inset { top, right, bottom, left, corners }) => {
                let l = left.resolve(w);
                let r_in = right.resolve(w);
                let t = top.resolve(h);
                let b_in = bottom.resolve(h);
                let iw = (w - l - r_in).max(0.0);
                let ih = (h - t - b_in).max(0.0);
                let imin = iw.min(ih);
                let (radii, kinds) = resolve_rect_corners(corners, imin, 0.5 * imin);
                Some((cx + l, cy + t, iw, ih, radii, kinds))
            }
            Some(BoxShapeView::Capsule) => {
                Some((cx, cy, w, h, [max_r; 4], [CornerKind::Round; 4]))
            }
            Some(BoxShapeView::Circle { cx: c_x, cy: c_y, radius: c_rad }) => {
                let raw_r = sanitize_pos(
                    nativeview_engine::shape::resolve_circle_radius_px(w, h, c_rad.pct)
                        + sanitize_pos(c_rad.px),
                );
                let r = raw_r.min(max_r);
                let (center_x, center_y) = (cx + c_x.resolve(w), cy + c_y.resolve(h));
                (r > 0.0).then_some((
                    center_x - r, center_y - r, 2.0 * r, 2.0 * r,
                    [r; 4], [CornerKind::Round; 4],
                ))
            }
            _ => {
                let r = sanitize_pos(radius).min(max_r);
                (r > 0.0).then(|| {
                    (cx, cy, w, h, [r; 4], [corner_shape.resolve_with_curve(corner_curve); 4])
                })
            }
        };
        if let Some((px, py, pw, ph, radii, kinds)) = explicit
            && radii.iter().any(|&r| r > 0.0)
        {
            ConcentricParent { x: px, y: py, w: pw, h: ph, radii, kinds, is_display_root: false }
        } else {
            parent
        }
    }

    /// Returns `true` when `child` (hoisted to `root`) has effective `Position::Fixed`.
    #[inline]
    pub(super) fn is_hoisted_fixed(
        &self,
        store: &NodeStore,
        child: NodeId,
        fallback_scope: ContainerScope,
        track_scopes: bool,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        let cscope = if track_scopes {
            self.resolved_container_scope.get(child).unwrap_or_else(|| {
                scope_with_anchors(
                    store,
                    &self.container_records,
                    self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks),
                    child,
                )
            })
        } else {
            fallback_scope
        };
        self.box_of_for_concentric(store, child, cscope, interaction).position == Position::Fixed
    }

    /// Fast concentric-only walk over committed `self.boxes` with zero Taffy recompute.
    pub(super) fn run_concentric_only_pass(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
        clear_changed: bool,
    ) {
        self.concentric.dirty = false;
        if !self.concentric.is_active() {
            if clear_changed {
                self.concentric.changed.clear();
            }
            return;
        }
        self.concentric.begin_pass(store.capacity(), clear_changed);
        let root_concentric = self.concentric.root_parent(viewport.width, viewport.height);
        let track_scopes = self.container_node_count > 0 || self.has_anchor_fallbacks;

        let mut stack = core::mem::take(&mut self.concentric.walk_stack);
        stack.clear();
        stack.push((root, 0.0, 0.0, false, ContainerScope::default(), false, root_concentric));
        while let Some((id, px, py, anc_hidden, f_scope, hoisted, c_parent)) = stack.pop() {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let scope = if track_scopes {
                self.resolved_container_scope.get(id).unwrap_or_else(|| {
                    if hoisted {
                        scope_with_anchors(
                            store, &self.container_records,
                            self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks), id,
                        )
                    } else {
                        f_scope
                    }
                })
            } else {
                f_scope
            };
            let effective = self.box_of_for_concentric(store, id, scope, interaction);
            let is_contents = id != root && effective.is_contents();
            let hidden = anc_hidden || effective.is_none();
            let b = if is_contents || idx >= self.boxes.len() { UnroundedBox::default() } else { self.boxes[idx] };
            let (cx, cy) = (px + b.x, py + b.y);
            let child_concentric = self.resolve_node_concentric(
                store, id, scope, interaction, c_parent, cx, cy, b.w, b.h, is_contents, hidden,
            );
            if self.boundary_candidate_count > 0
                && !hidden && !is_contents && id != root
                && let Some(mut rec) = self.boundary_records.get(id)
            {
                rec.enclosing_concentric = c_parent;
                self.boundary_records.set(id, rec);
            }
            if !hidden {
                for &child in self.hoisted.get(idx).iter().rev() {
                    if store.is_live(child) {
                        let hoisted_parent = if id == root
                            && (self.top_layer.is_hoisted(child)
                                || self.is_hoisted_fixed(store, child, scope, track_scopes, interaction))
                        {
                            root_concentric
                        } else {
                            child_concentric
                        };
                        stack.push((child, cx, cy, false, scope, true, hoisted_parent));
                    }
                }
            }
            if !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    let may_oof = self.style_flags.get(child.index())
                        .is_some_and(|fl| fl.contains(NodeStyleFlags::OUT_OF_FLOW));
                    if self.top_layer.is_hoisted(child)
                        || (!hidden && may_oof
                            && self.box_of_for_concentric(store, child, scope, interaction).is_out_of_flow())
                    {
                        continue;
                    }
                    stack.push((child, cx, cy, hidden, scope, false, child_concentric));
                }
            }
        }
        self.concentric.walk_stack = stack;
        self.concentric.has_resolved = self.concentric.node_count > 0;
    }
}
