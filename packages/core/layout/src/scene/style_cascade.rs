//! The single style cascade (`[INV:single-style-cascade]`, `[INV:top-layer-single-definition]`):
//! base row -> matching `@media` -> matching `@container` -> state rules matching the node's live
//! `InteractionState`. Scene consumers (paint, stacking, hit-testing, semantics, focus) read it
//! with the layout engine's committed envs; the layout engines themselves resolve the same
//! [`StyleCascade::effective_box`] with their in-pass envs (`ResponsivePatches` impls), and
//! `TopLayerIndex` with the committed ones (`DisplayEnv`).

use nativeview_engine::InteractionTracker;
use nativeview_store::{
    FlatResource, Length, NodeId, NodeStore, NvTable, Prop, ResProp, ResourceId, RowPatchView,
    ScalarField,
};
#[cfg(feature = "taffy")]
use nativeview_store::Word;
use nativeview_tables::interaction::{InteractionState, visit_state_rules_in_cascade};
pub(crate) use nativeview_tables::interaction::state_rules_of;
use nativeview_tables::media::{ConditionalTier, cascade_display};
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::tables::list_marker::{is_list_marker, resolve_inherited_list_style};
use nativeview_tables::tables::ListStylePosition;
use nativeview_tables::tables::{
    Accessibility, AriaTriState, ContainerType, Direction, Display, Interaction, Isolation, Layout,
    LayoutRef, Overflow, Position, Scroll, Transform as TransformTable,
    Visibility, Visual, is_closed_overlay,
};
use nativeview_tables::transform::Transform2D;

use crate::scene::OverlayState;

