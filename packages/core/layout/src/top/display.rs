//! [`DisplayEnv`]: the committed inputs of the shared [`StyleCascade`] that a layout engine
//! holds itself (its `@media` env, committed per-node `@container` envs, live pseudo-state), so
//! [`crate::TopLayerIndex`] decides hoisting with exactly what layout, paint, hit-testing, focus
//! and accessibility resolve. `Copy`, no closures, zero allocations.

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore, RowPatchView};
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{Direction, Display};

use crate::scene::{EffectiveBox, ResponsivePatches, StyleCascade};
use crate::responsive::scope::{
    ContainerRecord, ContainerScope, GenSlots, committed_container_scope,
};
use crate::responsive::{is_node_show_on_hidden, visit_node_style_rules};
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
    /// Live pseudo-state for `StateRules` patches.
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
