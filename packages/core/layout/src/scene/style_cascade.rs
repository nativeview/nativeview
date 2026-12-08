//! The single style cascade (`[INV:single-style-cascade]`, `[INV:top-layer-single-definition]`):
//! base row -> matching `@media` -> matching `@container` -> state rules matching the node's live
//! `InteractionState`. Scene consumers (paint, stacking, hit-testing, semantics, focus) read it
//! with the layout engine's committed envs; the layout engines themselves resolve the same
//! [`StyleCascade::effective_box`] with their in-pass envs (`ResponsivePatches` impls), and
//! `TopLayerIndex` with the committed ones (`DisplayEnv`).

use nativeview_engine::InteractionTracker;
use nativeview_store::{
    Length, NodeId, NodeStore, NvTable, Prop, ResourceId, RowPatchView, ScalarField, Word,
};
use nativeview_tables::interaction::visit_state_rules_in_cascade;
use nativeview_tables::media::{ConditionalTier, cascade_display};
use nativeview_tables::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{
    ContainerType, Direction, Display, GridItem, GridLayout, Interaction, Isolation, Layout,
    LayoutRef, Overflow, Position, Scroll, StateRules, StateRulesView,
    Transform as TransformTable, Typography, Visibility, Visual, is_closed_overlay,
};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;
use crate::scene::OverlayState;

/// Responsive (`@media` / `@container`) patches of one node under a layout engine's committed
/// environment, in cascade order.
pub trait ResponsivePatches {
    /// Invokes `f` with each active `@media` and `@container` patch for `id` in cascade order.
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    );

    /// `id`'s `show_on` gate fails (`display: none` beating every rule, like Web's `!important`).
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool;

    /// Committed container-query length basis `(cq_w, cq_h)` for `id`, falling back to the
    /// viewport on uncontained axes (`(0.0, 0.0)` when unavailable).
    #[inline]
    fn committed_cq_basis(&self, _id: NodeId) -> (f32, f32) {
        (0.0, 0.0)
    }
}

impl<L: StoreLayoutEngine + ?Sized> ResponsivePatches for L {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        StoreLayoutEngine::visit_responsive_patches(self, store, id, f);
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        StoreLayoutEngine::is_show_on_hidden(self, store, id)
    }

    #[inline]
    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        StoreLayoutEngine::committed_cq_basis(self, id)
    }
}

/// `base -> @media -> @container -> state` for one scene. `Copy`, zero allocations; generic over
/// the responsive source so scenes dispatch statically (`dyn` only where a source is erased).
pub struct StyleCascade<'a, R: ResponsivePatches + ?Sized = dyn ResponsivePatches> {
    /// Active responsive (`@media` / `@container`) patch source.
    pub responsive: &'a R,
    /// Live pseudo-state; `None` resolves without state rules.
    pub interaction: Option<&'a InteractionTracker>,
    /// The scene's overlay resolution, for modal inertness ([`SemanticStyleOracle::is_inert`]);
    /// `None` (layout-internal cascades) treats nothing as inert.
    pub inert: Option<&'a OverlayState>,
}

impl<R: ResponsivePatches + ?Sized> Clone for StyleCascade<'_, R> {
    #[inline] fn clone(&self) -> Self { *self }
}

impl<R: ResponsivePatches + ?Sized> Copy for StyleCascade<'_, R> {}

/// Every style input of CSS 2.1 Appendix E stacking for one node, from one cascade visit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StackingStyle {
    pub(crate) display: Display,
    pub(crate) position: Position,
    pub(crate) z_index: Option<i32>,
    pub(crate) opacity: f32,
    pub(crate) isolation: Isolation,
    /// Non-identity transform before backend animation overrides.
    pub(crate) transform: Option<Transform2D>,
    pub(crate) visibility: Option<Visibility>,
    pub(crate) overflow_x: Option<Overflow>,
    pub(crate) overflow_y: Option<Overflow>,
    pub(crate) has_clip_path: bool,
}

