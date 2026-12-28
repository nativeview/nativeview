//! The single style cascade (`[INV:single-style-cascade]`, `[INV:top-layer-single-definition]`):
//! base row -> matching `@media` -> matching `@container` -> state rules matching the node's live
//! `InteractionState`. Scene consumers (paint, stacking, hit-testing, semantics, focus) read it
//! with the layout engine's committed envs; the layout engines themselves resolve the same
//! [`StyleCascade::effective_box`] with their in-pass envs (`ResponsivePatches` impls), and
//! `TopLayerIndex` with the committed ones (`DisplayEnv`).

mod borders;
#[cfg(all(test, feature = "taffy"))]
mod tests;

use nativeview_abi::Key64;
use nativeview_engine::InteractionTracker;
use nativeview_store::{
    FlatResource, Length, NodeId, NodeStore, NvTable, Prop, ResProp, ResourceId, RowPatchView,
    ScalarField, Word,
};
use nativeview_tables::interaction::{style_rules_of, InteractionState};
use nativeview_tables::media::{ConditionalTier, cascade_display};
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{
    BlendMode, BorderStyle, BoxBorders, ContainerType, CornerCurve, CornerRadiusMode,
    CornerShapeKind, Direction, Display, Interaction, Isolation, Layout, Overflow,
    Position, Scroll, ScrollSnapAlign, ScrollSnapStop, Transform as TransformTable, Visibility,
    Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::responsive::eval::resolve_effective_state;
use crate::scene::OverlayState;

pub use super::cascade_support::{NoResponsivePatches, ResponsivePatches, state_rules_patch_box};
pub(crate) use super::cascade_support::{
    OverlayBoxLayout, StackingStyle, state_rules_patch_direction,
    state_rules_touch_layout, transform_from_words, transform_of_row,
};

/// `base -> @media -> @container -> state` for one scene. `Copy`, zero allocations; generic over
/// the responsive source so scenes dispatch statically (`dyn` only where a source is erased).
pub struct StyleCascade<'a, R: ResponsivePatches + ?Sized = dyn ResponsivePatches + 'a> {
    /// Active responsive (`@media` / `@container`) patch source.
    pub responsive: &'a R,
    /// Live pseudo-state; `None` resolves without state rules.
    pub interaction: Option<&'a InteractionTracker>,
    /// The scene's overlay resolution, for modal inertness ([`SemanticStyleOracle::is_inert`]);
    /// `None` (layout-internal cascades) treats nothing as inert.
    pub inert: Option<&'a OverlayState>,
}

impl<R: ResponsivePatches + ?Sized> Clone for StyleCascade<'_, R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: ResponsivePatches + ?Sized> Copy for StyleCascade<'_, R> {}

impl<R: ResponsivePatches + ?Sized> StyleCascade<'_, R> {
    /// [`StackingStyle`] of `id`: base rows, then one cascade visit for every property (the box
    /// half through [`Self::fold_box`], so it can never diverge from [`Self::effective_box`]).
    pub(crate) fn stacking_style(&self, store: &NodeStore, id: NodeId) -> StackingStyle {
        let visual = store.try_row::<Visual>(id);
        let mut style = StackingStyle {
            display: Display::None,
            position: Position::Static,
            order: store.try_row::<Layout>(id).map_or(0, |l| l.order()),
            z_index: visual.and_then(|v| v.z_index()),
            opacity: visual.map_or(1.0, |v| v.opacity()),
            isolation: visual.map_or(Isolation::Auto, |v| v.isolation()),
            mix_blend_mode: visual.map_or(BlendMode::Normal, |v| v.mix_blend_mode()),
            transform: transform_of_row(store, id),
            visibility: visual.map(|v| v.visibility()),
            overflow_x: visual.map(|v| v.overflow_x()),
            overflow_y: visual.map(|v| v.overflow_y()),
            has_clip_path: visual.is_some_and(|v| !v.clip_path().is_none()),
            has_border_shape: false,
            has_filter: false,
            has_mask_image: visual.is_some_and(|v| !v.mask_image().is_none()),
        };
        let mut shape_id = visual.map_or(ResourceId::NONE, |v| v.border_shape());
        let mut radius = visual.map_or(0.0, |v| v.border_radius());
        let mut corner_shape = visual.map_or(CornerShapeKind::Round, |v| v.corner_shape());
        let mut corner_curve = visual.map_or(CornerCurve::Circular, |v| v.corner_curve());
        let mut corners_logical = visual.is_some_and(|v| v.corners_logical());
        let mut corner_radius_mode =
            visual.map_or(CornerRadiusMode::Explicit, |v| v.corner_radius_mode());
        let mut filter = visual.is_some_and(|v| !v.filter().is_none());
        let mut backdrop = visual.is_some_and(|v| !v.backdrop_filter().is_none());
        let mut tf_words = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
        let mut tf_patched = false;
        let effective = self.fold_box(store, id, |_, pv| {
            if let Some(o) = pv.get_prop(Layout::ORDER) { style.order = o; }
            if let Some(z) = pv.get_prop(Visual::Z_INDEX) { style.z_index = z; }
            if let Some(o) = pv.get_prop(Visual::OPACITY) { style.opacity = o; }
            if let Some(i) = pv.get_prop(Visual::ISOLATION) { style.isolation = i; }
            if let Some(m) = pv.get_prop(Visual::MIX_BLEND_MODE) { style.mix_blend_mode = m; }
            if let Some(v) = pv.get_prop(Visual::VISIBILITY) { style.visibility = Some(v); }
            if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) { style.overflow_x = Some(x); }
            if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) { style.overflow_y = Some(y); }
            if let Some(rid) = pv.get_res_id(Visual::CLIP_PATH) { style.has_clip_path = !rid.is_none(); }
            if let Some(rid) = pv.get_res_id(Visual::BORDER_SHAPE) { shape_id = rid; }
            if let Some(r) = pv.get_prop(Visual::BORDER_RADIUS) { radius = r; }
            if let Some(cc) = pv.get_prop(Visual::CORNER_CURVE) {
                corner_curve = cc;
                if pv.get_prop(Visual::CORNER_SHAPE).is_none() {
                    corner_shape = match cc {
                        CornerCurve::Circular => CornerShapeKind::Round,
                        CornerCurve::Continuous => CornerShapeKind::Squircle,
                    };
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
            }
            if let Some(cl) = pv.get_prop(Visual::CORNERS_LOGICAL) { corners_logical = cl; }
            if let Some(m) = pv.get_prop(Visual::CORNER_RADIUS_MODE) { corner_radius_mode = m; }
            if let Some(rid) = pv.get_res_id(Visual::FILTER) { filter = !rid.is_none(); }
            if let Some(rid) = pv.get_res_id(Visual::BACKDROP_FILTER) { backdrop = !rid.is_none(); }
            if let Some(rid) = pv.get_res_id(Visual::MASK_IMAGE) { style.has_mask_image = !rid.is_none(); }
            if pv.has_table::<TransformTable>() {
                if !tf_patched {
                    store.copy_row_words::<TransformTable>(id, &mut tf_words);
                    tf_patched = true;
                }
                pv.apply_table::<TransformTable>(&mut tf_words);
            }
        });
        let _ = (corner_curve, corners_logical);
        let has_concentric = corner_radius_mode == CornerRadiusMode::Concentric
            && self.responsive.resolved_concentric(id).is_some();
        let has_shape_res = !shape_id.is_none()
            && store.resource::<BoxShapeRes>(shape_id).is_some_and(|v| !v.is_none());
        let has_composed_scalar =
            corner_shape != CornerShapeKind::Round && radius.is_finite() && radius > 0.0;
        style.has_border_shape = has_concentric || has_shape_res || has_composed_scalar;
        style.has_filter = filter || backdrop;
        if tf_patched {
            style.transform = transform_from_words(store, &tf_words);
        }
        style.display = effective.display;
        style.position = effective.position;
        style
    }

    /// Visits every active unified `StyleRules` patch overriding `id`'s base rows in deterministic
    /// `(layer_rank, sub_order, decl_order)` cascade order.
    #[inline]
    pub fn visit<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
        mut f: impl FnMut(Option<ConditionalTier>, RowPatchView<'s>),
    ) {
        self.responsive
            .visit_style_rules(store, id, self.interaction, &mut f);
    }

    /// Resolves the complete active [`InteractionState`] for `id` (live tracker states +
    /// semantic `Accessibility` states + nearest `.group` ancestor `GROUP_*` states).
    #[inline]
    pub fn effective_interaction_state(&self, store: &NodeStore, id: NodeId) -> InteractionState {
        resolve_effective_state(store, id, self.interaction, InteractionState::ALL)
    }

    /// `id`'s effective box: hidden input / closed overlay / failing `show_on` -> `none`; base
    /// row; all matching `StyleRules` patches (under the `contents` rule of [`cascade_display`]).
    /// The one definition layout (Taffy, Yoga), top-layer hoisting, paint, stacking, hit-testing,
    /// semantics, focus and accessibility share.
    #[inline]
    pub fn effective_box(&self, store: &NodeStore, id: NodeId) -> EffectiveBox {
        self.fold_box(store, id, |_, _| {})
    }

    /// Effective CSS `order` of `id` through `base -> @media -> @container -> state`.
    #[inline]
    pub fn order_of(&self, store: &NodeStore, id: NodeId) -> i32 {
        let mut order = store.try_row::<Layout>(id).map_or(0, |l| l.order());
        self.visit(store, id, |_, pv| {
            if let Some(o) = pv.get_prop(Layout::ORDER) {
                order = o;
            }
        });
        order
    }

    /// Effective `(scroll-snap-align, scroll-snap-stop)` of `id` through the cascade (0 allocs).
    #[inline]
    pub fn scroll_snap_item(&self, store: &NodeStore, id: NodeId) -> (ScrollSnapAlign, ScrollSnapStop) {
        let words = store.words(id, Layout::slot()).unwrap_or(Layout::DESC.defaults);
        let (mut align, mut stop) = (Layout::SCROLL_SNAP_ALIGN.get(words), Layout::SCROLL_SNAP_STOP.get(words));
        self.visit(store, id, |_, pv| {
            if let Some(a) = pv.get_prop(Layout::SCROLL_SNAP_ALIGN) { align = a; }
            if let Some(s) = pv.get_prop(Layout::SCROLL_SNAP_STOP) { stop = s; }
        });
        (align, stop)
    }

    /// Zero-visit upper bound: `true` if `id` sets non-zero `order` or `display: contents` in its
    /// base `Layout` row or any `StyleRules` patch (so stacking skips flattening with 1 visit/node).
    #[inline]
    pub(crate) fn may_have_order_or_contents(store: &NodeStore, id: NodeId) -> bool {
        if let Some(words) = store.words(id, Layout::slot())
            && (Layout::ORDER.get(words) != 0 || Layout::DISPLAY.get(words) == Display::Contents)
        {
            return true;
        }
        style_rules_of(store, id).is_some_and(|r| {
            r.summary_mask().contains(RuleSummaryMask::AFFECTS_BOX)
                && r.iter().any(|rv| {
                    rv.patch.get_prop(Layout::ORDER).is_some()
                        || rv.patch.get_prop(Layout::DISPLAY) == Some(Display::Contents)
                })
        })
    }

    /// The one box fold: [`Self::effective_box`]'s ordering, also handing every visited patch to
    /// `also` (one cascade visit for callers that need more than the box). A forced-hidden node
    /// visits nothing: it generates no box, so nothing else about it is consulted.
    #[inline]
    pub(crate) fn fold_box<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
        mut also: impl FnMut(Option<ConditionalTier>, RowPatchView<'s>),
    ) -> EffectiveBox {
        if self.responsive.is_show_on_hidden(store, id) {
            return EffectiveBox::FORCED_HIDDEN;
        }
        let mut effective = EffectiveBox::base(store, id);
        if effective.forced_hidden {
            return effective;
        }
        self.responsive
            .visit_style_rules(store, id, self.interaction, &mut |tier, pv| {
                effective.apply(store, id, tier, pv);
                also(tier, pv);
            });
        if effective.display == Display::None {
            effective.container_type = ContainerType::Normal;
        }
        effective
    }

    /// Effective `Transform2D` merged word-by-word across all matching `StyleRules`.
    pub(crate) fn effective_transform(&self, store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        if self.is_display_contents(store, id) {
            return None;
        }
        let mut tf_words = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
        let mut tf_patched = false;
        self.visit(store, id, |_, pv| {
            if pv.has_table::<TransformTable>() {
                if !tf_patched {
                    store.copy_row_words::<TransformTable>(id, &mut tf_words);
                    tf_patched = true;
                }
                pv.apply_table::<TransformTable>(&mut tf_words);
            }
        });
        if tf_patched {
            transform_from_words(store, &tf_words)
        } else {
            transform_of_row(store, id)
        }
    }

    /// The last cascaded override of `prop` on `id` (`None` = the base row value stands),
    /// resolving `WordOpKind::SemanticColor` against `id`'s active `TokenPalette` with zero allocs.
    #[inline]
    pub fn patched<T: NvTable, V: ScalarField>(
        &self,
        store: &NodeStore,
        id: NodeId,
        prop: Prop<T, V>,
    ) -> Option<V> {
        let palette = store.resolve_node_palette(id).map(|p| &p.colors);
        let mut out = None;
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop_with_palette(prop, palette) {
                out = Some(v);
            }
        });
        out
    }

    /// Reads a scalar through the cascade, falling back to the authored value or table default.
    #[inline]
    pub fn scalar<T: NvTable, V: ScalarField>(
        &self,
        store: &NodeStore,
        id: NodeId,
        prop: Prop<T, V>,
    ) -> V {
        self.patched(store, id, prop)
            .unwrap_or_else(|| prop.get(store.words(id, T::slot()).unwrap_or(T::DESC.defaults)))
    }

    /// Resolves any table `T` (core or module table such as `nv.motion`) into `out` (base row or
    /// table defaults overlaid with every matching `StyleRules` patch in cascade order), returning
    /// `true` when at least one active rule patched `T`.
    ///
    /// Performs an O(1) `RuleSummaryMask::AFFECTS_MOTION` skip for `nv.motion` with zero heap
    /// allocations when no motion rule is attached.
    #[inline]
    pub fn resolve_table<T: NvTable>(
        &self,
        store: &NodeStore,
        id: NodeId,
        out: &mut [Word],
    ) -> bool {
        store.copy_row_words::<T>(id, out);
        const MOTION_KEY: Key64 = Key64::of("nv.motion");
        if T::DESC.key == MOTION_KEY {
            let Some(rules) = style_rules_of(store, id) else {
                return false;
            };
            if !rules.summary_mask().contains(RuleSummaryMask::AFFECTS_MOTION) {
                return false;
            }
        }
        let mut patched = false;
        self.visit(store, id, |_, pv| {
            if pv.apply_table::<T>(out) {
                patched = true;
            }
        });
        patched
    }

    /// Resolves the cascaded [`ResourceId`] of resource column `prop` on any table `T` (returning
    /// `None` when no active rule overrides `prop`). Performs an O(1) `AFFECTS_MOTION` fast-path
    /// skip for `nv.motion`.
    #[inline]
    pub fn patched_res<T: NvTable, Res: FlatResource>(
        &self,
        store: &NodeStore,
        id: NodeId,
        prop: ResProp<T, Res>,
    ) -> Option<ResourceId> {
        const MOTION_KEY: Key64 = Key64::of("nv.motion");
        if T::DESC.key == MOTION_KEY {
            let rules = style_rules_of(store, id)?;
            if !rules.summary_mask().contains(RuleSummaryMask::AFFECTS_MOTION) {
                return None;
            }
        }
        let mut out = None;
        self.visit(store, id, |_, pv| {
            if let Some(rid) = pv.get_res_id(prop) {
                out = Some(rid);
            }
        });
        out
    }

    /// `id`'s effective `display`, the one definition layout, top-layer hoisting, paint,
    /// stacking, hit-testing and accessibility share: hidden input / closed overlay / failing
    /// `show_on` -> `none`; base row; `@media` / `@container` patches (under the `contents` rule
    /// of [`cascade_display`]); active state-rule patches.
    #[inline]
    pub fn display(&self, store: &NodeStore, id: NodeId) -> Display {
        self.effective_box(store, id).display
    }

    /// Returns `id`'s own cascaded `Layout::direction` (`Direction::Inherit` if unset/dead).
    #[inline]
    pub fn own_direction(&self, store: &NodeStore, id: NodeId) -> Direction {
        self.patched(store, id, Layout::DIRECTION).unwrap_or_else(|| {
            if store.is_live(id) { store.row::<Layout>(id).direction() } else { Direction::Inherit }
        })
    }

    /// Returns the cascaded `Visual::box_shadows` [`ResourceId`] for `id`, if non-empty.
    #[inline]
    pub fn box_shadows_res(&self, store: &NodeStore, id: NodeId) -> Option<ResourceId> {
        self.visual_res(store, id, Visual::BOX_SHADOWS, |v| v.box_shadows())
    }

    /// Returns the cascaded [`ResourceId`] of `Visual` resource column `prop` for `id` (the last
    /// responsive / state-rule patch wins over the authored row value `base`), if non-empty.
    #[inline]
    pub fn visual_res<Res: FlatResource>(
        &self,
        store: &NodeStore,
        id: NodeId,
        prop: ResProp<Visual, Res>,
        base: impl FnOnce(&<Visual as NvTable>::Ref<'_>) -> ResourceId,
    ) -> Option<ResourceId> {
        let mut patched: Option<ResourceId> = None;
        self.visit(store, id, |_, pv| {
            if let Some(rid) = pv.get_res_id(prop) { patched = Some(rid); }
        });
        let rid = patched.unwrap_or_else(|| {
            if store.is_live(id) { base(&store.row::<Visual>(id)) } else { ResourceId::NONE }
        });
        (!rid.is_none()).then_some(rid)
    }

    /// Resolves the CSS containing-block content-box width for `id` (walking up through inline
    /// wrappers and `display: contents`, subtracting each box ancestor's horizontal padding +
    /// border insets top-down, falling back to `fallback_w` for root). Zero heap allocations.
    #[inline]
    pub fn containing_block_content_width(
        &self,
        store: &NodeStore,
        id: NodeId,
        fallback_w: f32,
        outer_width_of: impl Fn(NodeId) -> Option<f32>,
    ) -> f32 {
        let mut chain = [NodeId::NULL; crate::MAX_TREE_DEPTH];
        let mut len = 0usize;
        let mut cur = store.parent(id);
        while let Some(p) = cur.filter(|&p| store.is_live(p)) {
            if len >= chain.len() { break; }
            if !store.is_inline(p) && self.display(store, p) != Display::Contents {
                chain[len] = p;
                len += 1;
            }
            cur = store.parent(p).filter(|&gp| gp != p);
        }
        let mut cb_w = if fallback_w.is_finite() && fallback_w >= 0.0 { fallback_w } else { 0.0 };
        for &p in chain[..len].iter().rev() {
            let outer_w = outer_width_of(p).filter(|w| w.is_finite() && *w >= 0.0).unwrap_or(cb_w);
            let (pl, _, pr, _) = self.paragraph_content_insets(store, p, cb_w);
            cb_w = (outer_w - pl - pr).max(0.0);
        }
        cb_w
    }

    /// Returns resolved `(left, top, right, bottom)` padding + border insets for paragraph box `id`.
    #[inline]
    pub fn paragraph_content_insets(&self, store: &NodeStore, id: NodeId, box_w: f32) -> (f32, f32, f32, f32) {
        let (mut bw, mut bs, mut pl, mut pt, mut pr, mut pb, mut logical, mut ex_l, mut ex_r) = if store.is_live(id) {
            let (v, l) = (store.row::<Visual>(id), store.row::<Layout>(id));
            (
                v.border_width(), v.border_style(), l.padding_left(), l.padding_top(), l.padding_right(), l.padding_bottom(),
                l.padding_inline_logical(), l.padding_phys_left(), l.padding_phys_right(),
            )
        } else {
            (0.0, BorderStyle::Solid, Length::ZERO, Length::ZERO, Length::ZERO, Length::ZERO, false, 0.0, 0.0)
        };
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(Visual::BORDER_WIDTH) { bw = v; }
            if let Some(v) = pv.get_prop(Visual::BORDER_STYLE) { bs = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_LEFT) { pl = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_TOP) { pt = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_RIGHT) { pr = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_BOTTOM) { pb = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_INLINE_LOGICAL) { logical = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_PHYS_LEFT) { ex_l = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_PHYS_RIGHT) { ex_r = v; }
        });
        let is_rtl = self.is_rtl(store, id);
        if logical && is_rtl { core::mem::swap(&mut pl, &mut pr); }
        let bb = self.effective_box_borders(store, id);
        let [bt, br, bbot, bl] = BoxBorders::resolve_layout_widths(bw, bs, bb.as_ref(), is_rtl);
        let (cq_w, cq_h) = self.responsive.committed_cq_basis(id);
        let res = |len: Length| len.resolve_with_container(box_w, cq_w, cq_h).unwrap_or(0.0).max(0.0);
        let add_phys = |len: Length, ex: f32| match (ex.is_finite() && ex > 0.0, len.is_points(), len.is_auto()) {
            (true, true, _) => Length::points(len.value() + ex),
            (true, false, true) => Length::points(ex),
            _ => len,
        };
        (res(add_phys(pl, ex_l)) + bl, res(pt) + bt, res(add_phys(pr, ex_r)) + br, res(pb) + bbot)
    }

    /// Returns `true` when `id` carries a `Scroll` row whose effective `Scroll::scrollbars`
    /// (after applying cascaded state/media/container patches) is not `Scrollbars::Never`.
    #[inline]
    pub fn shows_scrollbars(&self, store: &NodeStore, id: NodeId) -> bool {
        let Some(sc) = store.try_row::<Scroll>(id) else {
            return false;
        };
        let mut policy = sc.scrollbars();
        self.visit(store, id, |_, pv| {
            if let Some(p) = pv.get_prop(Scroll::SCROLLBARS) {
                policy = p;
            }
        });
        policy != nativeview_tables::tables::Scrollbars::Never
    }

    /// Returns `(allow_x, allow_y)` permitted scroll axes for `id` after applying cascaded patches.
    #[inline]
    pub fn scroll_axes_allow(&self, store: &NodeStore, id: NodeId) -> (bool, bool) {
        let mut axes = store.try_row::<Scroll>(id).map(|s| s.axes());
        let (mut ox, mut oy) = if store.is_live(id) {
            let v = store.row::<Visual>(id);
            (v.overflow_x(), v.overflow_y())
        } else {
            (Overflow::Visible, Overflow::Visible)
        };
        self.visit(store, id, |_, pv| {
            if let Some(a) = pv.get_prop(Scroll::AXES) { axes = Some(a); }
            if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) { ox = x; }
            if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) { oy = y; }
        });
        match axes {
            Some(a) => a.allow(),
            None => (
                matches!(ox, Overflow::Scroll | Overflow::Auto),
                matches!(oy, Overflow::Scroll | Overflow::Auto),
            ),
        }
    }

    /// Returns cascaded `[top, right, bottom, left]` `scroll-padding` insets in logical pixels
    /// for `id` (defaults to `0.0` when `Scroll` is absent or unset, overlaid with responsive/state
    /// `RowPatch` overrides).
    #[inline]
    pub fn scroll_padding(&self, store: &NodeStore, id: NodeId) -> [f32; 4] {
        let (mut t, mut r, mut b, mut l) = match store.try_row::<Scroll>(id) {
            Some(sc) => (
                sc.scroll_padding_top(),
                sc.scroll_padding_right(),
                sc.scroll_padding_bottom(),
                sc.scroll_padding_left(),
            ),
            None => (0, 0, 0, 0),
        };
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_TOP) { t = v; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_RIGHT) { r = v; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_BOTTOM) { b = v; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_LEFT) { l = v; }
        });
        [f32::from(t), f32::from(r), f32::from(b), f32::from(l)]
    }

    /// Returns `true` when `id` establishes a CSS scroll container for `position: sticky`
    /// ancestor binding (`Scroll` row permitting scrolling, or cascaded `Visual` overflow
    /// resolving to `Overflow::Scroll | Overflow::Auto | Overflow::Hidden` on either axis).
    /// Per CSS Positioned Layout 3 §3.5, `overflow: hidden` traps sticky positioning at `(0, 0)`
    /// while `overflow: visible` and `overflow: clip` do not establish a scroll container.
    #[inline]
    pub fn is_sticky_scroll_box(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut axes = store.try_row::<Scroll>(id).map(|s| s.axes());
        let (mut ox, mut oy) = if store.is_live(id) {
            let v = store.row::<Visual>(id);
            (v.overflow_x(), v.overflow_y())
        } else {
            (Overflow::Visible, Overflow::Visible)
        };
        self.visit(store, id, |_, pv| {
            if let Some(a) = pv.get_prop(Scroll::AXES) { axes = Some(a); }
            if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) { ox = x; }
            if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) { oy = y; }
        });
        axes.is_some_and(|a| { let (ax, ay) = a.allow(); ax || ay })
            || matches!(ox, Overflow::Scroll | Overflow::Auto | Overflow::Hidden)
            || matches!(oy, Overflow::Scroll | Overflow::Auto | Overflow::Hidden)
    }

    #[inline]
    pub(crate) fn overlay_box_layout(&self, store: &NodeStore, id: NodeId) -> OverlayBoxLayout {
        let mut out = if store.is_live(id) {
            let l = store.row::<Layout>(id);
            OverlayBoxLayout {
                inset_top: l.inset_top(), inset_right: l.inset_right(),
                inset_bottom: l.inset_bottom(), inset_left: l.inset_left(),
                width: l.width(), height: l.height(),
                min_width: l.min_width(), max_width: l.max_width(),
                min_height: l.min_height(), max_height: l.max_height(),
            }
        } else {
            OverlayBoxLayout::default()
        };
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(Layout::INSET_TOP) { out.inset_top = v; }
            if let Some(v) = pv.get_prop(Layout::INSET_RIGHT) { out.inset_right = v; }
            if let Some(v) = pv.get_prop(Layout::INSET_BOTTOM) { out.inset_bottom = v; }
            if let Some(v) = pv.get_prop(Layout::INSET_LEFT) { out.inset_left = v; }
            if let Some(v) = pv.get_prop(Layout::WIDTH) { out.width = v; }
            if let Some(v) = pv.get_prop(Layout::HEIGHT) { out.height = v; }
            if let Some(v) = pv.get_prop(Layout::MIN_WIDTH) { out.min_width = v; }
            if let Some(v) = pv.get_prop(Layout::MAX_WIDTH) { out.max_width = v; }
            if let Some(v) = pv.get_prop(Layout::MIN_HEIGHT) { out.min_height = v; }
            if let Some(v) = pv.get_prop(Layout::MAX_HEIGHT) { out.max_height = v; }
        });
        out
    }

    /// Resolved inherited layout direction (`true` = RTL, `false` = LTR) of `id`, walking
    /// ancestors until an explicit `Ltr`/`Rtl` is found (defaulting to LTR).
    pub fn is_rtl(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = Some(id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(node) = cur else { break };
            match self.own_direction(store, node) {
                Direction::Ltr => return false,
                Direction::Rtl => return true,
                Direction::Inherit => cur = store.parent(node).filter(|&p| p != node),
            }
        }
        false
    }
}

/// The cascade as the display half of a [`SemanticStyleOracle`]: focus management, semantic
/// queries and the shared top-layer predicate resolve exactly what layout and paint resolve.
impl<R: ResponsivePatches + ?Sized> SemanticStyleOracle for StyleCascade<'_, R> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        !store.is_live(id) || self.effective_box(store, id).is_none()
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT && store.is_live(id) && self.effective_box(store, id).is_contents()
    }

    #[inline]
    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        self.patched(store, id, Visual::VISIBILITY)
            .unwrap_or_else(|| store.try_row::<Visual>(id).map_or(Visibility::Inherit, |v| v.visibility()))
    }

    #[inline]
    fn is_inert(&self, store: &NodeStore, id: NodeId) -> bool {
        self.inert.is_some_and(|o| o.is_inert_under_modal(store, id))
            || nativeview_engine::is_subtree_inert(store, id)
    }

    #[inline]
    fn is_node_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        self.interaction.is_some_and(|i| i.is_disabled(id))
            || store.try_row::<Interaction>(id).is_some_and(|i| i.disabled())
    }
}

mod effective_box;
pub use effective_box::EffectiveBox;
