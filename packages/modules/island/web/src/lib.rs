//! Web leaf of the island module: [`IslandWebSystem`] renders an [`Island`] node as a host `<div>`
//! wrapping the island's own mount root (`<div data-nve-root id=instance>`) and, in the browser,
//! loads the island's ES module per [`nve_island::IslandTrigger`] and drives its lifecycle
//! (mount, suspend/resume, reset in place on a generation bump, unmount on removal).
//!
//! The host renderer never pairs, reconciles or removes anything below the node
//! ([`WebTableSystem::owns_children`]); the island module hydrates its server-rendered Frame-0
//! inside the mount root and coordinates with the host through the document host
//! (`nve_backend_web::document_host`): shared cascade, child-first keys, channels.

use std::sync::Arc;

use nve_backend_web::html::write_attr;
use nve_backend_web::{WebSystemCommitCtx, WebTableRegistry, WebTableSystem};
use nve_island::Island;
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};

#[cfg(target_arch = "wasm32")]
mod loader;

/// Server-side Frame-0 renderer: `(app, instance) -> HTML` placed inside the mount root (the
/// island's SSR markup, its `<style data-nve-ssr>` and replay script). Only native SSG/SSR hosts
/// link one; the browser keeps whatever the server rendered.
pub type IslandFrame0 = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;

/// `WebTableSystem` plugin for [`Island`] (`nve.island`).
#[derive(Default, Clone)]
pub struct IslandWebSystem {
    frame0: Option<IslandFrame0>,
    #[cfg(target_arch = "wasm32")]
    mounted: Arc<std::sync::Mutex<std::collections::HashMap<NodeId, String>>>,
}

impl IslandWebSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// Renders each island's Frame-0 into SSR output through `frame0`.
    pub fn with_frame0(mut self, frame0: IslandFrame0) -> Self {
        self.frame0 = Some(frame0);
        self
    }
}

/// Registers the island plugin onto `registry`.
pub fn register_island_systems(registry: &mut WebTableRegistry, system: IslandWebSystem) {
    registry.register(system);
}

impl WebTableSystem for IslandWebSystem {
    fn slot(&self) -> TableSlot {
        Island::slot()
    }

    fn priority(&self) -> u8 {
        110
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.has::<Island>(node).then_some("div")
    }

    fn owns_children(&self) -> bool {
        true
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Island>(node) else {
            return;
        };
        write_attr("data-nve-island", row.app(), out);
        write_attr("data-nve-trigger", row.trigger().as_str(), out);
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        let Some(row) = store.try_row::<Island>(node) else {
            return false;
        };
        write_mount_root(row.app(), row.instance(), out);
        if let Some(html) = self.frame0.as_ref().and_then(|f| f(row.app(), row.instance())) {
            out.push_str(&html);
        }
        out.push_str("</div>");
        true
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        _store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        ctx.request_connected_sync(node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<Island>(node) else {
            return;
        };
        if let Ok(mut mounted) = self.mounted.lock() {
            match mounted.get(&node) {
                Some(id) if id == row.instance() => {}
                previous => {
                    if let Some(old) = previous {
                        loader::unmount(old);
                    }
                    mounted.insert(node, row.instance().to_owned());
                }
            }
        }
        loader::sync(
            el,
            row.app(),
            row.src(),
            row.instance(),
            row.config(),
            row.trigger() as u8,
            row.generation(),
            row.suspended(),
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        if let Some(id) = self.mounted.lock().ok().and_then(|mut m| m.remove(&node)) {
            loader::unmount(&id);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn reset(&self) {
        if let Ok(mut mounted) = self.mounted.lock() {
            for (_, id) in mounted.drain() {
                loader::unmount(&id);
            }
        }
    }
}

/// Opens the island's mount root: `<div data-nve-root id=… data-nve-app=…>` (no `data-nve-id`,
/// so the host's hydration never adopts it).
pub fn write_mount_root(app: &str, instance: &str, out: &mut String) {
    out.push_str("<div data-nve-root");
    write_attr("id", instance, out);
    write_attr("data-nve-app", app, out);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebBackend;
    use nve_island::{IslandProps, IslandTrigger};
    use nve_store::ChangeSet;

    fn island_store(props: &IslandProps) -> NodeStore {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.append_child(NodeId::ROOT, node);
        props.write_to(&mut tx, node);
        tx.commit_into(&mut ChangeSet::default());
        store
    }

    #[test]
    fn ssr_wraps_frame0_in_an_unadopted_mount_root_and_escapes_attributes() {
        let props = IslandProps {
            app: "kitchen-sink".into(),
            src: "/x.js".into(),
            instance: "island-\"ks".into(),
            trigger: IslandTrigger::Visible,
            ..Default::default()
        };
        let store = island_store(&props);
        let mut web = WebBackend::new();
        let system = IslandWebSystem::new().with_frame0(Arc::new(|app, instance| {
            Some(format!("<p data-nve-id=\"1\">{app}@{instance}</p>"))
        }));
        register_island_systems(web.renderer_mut().registry_mut(), system);
        let html = web.render_ssr(&store).html;
        assert!(
            html.contains("data-nve-island=\"kitchen-sink\" data-nve-trigger=\"visible\""),
            "{html}"
        );
        assert!(
            html.contains(
                "<div data-nve-root id=\"island-&quot;ks\" data-nve-app=\"kitchen-sink\"><p data-nve-id=\"1\">kitchen-sink@island-\"ks</p></div>"
            ),
            "{html}"
        );
    }

    #[test]
    fn owning_children_keeps_the_mount_root_out_of_hydration_pairing() {
        let props = IslandProps {
            app: "studio".into(),
            instance: "island-studio".into(),
            ..Default::default()
        };
        let store = island_store(&props);
        let mut registry = WebTableRegistry::new();
        register_island_systems(&mut registry, IslandWebSystem::new());
        let node = store.children(NodeId::ROOT)[0];
        assert!(registry.owns_children(&store, node));
        assert!(!registry.owns_children(&store, NodeId::ROOT));
        assert_eq!(registry.resolve_tag(&store, node).0, "div");
    }
}