/// Cascaded box-sizing and viewport-inset fields for unanchored top-layer overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OverlayBoxLayout {
    pub(crate) inset_top: Length,
    pub(crate) inset_right: Length,
    pub(crate) inset_bottom: Length,
    pub(crate) inset_left: Length,
    pub(crate) width: Length,
    pub(crate) height: Length,
    pub(crate) min_width: Length,
    pub(crate) max_width: Length,
    pub(crate) min_height: Length,
    pub(crate) max_height: Length,
}

impl<R: ResponsivePatches + ?Sized> StyleCascade<'_, R> {
    /// [`StackingStyle`] of `id`: base rows, then one cascade visit for every property (the box
    /// half through [`Self::fold_box`], so it can never diverge from [`Self::effective_box`]).
    pub(crate) fn stacking_style(&self, store: &NodeStore, id: NodeId) -> StackingStyle {
        let visual = store.try_row::<Visual>(id);
        let mut style = StackingStyle {
            display: Display::None,
            position: Position::Static,
            z_index: visual.and_then(|v| v.z_index()),
            opacity: visual.map_or(1.0, |v| v.opacity()),
            isolation: visual.map_or(Isolation::Auto, |v| v.isolation()),
            transform: transform_of_row(store, id),
            visibility: visual.map(|v| v.visibility()),
            overflow_x: visual.map(|v| v.overflow_x()),
            overflow_y: visual.map(|v| v.overflow_y()),
            has_clip_path: visual.is_some_and(|v| !v.clip_path().is_none()),
        };
        let mut tf_words = [0u32; 7];
        let mut tf_patched = false;
        let effective = self.fold_box(store, id, |_, pv| {
            if let Some(z) = pv.get_prop(Visual::Z_INDEX) { style.z_index = z; }
            if let Some(o) = pv.get_prop(Visual::OPACITY) { style.opacity = o; }
            if let Some(i) = pv.get_prop(Visual::ISOLATION) { style.isolation = i; }
            if let Some(v) = pv.get_prop(Visual::VISIBILITY) { style.visibility = Some(v); }
            if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) { style.overflow_x = Some(x); }
            if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) { style.overflow_y = Some(y); }
            if let Some(rid) = pv.get_res_id(Visual::CLIP_PATH) { style.has_clip_path = !rid.is_none(); }
            if pv.has_table::<TransformTable>() {
                if !tf_patched {
                    store.copy_row_words::<TransformTable>(id, &mut tf_words);
                    tf_patched = true;
                }
                pv.apply_table::<TransformTable>(&mut tf_words);
            }
        });
        if tf_patched {
            style.transform = transform_from_words(store, &tf_words);
        }
        style.display = effective.display;
        style.position = effective.position;
        style
    }

    /// Visits every patch overriding `id`'s base rows in cascade order; `tier` is `None` for
    /// state rules.
    #[inline]
    pub fn visit<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
        mut f: impl FnMut(Option<ConditionalTier>, RowPatchView<'s>),
    ) {
        self.responsive
            .visit_responsive_patches(store, id, &mut |tier, pv| f(Some(tier), pv));
        self.visit_state(store, id, |pv| f(None, pv));
    }

    /// Visits `id`'s active state-rule patches (the cascade's last tier). The `StateRules` row is
    /// checked before the O(chain) pseudo-state lookup.
    #[inline]
    fn visit_state<'s>(&self, store: &'s NodeStore, id: NodeId, f: impl FnMut(RowPatchView<'s>)) {
        let Some(interaction) = self.interaction else {
            return;
        };
        let Some(rules) = state_rules_of(store, id) else {
            return;
        };
        let state = interaction.state(id);
        if !state.is_empty() {
            visit_state_rules_in_cascade(rules, state, f);
        }
    }

    /// `id`'s effective box: hidden input / closed overlay / failing `show_on` -> `none`; base
    /// row; `@media` / `@container` patches (under the `contents` rule of [`cascade_display`]);
    /// active state-rule patches. The one definition layout (Taffy, Yoga), top-layer hoisting,
    /// paint, stacking, hit-testing, semantics, focus and accessibility share.
    #[inline]
    pub fn effective_box(&self, store: &NodeStore, id: NodeId) -> EffectiveBox {
        self.fold_box(store, id, |_, _| {})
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
            .visit_responsive_patches(store, id, &mut |tier, pv| {
                effective.apply(store, id, Some(tier), pv);
                also(Some(tier), pv);
            });
        self.fold_state(store, id, effective, |pv| also(None, pv))
    }

    #[inline]
    pub(crate) fn apply_state(&self, store: &NodeStore, id: NodeId, base: EffectiveBox) -> EffectiveBox {
        self.fold_state(store, id, base, |_| {})
    }

    /// Effective `Transform2D` merged word-by-word across `base -> @media -> @container -> state`.
    pub(crate) fn effective_transform(&self, store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        if self.is_display_contents(store, id) {
            return None;
        }
        let mut tf_words = [0u32; 7];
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

    /// Merges active `StateRules` `Transform` words onto `base_words` (or the base store row when
    /// `None`) and returns whether the resulting transform is non-identity.
    #[inline]
    pub(crate) fn resolve_state_transform_words(
        &self,
        store: &NodeStore,
        id: NodeId,
        base_words: Option<&[Word; 7]>,
        base_has_tf: bool,
    ) -> bool {
        let mut tf_words = [0u32; 7];
        let mut patched = false;
        self.visit_state(store, id, |pv| {
            if pv.has_table::<TransformTable>() {
                if !patched {
                    match base_words {
                        Some(w) => tf_words = *w,
                        None => store.copy_row_words::<TransformTable>(id, &mut tf_words),
                    }
                    patched = true;
                }
                pv.apply_table::<TransformTable>(&mut tf_words);
            }
        });
        if patched {
            transform_from_words(store, &tf_words).is_some()
        } else {
            base_has_tf
        }
    }

    #[inline]
    fn fold_state<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
        mut base: EffectiveBox,
        mut also: impl FnMut(RowPatchView<'s>),
    ) -> EffectiveBox {
        if !base.forced_hidden {
            self.visit_state(store, id, |pv| {
                base.apply(store, id, None, pv);
                also(pv);
            });
        }
        if base.display == Display::None {
            base.container_type = ContainerType::Normal;
        }
        base
    }

    /// The last cascaded override of `prop` on `id` (`None` = the base row value stands).
    #[inline]
    pub fn patched<T: NvTable, V: ScalarField>(
        &self,
        store: &NodeStore,
        id: NodeId,
        prop: Prop<T, V>,
    ) -> Option<V> {
        let mut out = None;
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(prop) {
                out = Some(v);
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
        let mut patched: Option<ResourceId> = None;
        self.visit(store, id, |_, pv| {
            if let Some(rid) = pv.get_res_id(Visual::BOX_SHADOWS) { patched = Some(rid); }
        });
        let rid = patched.unwrap_or_else(|| {
            if store.is_live(id) { store.row::<Visual>(id).box_shadows() } else { ResourceId::NONE }
        });
        (!rid.is_none()).then_some(rid)
    }

    /// Returns resolved `(left, top, right, bottom)` padding + border insets for paragraph box `id`.
    #[inline]
    pub fn paragraph_content_insets(&self, store: &NodeStore, id: NodeId, box_w: f32) -> (f32, f32, f32, f32) {
        let (mut bw, mut pl, mut pt, mut pr, mut pb, mut logical, mut ex_l, mut ex_r) = if store.is_live(id) {
            let (v, l) = (store.row::<Visual>(id), store.row::<Layout>(id));
            (
                v.border_width(), l.padding_left(), l.padding_top(), l.padding_right(), l.padding_bottom(),
                l.padding_inline_logical(), l.padding_phys_left(), l.padding_phys_right(),
            )
        } else {
            (0.0, Length::ZERO, Length::ZERO, Length::ZERO, Length::ZERO, false, 0.0, 0.0)
        };
        self.visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(Visual::BORDER_WIDTH) { bw = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_LEFT) { pl = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_TOP) { pt = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_RIGHT) { pr = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_BOTTOM) { pb = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_INLINE_LOGICAL) { logical = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_PHYS_LEFT) { ex_l = v; }
            if let Some(v) = pv.get_prop(Layout::PADDING_PHYS_RIGHT) { ex_r = v; }
        });
        if logical && self.is_rtl(store, id) { core::mem::swap(&mut pl, &mut pr); }
        let bw = if bw.is_finite() && bw > 0.0 { bw } else { 0.0 };
        let (cq_w, cq_h) = self.responsive.committed_cq_basis(id);
        let res = |len: Length| len.resolve_with_container(box_w, cq_w, cq_h).unwrap_or(0.0).max(0.0);
        let add_phys = |len: Length, ex: f32| match (ex.is_finite() && ex > 0.0, len.is_points(), len.is_auto()) {
            (true, true, _) => Length::points(len.value() + ex),
            (true, false, true) => Length::points(ex),
            _ => len,
        };
        (res(add_phys(pl, ex_l)) + bw, res(pt) + bw, res(add_phys(pr, ex_r)) + bw, res(pb) + bw)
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
            let Some(node) = cur else {
                break;
            };
            match self.own_direction(store, node) {
                Direction::Ltr => return false,
                Direction::Rtl => return true,
                Direction::Inherit => {
                    cur = store.parent(node).filter(|&p| p != node);
                }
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
        self.patched(store, id, Visual::VISIBILITY).unwrap_or_else(|| {
            store
                .try_row::<Visual>(id)
                .map_or(Visibility::Inherit, |v| v.visibility())
        })
    }

    #[inline]
    fn is_inert(&self, store: &NodeStore, id: NodeId) -> bool {
        self.inert.is_some_and(|o| o.is_inert_under_modal(store, id))
    }

    #[inline]
    fn is_node_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        self.interaction.is_some_and(|i| i.is_disabled(id))
            || store.try_row::<Interaction>(id).is_some_and(|i| i.disabled())
    }
}

