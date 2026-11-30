//! Island capability module (`packages/modules/island`): one table, [`Island`] (`nve.island`),
//! describing an independently built, lazily loaded app mounted into a host surface's node.
//!
//! An island is any ES module that exports a default `init()` (wasm-bindgen style) and
//! `mount_island(mountId, config)` returning a controller with `suspend()`, `resume()`,
//! `reset()` and `unmount()`: NVE web-shell bundles and foreign-framework (`FrameworkKind`)
//! bundles alike. The host never links the island's code; it only knows the module URL.
//! Coordination (stylesheets, keys, focus, theme channel) runs through the per-document host of
//! `nve-backend-web` (`document_host`).

use nve_store::{NveTable, Str, Transaction, NodeId, WordEnum};

/// When the host loads and mounts the island module (Astro-style client directives).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum IslandTrigger {
    /// As soon as the host commits the node.
    #[default]
    Load = 0,
    /// When the mount root first intersects the viewport.
    Visible = 1,
    /// When the browser is idle (`requestIdleCallback`, `setTimeout` fallback).
    Idle = 2,
    /// On the first pointer, focus or key interaction inside the mount root (the server-rendered
    /// Frame-0 stays inert until then; pre-hydration clicks replay after mount).
    Interaction = 3,
}

impl IslandTrigger {
    /// Stable attribute value (`data-nve-trigger`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Visible => "visible",
            Self::Idle => "idle",
            Self::Interaction => "interaction",
        }
    }
}

/// An island mounted into this node (`nve.island`). The node must have no store children: the
/// island module owns everything below its mount root.
#[derive(NveTable)]
#[nve_table(name = "nve.island", storage = "sparse", flags = "publish")]
pub struct Island {
    /// App slug (persistence namespace, `data-nve-app`).
    #[effect(realize)]
    pub app: Str,
    /// URL of the island's ES module (baked at build time; no runtime manifest).
    #[effect(realize)]
    pub src: Str,
    /// Mount root element id, unique per document; also the persistence instance.
    #[effect(realize)]
    pub instance: Str,
    /// Opaque app configuration handed to `mount_island` (e.g. `sync=wss://…&room=…`).
    #[effect(realize)]
    pub config: Str,
    #[effect(realize)]
    pub trigger: IslandTrigger,
    /// Bumping it resets the island in place: unmount, clear its persisted state, mount fresh.
    #[effect(realize)]
    pub generation: u32,
    /// Suspended islands stop rendering, timers and sync (`LifecycleState::Paused`).
    #[effect(realize)]
    pub suspended: bool,
}

/// Island attachment, written with [`IslandProps::write_to`] (e.g. from an `nve_table` writer).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IslandProps {
    pub app: String,
    pub src: String,
    pub instance: String,
    pub config: String,
    pub trigger: IslandTrigger,
    pub generation: u32,
    pub suspended: bool,
}

impl IslandProps {
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.edit::<Island>(node)
            .app(&self.app)
            .src(&self.src)
            .instance(&self.instance)
            .config(&self.config)
            .trigger(self.trigger)
            .generation(self.generation)
            .suspended(self.suspended);
    }

    pub fn clear_from(tx: &mut Transaction<'_>, node: NodeId) {
        tx.detach::<Island>(node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::{ChangeSet, NodeStore};

    #[test]
    fn props_round_trip_through_the_table() {
        let mut store = NodeStore::new();
        let props = IslandProps {
            app: "kitchen-sink".into(),
            src: "/examples/_islands/kitchen-sink/abc/nve_web_shell.js".into(),
            instance: "island-kitchen-sink".into(),
            config: "sync=wss://example.test".into(),
            trigger: IslandTrigger::Visible,
            generation: 3,
            suspended: true,
        };
        let node = {
            let mut tx = store.tx();
            let node = tx.create();
            tx.append_child(NodeId::ROOT, node);
            props.write_to(&mut tx, node);
            tx.commit_into(&mut ChangeSet::default());
            node
        };
        let row = store.try_row::<Island>(node).expect("row");
        assert_eq!(row.app(), "kitchen-sink");
        assert_eq!(row.src(), props.src);
        assert_eq!(row.instance(), "island-kitchen-sink");
        assert_eq!(row.config(), "sync=wss://example.test");
        assert_eq!(row.trigger(), IslandTrigger::Visible);
        assert_eq!(row.generation(), 3);
        assert!(row.suspended());
        assert_eq!(IslandTrigger::Interaction.as_str(), "interaction");
    }
}