pub use super::cascade_support::{NoResponsivePatches, ResponsivePatches, state_rules_patch_box};
pub(crate) use super::cascade_support::{
    OverlayBoxLayout, StackingStyle, state_rules_patch_direction,
    state_rules_touch_layout, transform_from_words, transform_of_row,
};
#[cfg(feature = "taffy")]
pub(crate) use super::cascade_support::state_rules_patch_transform;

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
            z_index: visual.and_then(|v| v.z_index()),
            opacity: visual.map_or(1.0, |v| v.opacity()),
            isolation: visual.map_or(Isolation::Auto, |v| v.isolation()),
            transform: transform_of_row(store, id),
            visibility: visual.map(|v| v.visibility()),
            overflow_x: visual.map(|v| v.overflow_x()),
            overflow_y: visual.map(|v| v.overflow_y()),
            has_clip_path: visual.is_some_and(|v| !v.clip_path().is_none()),
            has_border_shape: visual.is_some_and(|v| !v.border_shape().is_none()),
            has_filter: false,
        };
        let mut filter = visual.is_some_and(|v| !v.filter().is_none());
        let mut backdrop = visual.is_some_and(|v| !v.backdrop_filter().is_none());
        let mut tf_words = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
        let mut tf_patched = false;
        let effective = self.fold_box(store, id, |_, pv| {
            if let Some(z) = pv.get_prop(Visual::Z_INDEX) { style.z_index = z; }
            if let Some(o) = pv.get_prop(Visual::OPACITY) { style.opacity = o; }
            if let Some(i) = pv.get_prop(Visual::ISOLATION) { style.isolation = i; }
            if let Some(v) = pv.get_prop(Visual::VISIBILITY) { style.visibility = Some(v); }
            if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) { style.overflow_x = Some(x); }
            if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) { style.overflow_y = Some(y); }
            if let Some(rid) = pv.get_res_id(Visual::CLIP_PATH) { style.has_clip_path = !rid.is_none(); }
            if let Some(rid) = pv.get_res_id(Visual::BORDER_SHAPE) { style.has_border_shape = !rid.is_none(); }
            if let Some(rid) = pv.get_res_id(Visual::FILTER) { filter = !rid.is_none(); }
            if let Some(rid) = pv.get_res_id(Visual::BACKDROP_FILTER) { backdrop = !rid.is_none(); }
            if pv.has_table::<TransformTable>() {
                if !tf_patched {
                    store.copy_row_words::<TransformTable>(id, &mut tf_words);
                    tf_patched = true;
                }
                pv.apply_table::<TransformTable>(&mut tf_words);
            }
        });
        style.has_filter = filter || backdrop;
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
    /// checked before the O(chain) pseudo-state / semantic / group lookup.
    #[inline]
    fn visit_state<'s>(&self, store: &'s NodeStore, id: NodeId, f: impl FnMut(RowPatchView<'s>)) {
        let Some(rules) = state_rules_of(store, id) else {
            return;
        };
        let needed = rules.referenced_states();
        if needed.is_empty() {
            return;
        }
        let state = resolve_effective_state(store, id, self.interaction, needed);
        if !state.is_empty() {
            visit_state_rules_in_cascade(rules, state, f);
        }
    }

    /// Resolves the complete active [`InteractionState`] for `id` (live tracker states +
    /// semantic `Accessibility` states + nearest `.group` ancestor `GROUP_*` states).
    #[inline]
    pub fn effective_interaction_state(&self, store: &NodeStore, id: NodeId) -> InteractionState {
        resolve_effective_state(store, id, self.interaction, InteractionState::ALL)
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

    #[cfg(feature = "taffy")]
    #[inline]
    pub(crate) fn apply_state(&self, store: &NodeStore, id: NodeId, base: EffectiveBox) -> EffectiveBox {
        self.fold_state(store, id, base, |_| {})
    }

    /// Effective `Transform2D` merged word-by-word across `base -> @media -> @container -> state`.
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

    /// Merges active `StateRules` `Transform` words onto `base_words` (or the base store row when
    /// `None`) and returns whether the resulting transform is non-identity.
    #[cfg(feature = "taffy")]
    #[inline]
    pub(crate) fn resolve_state_transform_words(
        &self,
        store: &NodeStore,
        id: NodeId,
        base_words: Option<&[Word; nativeview_tables::tables::TRANSFORM_WORDS]>,
        base_has_tf: bool,
    ) -> bool {
        let mut tf_words = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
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
        let (mut display, mut position, container_type) = layout.map_or(
            (Display::default(), Position::Static, ContainerType::Normal),
            |l| (l.display(), l.position(), l.container_type()),
        );
        if is_list_marker(store, id) {
            // `::marker`: no box without a marker; outside markers leave the item's flow.
            let list = resolve_inherited_list_style(store, id);
            if !list.has_marker() {
                display = Display::None;
            } else if list.position == ListStylePosition::Outside {
                position = Position::Absolute;
            }
        }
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

/// Reads semantic UI states from `Accessibility` (and `Interaction::disabled`) for `id`.
#[inline]
fn semantic_state_of(store: &NodeStore, id: NodeId) -> InteractionState {
    let mut s = InteractionState::NONE;
    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        match a11y.checked() {
            Some(AriaTriState::True) => s |= InteractionState::CHECKED,
            Some(AriaTriState::Mixed) => s |= InteractionState::INDETERMINATE,
            _ => {}
        }
        if a11y.selected() == Some(AriaTriState::True) {
            s |= InteractionState::SELECTED;
        }
        if a11y.expanded() == Some(AriaTriState::True) {
            s |= InteractionState::OPEN;
        }
        if a11y.invalid() {
            s |= InteractionState::INVALID;
        }
        if a11y.read_only() {
            s |= InteractionState::READ_ONLY;
        }
    }
    if store.try_row::<Interaction>(id).is_some_and(|i| i.disabled()) {
        s |= InteractionState::DISABLED;
    }
    s
}

/// Resolves live + semantic + nearest-`.group` ancestor [`InteractionState`] for `id`, touching
/// `Accessibility` and parent chains only when `needed` actually references those bits (0-alloc).
#[inline]
pub(crate) fn resolve_effective_state(
    store: &NodeStore,
    id: NodeId,
    interaction: Option<&InteractionTracker>,
    needed: InteractionState,
) -> InteractionState {
    let mut state = interaction.map_or(InteractionState::NONE, |t| t.state(id));
    if needed.has_semantic() || needed.contains(InteractionState::DISABLED) {
        state |= semantic_state_of(store, id);
    }
    if needed.has_group() {
        let mut cur = store.parent(id).filter(|&p| p != id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(anc) = cur else {
                break;
            };
            if store
                .try_row::<Interaction>(anc)
                .is_some_and(|i| i.is_group())
            {
                let mut g_state = interaction.map_or(InteractionState::NONE, |t| t.state(anc));
                if store
                    .try_row::<Accessibility>(anc)
                    .is_some_and(|a| a.expanded() == Some(AriaTriState::True))
                {
                    g_state |= InteractionState::OPEN;
                }
                if store
                    .try_row::<Interaction>(anc)
                    .is_some_and(|i| i.disabled())
                {
                    g_state |= InteractionState::DISABLED;
                }
                state |= InteractionState::from_group_ancestor(g_state);
                break;
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
    }
    state
}
