//! The single style cascade every scene consumer reads (paint, stacking, hit-testing, semantics):
//! base row -> matching `@media` -> matching `@container` (the layout engine's committed envs)
//! -> state rules matching the node's live `InteractionState`.

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore, NveTable, Prop, RowPatchView, ScalarField};
use nve_tables::interaction::visit_state_rules_in_cascade;
use nve_tables::media::{ConditionalTier, cascade_display};
use nve_tables::tables::{
    Display, Interaction, Layout, StateRules, is_closed_overlay, is_hidden_text_input,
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
        let Some(interaction) = self.interaction else {
            return;
        };
        let state = interaction.state(id);
        if state.is_empty() {
            return;
        }
        if let Some(rules) = store
            .try_row::<Interaction>(id)
            .and_then(|i| store.resource::<StateRules>(i.state_rules()))
        {
            visit_state_rules_in_cascade(rules, state, |pv| f(None, pv));
        }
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
        if is_hidden_text_input(store, id)
            || is_closed_overlay(store, id)
            || self.responsive.is_show_on_hidden(store, id)
        {
            return Display::None;
        }
        let mut display = store
            .try_row::<Layout>(id)
            .map_or(Display::default(), |l| l.display());
        self.visit(store, id, |tier, pv| {
            if let Some(d) = pv.get_prop(Layout::DISPLAY) {
                display = cascade_display(store, id, display, tier, d);
            }
        });
        display
    }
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
