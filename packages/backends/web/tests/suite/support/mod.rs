//! Shared `NodeStore` frame builders and a 3P semantic-tag `WebTableSystem` for the streaming
//! SSR + hydration integration suites.

#![allow(dead_code)]

use nativeview_backend_web::html::write_attr as push_attr;
use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableSystem};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent, Typography, Visual};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, Str, TableSlot, Transaction};

/// 3P semantic tag override (supplies `<table>`/`<tr>`/`<select>`/... without module deps).
#[derive(NvTable)]
#[nv_table(name = "test.tag_override", storage = "sparse", flags = "publish")]
pub struct TagOverride {
    #[effect(realize)]
    tag: Str,
}

pub struct TagOverrideSystem;

impl WebTableSystem for TagOverrideSystem {
    fn slot(&self) -> TableSlot {
        TagOverride::slot()
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.try_row::<TagOverride>(node).map(|r| r.tag())
    }
}

/// 3P streaming boundary test table exercising `WebTableCaps::SSR_SLOT` without module deps.
#[derive(NvTable)]
#[nv_table(name = "test.stream_marker", storage = "sparse", flags = "publish")]
pub struct TestStreamMarker {
    #[effect(semantics)]
    stream_slot: Str,
    #[effect(semantics)]
    suspense: Str,
}

pub struct TestStreamMarkerSystem;

impl WebTableSystem for TestStreamMarkerSystem {
    fn slot(&self) -> TableSlot {
        TestStreamMarker::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_SLOT
    }

    fn ssr_stream_slot<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store
            .try_row::<TestStreamMarker>(node)
            .map(|r| r.stream_slot())
            .filter(|s| !s.is_empty())
    }

    fn is_ssr_stream_wrapper(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<TestStreamMarker>(node)
            .is_some_and(|r| !r.suspense().is_empty())
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<TestStreamMarker>(node) else {
            return;
        };
        if !row.stream_slot().is_empty() {
            push_attr("data-nv-stream-slot", row.stream_slot(), out);
        }
        if !row.suspense().is_empty() {
            push_attr("data-nv-suspense", row.suspense(), out);
        }
    }
}

pub fn web() -> WebBackend {
    let mut web = WebBackend::new();
    web.register_table_system(TagOverrideSystem);
    web.register_table_system(TestStreamMarkerSystem);
    web
}

/// Builds one frame into `store` and commits it into `web`.
pub fn commit(
    web: &mut WebBackend,
    store: &mut NodeStore,
    build: impl FnOnce(&mut Transaction<'_>),
) {
    let mut tx = store.tx();
    build(&mut tx);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    web.commit(store, &changes).expect("commit frame");
}

pub fn nid(id: u32) -> NodeId {
    NodeId::from_raw(id).expect("non-zero test NodeId")
}

pub fn node(tx: &mut Transaction<'_>, id: u32) -> NodeId {
    let n = nid(id);
    assert!(tx.create_at(n), "node {id} already live");
    n
}

pub fn text(tx: &mut Transaction<'_>, id: u32, s: &str) -> NodeId {
    let n = node(tx, id);
    tx.edit::<TextContent>(n).text(s);
    n
}

pub fn tagged(tx: &mut Transaction<'_>, id: u32, tag: &str) -> NodeId {
    let n = node(tx, id);
    tx.edit::<TagOverride>(n).tag(tag);
    n
}

pub fn suspense(tx: &mut Transaction<'_>, id: u32, slot: &str) -> NodeId {
    let n = node(tx, id);
    tx.edit::<TestStreamMarker>(n).suspense(slot);
    n
}

pub fn stream_slot(tx: &mut Transaction<'_>, id: u32, slot: &str) -> NodeId {
    let n = node(tx, id);
    tx.edit::<TestStreamMarker>(n).stream_slot(slot);
    n
}

pub fn shared_style(tx: &mut Transaction<'_>, n: NodeId) {
    tx.edit::<Visual>(n).background(Rgba::rgb(15, 23, 42));
    tx.edit::<Typography>(n).color(Rgba::WHITE);
}

pub fn delta_style(tx: &mut Transaction<'_>, n: NodeId) {
    tx.edit::<Visual>(n)
        .background(Rgba::rgb(22, 163, 74))
        .border_radius(10.0);
}

pub fn heading(tx: &mut Transaction<'_>, id: u32) -> NodeId {
    let n = text(tx, id, "Dashboard");
    tx.edit::<Accessibility>(n)
        .role(Some(AriaRole::Heading))
        .level(Some(1));
    shared_style(tx, n);
    n
}

/// `[heading, suspense(slot1) -> ..., suspense(slot2) -> ...]` dashboard with ids `base + {2..}`.
pub fn pending_slot(
    tx: &mut Transaction<'_>,
    sus: u32,
    slot_node: u32,
    fb: u32,
    slot: &str,
) -> NodeId {
    let s = suspense(tx, sus, slot);
    let p = stream_slot(tx, slot_node, slot);
    let f = text(tx, fb, &format!("Loading {slot}..."));
    tx.set_children(p, &[f]);
    tx.set_children(s, &[p]);
    s
}

#[cfg(not(target_arch = "wasm32"))]
pub fn no_new_css_rules(web: &WebBackend) -> bool {
    web.stylesheet().serialize_css().1.is_empty()
}
