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
