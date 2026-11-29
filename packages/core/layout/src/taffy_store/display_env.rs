//! `with_display_env!`: this engine's [`crate::DisplayEnv`] (committed `@media` / `@container`
//! environment plus live `StateRules` pseudo-state) for [`crate::TopLayerIndex`] calls. A macro
//! so the borrow checker sees disjoint field borrows next to `&mut self.top_layer`.

macro_rules! with_display_env {
    ($layout:expr, $interaction:expr, |$env:ident| $body:expr) => {{
        let cenvs = &$layout.resolved_container_env;
        let lookup = |n: nve_store::NodeId| {
            crate::taffy_store::container_scope::committed_container_env(cenvs, n)
        };
        let $env = crate::DisplayEnv {
            media: ($layout.responsive_node_count > 0).then_some(&$layout.media_env),
            container_env_of: ($layout.container_node_count > 0)
                .then_some(&lookup as &dyn Fn(nve_store::NodeId) -> _),
            interaction: $interaction,
        };
        $body
    }};
}