#[inline]
pub(crate) fn transform_from_words(store: &NodeStore, words: &[Word; 7]) -> Option<Transform2D> {
    let t = store.row_from_words::<TransformTable>(words);
    let tf = Transform2D {
        translate_x: t.translate_x(), translate_y: t.translate_y(),
        scale_x: t.scale_x(), scale_y: t.scale_y(), rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(), origin_y: t.origin_y(),
    };
    (!tf.is_identity()).then_some(tf)
}

#[inline]
pub(crate) fn transform_of_row(store: &NodeStore, id: NodeId) -> Option<Transform2D> {
    let t = store.try_row::<TransformTable>(id)?;
    let tf = Transform2D {
        translate_x: t.translate_x(), translate_y: t.translate_y(),
        scale_x: t.scale_x(), scale_y: t.scale_y(), rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(), origin_y: t.origin_y(),
    };
    (!tf.is_identity()).then_some(tf)
}

/// A node's effective box-generating properties ([`StyleCascade::effective_box`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveBox {
    /// Effective CSS `display` mode.
    pub display: Display,
    /// Effective CSS `position` mode.
    pub position: Position,
    /// `Normal` whenever the node is hidden.
    pub container_type: ContainerType,
    /// Hidden regardless of `display` (hidden input, closed overlay, failing `show_on`).
    pub forced_hidden: bool,
}

