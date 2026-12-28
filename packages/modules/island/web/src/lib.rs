//! Web leaf of the island module. Both island kinds carry the shared [`attr`] vocabulary and are
//! activated by one browser controller (`loader`):
//!
//! - [`IslandWebSystem`] renders an [`Island`] node as a host `<div>` wrapping the island's own
//!   mount root (`<div data-nv-root id=instance data-nv-scope=instance>`) and, in the browser,
//!   loads the island's ES module per [`nativeview_island::IslandTrigger`] and drives its
//!   lifecycle (mount, suspend/resume, reset in place on a generation bump, unmount on removal).
//! - [`IslandRegionWebSystem`] marks an [`nativeview_island::IslandRegion`] node and activates it
//!   when its trigger fires.
//!
//! The host renderer never pairs, reconciles or removes anything below the node
//! ([`WebTableSystem::owns_children`]); the island module hydrates its server-rendered Frame-0
//! inside the mount root and coordinates with the host through the document host
//! (`nativeview_backend_web::document_host`): shared cascade, child-first keys, channels.


#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem};
use nativeview_island::{attr, Island, IslandTrigger};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

#[cfg(target_arch = "wasm32")]
mod controller;
#[cfg(target_arch = "wasm32")]
mod loader;
mod region;
mod standalone;
#[cfg(target_arch = "wasm32")]
pub use controller::{ClearIslandStorageFn, IslandController, IslandMountHandle, MountIslandFn};
pub use region::IslandRegionWebSystem;
pub use standalone::standalone_island_boot_script;

#[cfg(target_arch = "wasm32")]
static NEXT_OWNER_ID: AtomicU32 = AtomicU32::new(1);

/// A fresh browser owner id: `reset()` only tears down the islands its system synced.
#[cfg(target_arch = "wasm32")]
fn next_owner_id() -> u32 {
    NEXT_OWNER_ID.fetch_add(1, Ordering::Relaxed)
}

/// Writes the shared island attributes ([`attr::ISLAND`], [`attr::HYDRATE`]) of one island.
fn write_island_attrs(id: &str, trigger: IslandTrigger, out: &mut String) {
    write_attr(attr::ISLAND, id, out);
    write_attr(attr::HYDRATE, trigger.as_str(), out);
}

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
            owner_id: next_owner_id(),
        }
    }

    /// Renders each island's Frame-0 into SSR output through `frame0`.
    pub fn with_frame0(mut self, frame0: IslandFrame0) -> Self {
        self.frame0 = Some(frame0);
        self
    }
}

