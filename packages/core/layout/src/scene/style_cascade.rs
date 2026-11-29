//! The single style cascade (`[INV:single-style-cascade]`, `[INV:top-layer-single-definition]`):
//! base row -> matching `@media` -> matching `@container` -> state rules matching the node's live
//! `InteractionState`. Scene consumers (paint, stacking, hit-testing, semantics, focus) read it
//! with the layout engine's committed envs; the layout engines themselves resolve the same
//! [`StyleCascade::effective_box`] with their in-pass envs (`ResponsivePatches` impls), and
//! `TopLayerIndex` with the committed ones (`DisplayEnv`).

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore, NveTable, Prop, RowPatchView, ScalarField};
use nve_tables::interaction::visit_state_rules_in_cascade;
use nve_tables::media::{ConditionalTier, cascade_display};
use nve_tables::semantics::SemanticStyleOracle;
use nve_tables::tables::{
    ContainerType, Display, Interaction, Layout, LayoutRef, Position, StateRules,
    is_closed_overlay, is_hidden_text_input,
};

use crate::StoreLayoutEngine;

/// Responsive (`@media` / `@container`) patches of one node under a layout engine's committed
/// environment, in cascade order.
pub trait ResponsivePatches {
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    );

    /// `id`'s `show_on` gate fails (`display: none` beating every rule, like Web's `!important`).
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool;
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
}

/// `base -> @media -> @container -> state` for one scene. `Copy`, zero allocations.
#[derive(Clone, Copy)]
pub struct StyleCascade<'a> {
    pub responsive: &'a dyn ResponsivePatches,
    /// Live pseudo-state; `None` resolves without state rules.
    pub interaction: Option<&'a InteractionTracker>,
}

impl StyleCascade<'_> {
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
        let Some(rules) = store
            .try_row::<Interaction>(id)
            .filter(|i| !i.state_rules().is_none())
            .and_then(|i| store.resource::<StateRules>(i.state_rules()))
        else {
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
            });
        self.apply_state(store, id, effective)
    }

    /// The cascade's state tier over an already responsive-resolved `base` (Taffy feeds its
    /// per-pass responsive memo here; [`Self::effective_box`] feeds the visited patches).
    #[inline]
    pub(crate) fn apply_state(
        &self,
        store: &NodeStore,
        id: NodeId,
        mut base: EffectiveBox,
    ) -> EffectiveBox {
        if !base.forced_hidden {
            self.visit_state(store, id, |pv| base.apply(store, id, None, pv));
        }
        if base.display == Display::None {
            base.container_type = ContainerType::Normal;
        }
        base
    }

    /// The last cascaded override of `prop` on `id` (`None` = the base row value stands).
    #[inline]
    pub fn patched<T: NveTable, V: ScalarField>(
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
}

/// The cascade as the display half of a [`SemanticStyleOracle`]: focus management, semantic
/// queries and the shared top-layer predicate resolve exactly what layout and paint resolve.
impl SemanticStyleOracle for StyleCascade<'_> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        !store.is_live(id) || self.effective_box(store, id).is_none()
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT && store.is_live(id) && self.effective_box(store, id).is_contents()
    }
}

/// A node's effective box-generating properties ([`StyleCascade::effective_box`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveBox {
    pub display: Display,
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

    /// `id`'s base box from `layout` (its own row, or a responsive-resolved one), before state
    /// rules; `show_on_hidden` is the already-evaluated `show_on` gate.
    #[inline]
    pub(crate) fn from_layout(
        store: &NodeStore,
        id: NodeId,
        layout: Option<LayoutRef<'_>>,
        show_on_hidden: bool,
    ) -> Self {
        if show_on_hidden || is_hidden_text_input(store, id) || is_closed_overlay(store, id) {
            return Self::FORCED_HIDDEN;
        }
        layout.map_or(
            Self {
                display: Display::default(),
                position: Position::Static,
                container_type: ContainerType::Normal,
                forced_hidden: false,
            },
            |l| Self {
                display: l.display(),
                position: l.position(),
                container_type: l.container_type(),
                forced_hidden: false,
            },
        )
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

    #[inline]
    pub fn is_none(self) -> bool {
        self.display == Display::None
    }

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

/// Whether any of `id`'s `StateRules` patches a box-generating property (`display`,
/// `position`): a pseudo-state change on `id` then reflows it (Web parity).
pub fn state_rules_patch_box(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Interaction>(id)
        .filter(|row| !row.state_rules().is_none())
        .and_then(|row| store.resource::<StateRules>(row.state_rules()))
        .is_some_and(|rules| {
            rules.iter().any(|(_, pv)| {
                pv.get_prop(Layout::DISPLAY).is_some() || pv.get_prop(Layout::POSITION).is_some()
            })
        })
}

/// A style source without responsive rules (stacking plans built outside a laid-out scene).
pub struct NoResponsivePatches;

impl ResponsivePatches for NoResponsivePatches {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        _store: &'a NodeStore,
        _id: NodeId,
        _f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
    }

    #[inline]
    fn is_show_on_hidden(&self, _store: &NodeStore, _id: NodeId) -> bool {
        false
    }
}
