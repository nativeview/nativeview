//! `WebTableSystem` plugin for [`StreamBoundary`] (`nve.stream_boundary`).
//!
//! Owns both live DOM attributes (`data-nve-stream-slot`, `data-nve-suspense`,
//! `data-nve-slot-role`) and SSR attributes / Declarative Shadow DOM streaming slot metadata via
//! [`WebTableCaps::SSR_ATTRS`] and [`WebTableCaps::SSR_SLOT`].

use nve_backend_web::html::write_attr as push_attr;
use nve_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_web_html::{
    StreamBoundary, NVE_STREAM_SLOT_ATTR, NVE_STREAM_SLOT_ROLE_ATTR, NVE_SUSPENSE_ATTR,
};

/// `WebTableSystem` plugin for [`StreamBoundary`] (`nve.stream_boundary`).
#[derive(Debug, Default, Clone, Copy)]
pub struct StreamBoundaryWebSystem;

impl WebTableSystem for StreamBoundaryWebSystem {
    fn slot(&self) -> TableSlot {
        StreamBoundary::slot()
    }

    fn priority(&self) -> u8 {
        35
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_SLOT
    }

    fn ssr_stream_slot<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store
            .try_row::<StreamBoundary>(node)
            .map(|b| b.stream_slot())
            .filter(|s| !s.is_empty())
    }

    fn is_ssr_stream_wrapper(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<StreamBoundary>(node)
            .is_some_and(|b| !b.suspense().is_empty())
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(boundary) = store.try_row::<StreamBoundary>(node) else {
            return;
        };
        for (name, val) in [
            (NVE_STREAM_SLOT_ATTR, boundary.stream_slot()),
            (NVE_SUSPENSE_ATTR, boundary.suspense()),
        ] {
            if !val.is_empty() {
                push_attr(name, val, out);
            }
        }
        if let Some(role) = boundary.slot_role() {
            push_attr(NVE_STREAM_SLOT_ROLE_ATTR, role.as_attr(), out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(boundary) = store.try_row::<StreamBoundary>(node) else {
            return;
        };
        for (name, val) in [
            (NVE_STREAM_SLOT_ATTR, boundary.stream_slot()),
            (NVE_SUSPENSE_ATTR, boundary.suspense()),
            (
                NVE_STREAM_SLOT_ROLE_ATTR,
                boundary.slot_role().map_or("", |r| r.as_attr()),
            ),
        ] {
            if !val.is_empty() {
                ctx.set_attr(node, name, val);
            } else {
                ctx.remove_attr(node, name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebStoreRenderer;
    use nve_engine::StoreBackend;
    use nve_store::ChangeSet;
    use nve_web_html::StreamSlotRole;

    #[test]
    fn stream_boundary_web_system_live_commit_clear_detach_and_ssr_hooks() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<StreamBoundary>(n)
                .stream_slot("feed")
                .suspense("susp-feed")
                .slot_role(Some(StreamSlotRole::Output));
            tx.commit_into(&mut changes);
            n
        };

        // Direct SSR trait hooks.
        assert_eq!(StreamBoundaryWebSystem.ssr_stream_slot(&store, node), Some("feed"));
        assert!(StreamBoundaryWebSystem.is_ssr_stream_wrapper(&store, node));
        let mut ssr_attrs = String::new();
        StreamBoundaryWebSystem.write_ssr_attrs(&store, node, None, &mut ssr_attrs);
        assert!(ssr_attrs.contains(r#"data-nve-stream-slot="feed""#), "{ssr_attrs}");
        assert!(ssr_attrs.contains(r#"data-nve-suspense="susp-feed""#), "{ssr_attrs}");
        assert!(ssr_attrs.contains(r#"data-nve-slot-role="output""#), "{ssr_attrs}");

        // Live `commit_node` sets all three attributes.
        let mut renderer = WebStoreRenderer::new().with_table_system(StreamBoundaryWebSystem);
        renderer.commit(&store, &changes).expect("initial commit");
        let attrs = renderer.plugin_attrs(node);
        assert!(attrs.iter().any(|(k, v)| k == NVE_STREAM_SLOT_ATTR && v == "feed"));
        assert!(attrs.iter().any(|(k, v)| k == NVE_SUSPENSE_ATTR && v == "susp-feed"));
        assert!(attrs.iter().any(|(k, v)| k == NVE_STREAM_SLOT_ROLE_ATTR && v == "output"));

        // Clearing fields to empty / `None` removes those attributes on live commit & SSR.
        {
            let mut tx = store.tx();
            tx.edit::<StreamBoundary>(node)
                .stream_slot("")
                .suspense("")
                .slot_role(Some(StreamSlotRole::Input));
            tx.commit_into(&mut changes);
        }
        renderer.commit(&store, &changes).expect("clear commit");
        assert_eq!(StreamBoundaryWebSystem.ssr_stream_slot(&store, node), None);
        assert!(!StreamBoundaryWebSystem.is_ssr_stream_wrapper(&store, node));
        ssr_attrs.clear();
        StreamBoundaryWebSystem.write_ssr_attrs(&store, node, None, &mut ssr_attrs);
        assert!(!ssr_attrs.contains(NVE_STREAM_SLOT_ATTR), "{ssr_attrs}");
        assert!(!ssr_attrs.contains(NVE_SUSPENSE_ATTR), "{ssr_attrs}");
        assert!(ssr_attrs.contains(r#"data-nve-slot-role="input""#), "{ssr_attrs}");

        let attrs = renderer.plugin_attrs(node);
        assert!(!attrs.iter().any(|(k, _)| k == NVE_STREAM_SLOT_ATTR));
        assert!(!attrs.iter().any(|(k, _)| k == NVE_SUSPENSE_ATTR));
        assert!(attrs.iter().any(|(k, v)| k == NVE_STREAM_SLOT_ROLE_ATTR && v == "input"));

        // `tx.detach::<StreamBoundary>(node)` cleans up all remaining attributes cleanly.
        {
            let mut tx = store.tx();
            tx.detach::<StreamBoundary>(node);
            tx.commit_into(&mut changes);
        }
        renderer.commit(&store, &changes).expect("detach commit");
        assert!(renderer.plugin_attrs(node).is_empty());
        assert_eq!(StreamBoundaryWebSystem.ssr_stream_slot(&store, node), None);
        assert!(!StreamBoundaryWebSystem.is_ssr_stream_wrapper(&store, node));
        ssr_attrs.clear();
        StreamBoundaryWebSystem.write_ssr_attrs(&store, node, None, &mut ssr_attrs);
        assert!(ssr_attrs.is_empty());
    }
}
