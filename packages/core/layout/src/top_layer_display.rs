//! [`DisplayEnv`]: the effective `display` a layout engine resolves for one node, so
//! [`crate::TopLayerIndex`] decides hoisting with exactly the inputs layout, paint, hit-testing
//! and accessibility see (`@media`, `@container`, `show_on`, `StateRules`).

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore, RowPatchView};
use nve_tables::container::ContainerEnv;
use nve_tables::media::{ConditionalTier, MediaEnv};
use nve_tables::tables::Display;

use crate::scene::{ResponsivePatches, StyleCascade};
use crate::taffy_store::responsive::{is_node_show_on_hidden, visit_node_responsive_patches};

/// Inputs beyond a node's own `Layout` row that decide its effective `display`. `Default`
/// resolves the static rows only (engines without responsive or interaction support).
#[derive(Clone, Copy, Default)]
pub struct DisplayEnv<'a> {
    /// `@media` / `show_on` environment; `None` ignores `Responsive` rows.
    pub media: Option<&'a MediaEnv>,
    /// Committed `@container` environment each node queries against (last layout pass).
    pub container_env_of: Option<&'a dyn Fn(NodeId) -> ContainerEnv>,
    /// Live pseudo-state for `StateRules` `display` patches.
    pub interaction: Option<&'a InteractionTracker>,
}

impl DisplayEnv<'_> {
    /// Effective `display` of `id`: the scene [`StyleCascade`]'s single definition (hidden input /
    /// closed overlay / failing `show_on` -> `none`; base row; `@media` / `@container` patches
    /// under the `contents` rule; active `StateRules` patches).
    pub fn display(&self, store: &NodeStore, id: NodeId) -> Display {
        StyleCascade {
            responsive: self,
            interaction: self.interaction,
        }
        .display(store, id)
    }
}

impl ResponsivePatches for DisplayEnv<'_> {
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        let Some(media) = self.media else { return };
        let cenv = self
            .container_env_of
            .map_or(ContainerEnv::NONE, |env_of| env_of(id));
        visit_node_responsive_patches(store, id, media, cenv, f);
    }

    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.media
            .is_some_and(|media| is_node_show_on_hidden(store, id, media))
    }
}
