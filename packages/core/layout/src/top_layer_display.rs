//! [`DisplayEnv`]: the effective `display` a layout engine resolves for one node, so
//! [`crate::TopLayerIndex`] decides hoisting with exactly the inputs layout, paint, hit-testing
//! and accessibility see (`@media`, `@container`, `show_on`, `StateRules`).

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore};
use nve_tables::container::ContainerEnv;
use nve_tables::interaction::visit_state_rules_in_cascade;
use nve_tables::media::MediaEnv;
use nve_tables::tables::{
    Display, Interaction, Layout, Responsive, StateRules, is_closed_overlay, is_hidden_text_input,
};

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
    /// Effective `display` of `id`. Precedence (Web parity): hidden input / closed overlay and a
    /// failing `show_on` force `none`; otherwise base row, then `@media` / `@container`
    /// patches, then active `StateRules` patches.
    pub fn display(&self, store: &NodeStore, id: NodeId) -> Display {
        if is_hidden_text_input(store, id) || is_closed_overlay(store, id) {
            return Display::None;
        }
        let mut display = store
            .try_row::<Layout>(id)
            .map_or(Display::Flex, |l| l.display());
        if let Some(media) = self.media
            && store.has::<Responsive>(id)
        {
            if is_node_show_on_hidden(store, id, media) {
                return Display::None;
            }
            let cenv = self
                .container_env_of
                .map_or(ContainerEnv::NONE, |env_of| env_of(id));
            visit_node_responsive_patches(store, id, media, cenv, |pv| {
                if let Some(d) = pv.get_prop(Layout::DISPLAY) {
                    display = d;
                }
            });
        }
        if let Some(interaction) = self.interaction {
            let state = interaction.state(id);
            if !state.is_empty()
                && let Some(row) = store.try_row::<Interaction>(id)
                && !row.state_rules().is_none()
                && let Some(rules) = store.resource::<StateRules>(row.state_rules())
            {
                visit_state_rules_in_cascade(rules, state, |pv| {
                    if let Some(d) = pv.get_prop(Layout::DISPLAY) {
                        display = d;
                    }
                });
            }
        }
        display
    }
}