impl EffectiveBox {
    pub(crate) const FORCED_HIDDEN: Self = Self {
        display: Display::None,
        position: Position::Static,
        container_type: ContainerType::Normal,
        forced_hidden: true,
    };

    #[inline]
    pub(crate) fn from_layout(
        store: &NodeStore,
        id: NodeId,
        layout: Option<LayoutRef<'_>>,
        show_on_hidden: bool,
    ) -> Self {
        if show_on_hidden || is_closed_overlay(store, id) {
            return Self::FORCED_HIDDEN;
        }
        let (display, position, container_type) = layout.map_or(
            (Display::default(), Position::Static, ContainerType::Normal),
            |l| (l.display(), l.position(), l.container_type()),
        );
        Self { display, position, container_type, forced_hidden: false }
    }

    #[inline]
    fn base(store: &NodeStore, id: NodeId) -> Self {
        Self::from_layout(store, id, store.try_row::<Layout>(id), false)
    }

    /// Folds one cascaded patch (`tier == None` for state rules).
    #[inline]
    fn apply(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        tier: Option<ConditionalTier>,
        pv: RowPatchView<'_>,
    ) {
        if let Some(d) = pv.get_prop(Layout::DISPLAY) {
            self.display = cascade_display(store, id, self.display, tier, d);
        }
        if let Some(p) = pv.get_prop(Layout::POSITION) {
            self.position = p;
        }
        if let Some(c) = pv.get_prop(Layout::CONTAINER_TYPE) {
            self.container_type = c;
        }
    }

