//! Web leaf of the island module: [`IslandWebSystem`] renders an [`Island`] node as a host `<div>`
//! wrapping the island's own mount root (`<div data-nv-root id=instance data-nv-scope=instance>`)
//! and, in the browser, loads the island's ES module per [`nativeview_island::IslandTrigger`] and drives
//! its lifecycle (mount, suspend/resume, reset in place on a generation bump, unmount on removal).
//!
//! The host renderer never pairs, reconciles or removes anything below the node
//! ([`WebTableSystem::owns_children`]); the island module hydrates its server-rendered Frame-0
//! inside the mount root and coordinates with the host through the document host
//! (`nativeview_backend_web::document_host`): shared cascade, child-first keys, channels.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem};
use nativeview_island::Island;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

#[cfg(target_arch = "wasm32")]
mod controller;
#[cfg(target_arch = "wasm32")]
mod loader;
#[cfg(target_arch = "wasm32")]
mod progressive;
#[cfg(target_arch = "wasm32")]
pub use controller::{ClearIslandStorageFn, IslandController, IslandMountHandle, MountIslandFn};
#[cfg(target_arch = "wasm32")]
pub use progressive::ProgressiveIslandHost;

#[cfg(target_arch = "wasm32")]
static NEXT_OWNER_ID: AtomicU32 = AtomicU32::new(1);

/// Server-side Frame-0 renderer: `(app, instance) -> HTML` placed inside the mount root (the
/// island's SSR markup, its `<style data-nv-ssr>` and replay script). Only native SSG/SSR hosts
/// link one; the browser keeps whatever the server rendered.
pub type IslandFrame0 = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;

/// `WebTableSystem` plugin for [`Island`] (`nv.island`).
///
/// Browser instance state lives solely in `document.__nvHost.islands` (keyed by `instance` and
/// tagged with this host's `owner_id` so `reset()` only tears down this host's islands).
#[derive(Clone)]
pub struct IslandWebSystem {
    frame0: Option<IslandFrame0>,
    #[cfg(target_arch = "wasm32")]
    owner_id: u32,
}

impl Default for IslandWebSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandWebSystem {
    pub fn new() -> Self {
        Self {
            frame0: None,
            #[cfg(target_arch = "wasm32")]
            owner_id: NEXT_OWNER_ID.fetch_add(1, Ordering::Relaxed),
        }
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

    fn capabilities(&self) -> WebTableCaps {
        let base = WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER;
        #[cfg(target_arch = "wasm32")]
        {
            base | WebTableCaps::REMOVE_NODE
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            base
        }
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.has::<Island>(node).then_some("div")
    }

    fn owns_children(&self) -> bool {
        true
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Island>(node) else {
            return;
        };
        write_attr("data-nv-island-host", row.app(), out);
        write_attr("data-nv-trigger", row.trigger().as_str(), out);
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
        loader::sync(
            self.owner_id,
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
    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        if let Some(el) = ctx.live_element {
            loader::unmount_el(el);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn reset(&self) {
        loader::reset_owner(self.owner_id);
    }
}

/// Opens the island's mount root: `<div data-nv-root id=… data-nv-scope=… data-nv-app=…>`
/// (no `data-nv-id`, so the host's hydration never adopts it).
pub fn write_mount_root(app: &str, instance: &str, out: &mut String) {
    out.push_str("<div data-nv-root");
    write_attr("id", instance, out);
    write_attr(nativeview_backend_web::document_host::MOUNT_ROOT_SCOPE_ATTR, instance, out);
    write_attr("data-nv-app", app, out);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_island::{IslandProps, IslandTrigger};
    use nativeview_store::ChangeSet;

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
            Some(format!("<p data-nv-id=\"1\">{app}@{instance}</p>"))
        }));
        register_island_systems(web.renderer_mut().registry_mut(), system);
        let html = web.render_ssr(&store).html;
        assert!(
            html.contains("data-nv-island-host=\"kitchen-sink\" data-nv-trigger=\"visible\""),
            "{html}"
        );
        assert!(
            html.contains(
                "<div data-nv-root id=\"island-&quot;ks\" data-nv-scope=\"island-&quot;ks\" data-nv-app=\"kitchen-sink\"><p data-nv-id=\"1\">kitchen-sink@island-\"ks</p></div>"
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