/// Registers both island plugins onto `registry`.
pub fn register_island_systems(registry: &mut WebTableRegistry, system: IslandWebSystem) {
    registry.register(system).register(IslandRegionWebSystem::new());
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
        write_island_attrs(row.instance(), row.trigger(), out);
        write_attr(attr::APP, row.app(), out);
        if !row.src().is_empty() {
            write_attr(attr::SRC, row.src(), out);
        }
        if !row.config().is_empty() {
            write_attr(attr::CONFIG, row.config(), out);
        }
        if row.suspended() {
            write_attr(attr::SUSPENDED, "true", out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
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
        loader::sync_island(
            self.owner_id,
            el,
            loader::IslandSync {
                app: row.app(),
                src: row.src(),
                instance: row.instance(),
                config: row.config(),
                trigger: row.trigger(),
                generation: row.generation(),
                suspended: row.suspended(),
            },
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        if let Some(el) = ctx.live_element {
            loader::unmount_island(el);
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
    write_attr(attr::APP, app, out);
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_island::{IslandRegionValue, IslandTrigger, IslandValue};
    use nativeview_store::ChangeSet;

    const TRIGGERS: [IslandTrigger; 5] = [
        IslandTrigger::Load,
        IslandTrigger::Visible,
        IslandTrigger::Idle,
        IslandTrigger::Interaction,
        IslandTrigger::Adaptive,
    ];

    fn island_store(props: &IslandValue) -> NodeStore {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.append_child(NodeId::ROOT, node);
        props.write(&mut tx, node);
        tx.commit_into(&mut ChangeSet::default());
        store
    }

    fn render(store: &NodeStore) -> String {
        let mut web = WebBackend::new();
        register_island_systems(web.renderer_mut().registry_mut(), IslandWebSystem::new());
        web.render_ssr(store).html
    }

    /// The `(id, trigger)` of every element carrying [`attr::ISLAND`], parsed back from SSR HTML
    /// with the same constants and [`IslandTrigger::parse`] the browser side relies on.
    fn parse_islands(html: &str) -> Vec<(String, IslandTrigger)> {
        let value = |tag: &str, name: &str| {
            let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
            Some(tag[start..].split('"').next()?.to_owned())
        };
        html.split('<')
            .filter_map(|tag| {
                let tag = tag.split('>').next()?;
                let id = value(tag, attr::ISLAND)?;
                let trigger = IslandTrigger::parse(&value(tag, attr::HYDRATE)?)?;
                Some((id, trigger))
            })
            .collect()
    }

    #[test]
    fn both_island_kinds_render_one_vocabulary_that_round_trips_every_trigger() {
        for trigger in TRIGGERS {
            let island = island_store(&IslandValue {
                app: "studio".into(),
                instance: "island-studio".into(),
                trigger,
                ..Default::default()
            });
            assert_eq!(
                parse_islands(&render(&island)),
                [("island-studio".to_owned(), trigger)]
            );

            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let region = tx.create();
            tx.append_child(NodeId::ROOT, region);
            IslandRegionValue { id: "demo".into(), trigger }.write(&mut tx, region);
            let child = tx.create();
            tx.append_child(region, child);
            tx.commit_into(&mut ChangeSet::default());
            let html = render(&store);
            assert_eq!(parse_islands(&html), [("demo".to_owned(), trigger)], "{html}");
            assert!(
                html.contains(&format!("data-nv-id=\"{}\"", child.raw())),
                "a region's subtree stays the host's: {html}"
            );
            let mut registry = WebTableRegistry::new();
            register_island_systems(&mut registry, IslandWebSystem::new());
            assert!(!registry.owns_children(&store, region));
        }
    }

    #[test]
    fn no_retired_island_attribute_is_rendered() {
        let island = island_store(&IslandValue {
            app: "studio".into(),
            instance: "island-studio".into(),
            ..Default::default()
        });
        let html = render(&island);
        for retired in ["data-nv-island-host", "data-nv-trigger", attr::HYDRATED] {
            assert!(!html.contains(retired), "{retired}: {html}");
        }
    }

    #[test]
    fn ssr_wraps_frame0_in_an_unadopted_mount_root_and_escapes_attributes() {
        let props = IslandValue {
            app: "kitchen-\"sink".into(),
            src: "/x.js?a=1&b=\"2\"".into(),
            instance: "island-\"ks".into(),
            config: "theme=dark&demo=a&b=\"c\"".into(),
            trigger: IslandTrigger::Visible,
            suspended: true,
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
            html.contains(
                "data-nv-island=\"island-&quot;ks\" data-nv-hydrate=\"visible\" data-nv-app=\"kitchen-&quot;sink\" data-nv-src=\"/x.js?a=1&amp;b=&quot;2&quot;\" data-nv-config=\"theme=dark&amp;demo=a&amp;b=&quot;c&quot;\" data-nv-suspended=\"true\""
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "<div data-nv-root id=\"island-&quot;ks\" data-nv-scope=\"island-&quot;ks\" data-nv-app=\"kitchen-&quot;sink\"><p data-nv-id=\"1\">kitchen-\"sink@island-\"ks</p></div>"
            ),
            "{html}"
        );
    }

    #[test]
    fn ssr_omits_optional_config_src_and_suspended_when_empty_or_false() {
        let props = IslandValue {
            app: "studio".into(),
            src: String::new(),
            instance: "island-studio".into(),
            config: String::new(),
            trigger: IslandTrigger::Load,
            suspended: false,
            ..Default::default()
        };
        let html = render(&island_store(&props));
        assert!(html.contains("data-nv-app=\"studio\""), "{html}");
        assert!(!html.contains(attr::SRC), "{html}");
        assert!(!html.contains(attr::CONFIG), "{html}");
        assert!(!html.contains(attr::SUSPENDED), "{html}");
    }

    #[test]
    fn standalone_boot_script_uses_shared_vocabulary_and_registry() {
        let script = standalone_island_boot_script();
        assert!(script.starts_with("<script type=\"module\" data-nv-island-boot>"));
        assert!(script.ends_with("</script>"));
        assert_eq!(script.matches("</script>").count(), 1, "no premature script close");
        for token in [
            attr::ISLAND,
            attr::HYDRATE,
            attr::HYDRATED,
            attr::STATE,
            attr::HYDRATED_EVENT,
            attr::APP,
            attr::SRC,
            attr::CONFIG,
            attr::SUSPENDED,
            "document.__nvHost",
            "host().modules",
            "owner:0",
            "host().islandApi=api",
            "mount_island",
            "IntersectionObserver",
            "requestIdleCallback",
            "pointerdown",
            "adaptive",
            "deviceTier",
            "nvTier",
            "constrained",
            "typeof WebAssembly!==\"object\"",
            "data-nv-js-src",
            "mark(s,\"static\")",
        ] {
            assert!(script.contains(token), "standalone boot script missing {token}");
        }
    }

    #[test]
    fn loader_implements_parent_adoption_for_owner_zero_entries() {
        let loader_src = include_str!("loader.rs");
        assert!(
            loader_src.contains("s.owner === 0"),
            "loader.rs must check s.owner === 0 for standalone adoption"
        );
        assert!(
            loader_src.contains("s.owner = owner;") && loader_src.contains("s.el = el;"),
            "loader.rs must adopt standalone entry in place without remounting"
        );
        assert!(
            loader_src.contains("claimStandaloneRegion(el, id)")
                && loader_src.contains("claimStandaloneRegion(el, prevId)")
                && loader_src.contains("!isModuleIsland(el, s)")
                && loader_src.contains("fn remove_region(el: &web_sys::Element) {\n    vocabulary();"),
            "loader.rs must initialize vocabulary on remove, guard module islands, and claim standalone owner === 0 region watchers before stamping a new id"
        );
        assert!(
            loader_src.contains("trigger === 4")
                && loader_src.contains("deviceTier")
                && loader_src.contains("nvTier")
                && loader_src.contains("'constrained'"),
            "loader.rs must resolve IslandTrigger::Adaptive from deviceTier / nvTier"
        );
    }

    #[test]
    fn owning_children_keeps_the_mount_root_out_of_hydration_pairing() {
        let props = IslandValue {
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
