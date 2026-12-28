//! [`DisplayEnv`]: the committed inputs of the shared [`StyleCascade`] that a layout engine
//! holds itself (its `@media` env, committed per-node `@container` envs, live pseudo-state), so
//! [`crate::TopLayerIndex`] decides hoisting with exactly what layout, paint, hit-testing, focus
//! and accessibility resolve. `Copy`, no closures, zero allocations.

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore, RowPatchView};
use nativeview_tables::container::ContainerEnv;
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{ContainerType, Direction, Display, Layout};

use crate::scene::{EffectiveBox, ResponsivePatches, StyleCascade};
use crate::responsive::scope::{
    ContainerRecord, ContainerScope, GenSlots, committed_container_scope,
};
use crate::responsive::{
    container_content_box, is_node_show_on_hidden, visit_node_style_rules,
    visit_node_style_rules_measured,
};
use nativeview_tables::rules::RuleSummaryMask;

/// Committed cascade inputs. `Default` resolves the static rows only (engines without
/// responsive support, store-only callers).
#[derive(Clone, Copy, Default)]
pub struct DisplayEnv<'a> {
    /// `@media` / `show_on` environment; `None` ignores `Responsive` rows.
    pub media: Option<&'a MediaEnv>,
    /// Committed per-node `@container` scopes of the last pass (engine-internal).
    pub(crate) container_scopes: Option<&'a GenSlots<ContainerScope>>,
    /// Committed per-container records of the last pass (for named `@container <name>` queries).
    pub(crate) container_records: Option<&'a GenSlots<ContainerRecord>>,
    /// Live pseudo-state for `StyleRules` patches.
    pub interaction: Option<&'a InteractionTracker>,
}

impl<'a> DisplayEnv<'a> {
    /// Static rows plus live pseudo-state (engines without `@media` / `@container` support).
    #[inline]
    pub fn with_interaction(interaction: Option<&'a InteractionTracker>) -> Self {
        Self {
            interaction,
            ..Self::default()
        }
    }

    /// Full responsive environment (`@media`, committed `@container` scopes/records, and live
    /// pseudo-state) shared by layout engines with responsive query support.
    #[inline]
    pub fn with_responsive(
        media: Option<&'a MediaEnv>,
        container_scopes: Option<&'a GenSlots<ContainerScope>>,
        container_records: Option<&'a GenSlots<ContainerRecord>>,
        interaction: Option<&'a InteractionTracker>,
    ) -> Self {
        Self {
            media,
            container_scopes,
            container_records,
            interaction,
        }
    }

    #[inline]
    fn cascade(&self) -> StyleCascade<'_, Self> {
        StyleCascade {
            responsive: self,
            interaction: self.interaction,
            inert: None,
        }
    }

    /// `id`'s [`EffectiveBox`] under these inputs.
    #[inline]
    pub fn effective_box(&self, store: &NodeStore, id: NodeId) -> EffectiveBox {
        self.cascade().effective_box(store, id)
    }

    /// Returns `id`'s effective CSS `Display` mode under this environment.
    #[inline]
    pub fn display(&self, store: &NodeStore, id: NodeId) -> Display {
        self.effective_box(store, id).display
    }

    /// Returns `id`'s effective CSS `order` under this environment (`base -> @media -> @container -> state`).
    #[inline]
    pub fn effective_order(&self, store: &NodeStore, id: NodeId) -> i32 {
        self.cascade().order_of(store, id)
    }

    /// Dead or effectively `display: none`.
    #[inline]
    pub fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        self.cascade().is_display_none(store, id)
    }

    /// Non-root, live and effectively `display: contents`.
    #[inline]
    pub fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        self.cascade().is_display_contents(store, id)
    }

    /// Effective own `Direction` of `id` through `base -> @media -> @container -> state`.
    #[inline]
    pub fn own_direction(&self, store: &NodeStore, id: NodeId) -> Direction {
        self.cascade().own_direction(store, id)
    }

    /// Active viewport height in logical pixels (`0.0` when no `MediaEnv` is bound).
    #[inline]
    pub fn viewport_height_px(&self) -> f32 {
        self.media.map_or(0.0, MediaEnv::viewport_height_px)
    }

    /// Effective dynamic viewport height (`100dvh`), falling back to viewport height.
    #[inline]
    pub fn dvh_px(&self) -> f32 {
        self.media.map_or(0.0, MediaEnv::resolved_dvh_px)
    }

    /// Effective small viewport height (`100svh`), falling back to viewport height.
    #[inline]
    pub fn svh_px(&self) -> f32 {
        self.media.map_or(0.0, MediaEnv::resolved_svh_px)
    }

    /// Effective large viewport height (`100lvh`), falling back to viewport height.
    #[inline]
    pub fn lvh_px(&self) -> f32 {
        self.media.map_or(0.0, MediaEnv::resolved_lvh_px)
    }
}

impl ResponsivePatches for DisplayEnv<'_> {
    #[inline]
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        let scope = self
            .container_scopes
            .map_or(ContainerScope::default(), |scopes| {
                committed_container_scope(scopes, id)
            });
        visit_node_style_rules(
            store,
            id,
            self.media,
            scope,
            self.container_records,
            interaction,
            RuleSummaryMask::NONE,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.media
            .is_some_and(|media| is_node_show_on_hidden(store, id, media))
    }
}

impl SemanticStyleOracle for DisplayEnv<'_> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        DisplayEnv::is_display_none(self, store, id)
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        DisplayEnv::is_display_contents(self, store, id)
    }
}

/// Live responsive cascade environment built from a [`MediaEnv`] and a per-node measured-size
/// lookup, evaluating `@media`, anonymous `@container`, named `@container <name>`, and
/// state/structural `StyleRules` through [`StyleCascade`] with zero heap allocations.
pub struct MeasuredResponsiveEnv<'a, F: Fn(NodeId) -> Option<(f32, f32)>> {
    /// Active viewport & preference media environment.
    pub media: Option<&'a MediaEnv>,
    /// Measured `(width, height)` in logical points for any ancestor query container.
    pub measure: F,
}

impl<F: Fn(NodeId) -> Option<(f32, f32)>> MeasuredResponsiveEnv<'_, F> {
    fn container_scope_for(&self, store: &NodeStore, id: NodeId, interaction: Option<&InteractionTracker>) -> ContainerScope {
        let mut env = ContainerEnv::NONE;
        let mut cur = store.parent(id).filter(|&p| p != id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(anc) = cur else { break; };
            let ct = store.try_row::<Layout>(anc).map_or(ContainerType::Normal, |l| l.container_type());
            if ct != ContainerType::Normal
                && let Some((bw, bh)) = (self.measure)(anc)
                && bw.is_finite() && bh.is_finite()
            {
                let (cw, ch) = container_content_box(store, anc, bw, bh, self.media, interaction);
                if env.inline_pt.is_none() { env.inline_pt = Some(cw); }
                if ct == ContainerType::Size && env.size_pt.is_none() {
                    env.size_pt = Some((cw, ch));
                }
                if env.inline_pt.is_some() && env.size_pt.is_some() { break; }
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
        ContainerScope { env, ..ContainerScope::default() }
    }
}

impl<F: Fn(NodeId) -> Option<(f32, f32)>> ResponsivePatches for MeasuredResponsiveEnv<'_, F> {
    #[inline]
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        let scope = self.container_scope_for(store, id, interaction);
        visit_node_style_rules_measured(
            store,
            id,
            self.media,
            scope,
            &self.measure,
            interaction,
            RuleSummaryMask::NONE,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.media.is_some_and(|media| is_node_show_on_hidden(store, id, media))
    }
}
