//! Tests for `DragPayloadContributor` wiring on `WebBackend` and `WebEventState`.

use std::sync::Arc;

use nativeview_abi::{DragPayload, NodeId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::drag::DragPayloadContributor;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::{register_core_tables, DragDrop, TextContent};

struct TextContributor;

impl DragPayloadContributor for TextContributor {
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let text = store.try_row::<TextContent>(node)?.text();
        (!text.is_empty()).then(|| DragPayload {
            mime: "text/plain".to_owned(),
            text: Some(text.to_owned()),
            uris: Vec::new(),
            custom: Vec::new(),
            files: Vec::new(),
        })
    }
}

#[test]
fn web_backend_resolves_contributed_drag_payloads_and_respects_explicit_and_unregister() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (contrib_node, explicit_node) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<DragDrop>(a).draggable(true);
        tx.edit::<TextContent>(a).text("from contributor");
        tx.edit::<DragDrop>(b)
            .draggable(true)
            .drag_mime("text/plain")
            .drag_data("explicit wins");
        tx.edit::<TextContent>(b).text("ignored contributor");
        tx.commit_into(&mut changes);
        (a, b)
    };

    let mut web = WebBackend::new();
    assert!(!web.register_drag_contributor(TextContent::slot(), Arc::new(TextContributor)));
    web.commit(&store, &changes).expect("commit");

    let p_a = web.resolve_internal_drag_payload(contrib_node);
    assert_eq!(p_a.mime, "text/plain");
    assert_eq!(p_a.text.as_deref(), Some("from contributor"));

    let p_b = web.resolve_internal_drag_payload(explicit_node);
    assert_eq!(p_b.text.as_deref(), Some("explicit wins"));

    // Updating TextContent refreshes contributed payload without touching DragDrop.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(contrib_node).text("updated contributor");
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("commit updated");
    assert_eq!(
        web.resolve_internal_drag_payload(contrib_node).text.as_deref(),
        Some("updated contributor")
    );

    // Unregistering clears contributed payload on next touch.
    assert!(web.unregister_drag_contributor(TextContent::slot()));
    assert!(!web.unregister_drag_contributor(TextContent::slot()));
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(contrib_node).text("after unregister");
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("commit after unregister");
    assert_eq!(web.resolve_internal_drag_payload(contrib_node).text, None);
}