    /// Returns `true` when `self.display == Display::None`.
    #[inline]
    pub fn is_none(self) -> bool {
        self.display == Display::None
    }

    /// Returns `true` when `self.display == Display::Contents`.
    #[inline]
    pub fn is_contents(self) -> bool {
        self.display == Display::Contents
    }

    /// `position: absolute | fixed` on a box (not `none`, not `contents`).
    #[inline]
    pub fn is_out_of_flow(self) -> bool {
        !matches!(self.display, Display::None | Display::Contents)
            && matches!(self.position, Position::Absolute | Position::Fixed)
    }
}

/// Returns `true` if any of `id`'s `StateRules` patches `display`, `position`, or `container_type`.
pub fn state_rules_patch_box(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id).is_some_and(|rules| {
        rules.iter().any(|(_, pv)| {
            pv.get_prop(Layout::DISPLAY).is_some()
                || pv.get_prop(Layout::POSITION).is_some()
                || pv.get_prop(Layout::CONTAINER_TYPE).is_some()
        })
    })
}

/// Returns `true` if any of `id`'s `StateRules` patches `Layout::direction`.
pub(crate) fn state_rules_patch_direction(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id)
        .is_some_and(|rules| rules.iter().any(|(_, pv)| pv.get_prop(Layout::DIRECTION).is_some()))
}

/// Whether any of `id`'s `StateRules` patches `Transform` (containing-block candidacy).
pub(crate) fn state_rules_patch_transform(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id)
        .is_some_and(|rules| rules.iter().any(|(_, pv)| pv.has_table::<TransformTable>()))
}

pub(crate) fn state_rules_touch_layout(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id).is_some_and(|rules| {
        rules.iter().any(|(_, pv)| {
            pv.has_table::<Layout>()
                || pv.has_table::<GridLayout>()
                || pv.has_table::<GridItem>()
                || pv.has_table::<Typography>()
                || pv.has_table::<TransformTable>()
        })
    })
}

/// `id`'s `StateRules` resource: the one place the cascade's state tier is looked up.
#[inline]
pub(crate) fn state_rules_of(store: &NodeStore, id: NodeId) -> Option<StateRulesView<'_>> {
    store
        .try_row::<Interaction>(id)
        .filter(|row| !row.state_rules().is_none())
        .and_then(|row| store.resource::<StateRules>(row.state_rules()))
}

/// A style source without responsive rules (stacking plans built outside a laid-out scene).
pub struct NoResponsivePatches;

impl ResponsivePatches for NoResponsivePatches {
    #[inline]
    fn visit_responsive_patches<'a>(&self, _: &'a NodeStore, _: NodeId, _: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>)) {}
    #[inline]
    fn is_show_on_hidden(&self, _: &NodeStore, _: NodeId) -> bool { false }
}
