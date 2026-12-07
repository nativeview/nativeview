//! `display_env!`: this engine's committed [`crate::DisplayEnv`] (`@media` env, committed
//! `@container` envs, live pseudo-state). A macro so the borrow checker sees disjoint field
//! borrows next to `&mut self.top_layer` / `&mut self.box_children`.

macro_rules! display_env {
    ($layout:expr, $interaction:expr) => {
        crate::DisplayEnv {
            media: ($layout.responsive_node_count > 0).then_some(&$layout.media_env),
            container_scopes: ($layout.container_node_count > 0 || $layout.has_anchor_fallbacks)
                .then_some(&$layout.resolved_container_scope),
            container_records: ($layout.container_node_count > 0)
                .then_some(&$layout.container_records),
            interaction: $interaction,
        }
    };
}
