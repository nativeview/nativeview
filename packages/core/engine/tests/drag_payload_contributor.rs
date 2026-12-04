//! Unit & zero-allocation guard tests for [`DragPayloadContributor`] and [`DragPayloadRegistry`].

nativeview_test_support::install_counting_allocator!();

use std::sync::Arc;

use nativeview_abi::{DragPayload, NodeId};
use nativeview_engine::drag::{
    build_internal_drag_payload, DragPayloadContributor, DragPayloadRegistry,
};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Str};
use nativeview_tables::tables::{Accessibility, TextContent};
use nativeview_test_support::count_allocs;

#[derive(NvTable)]
#[nv_table(name = "nv.test.uri_item", storage = "sparse")]
#[allow(dead_code)]
struct DummyUriItem {
    #[effect(semantics)]
    pub uri: Str,
}

struct UriItemDragContributor;
impl DragPayloadContributor for UriItemDragContributor {
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let uri = store.try_row::<DummyUriItem>(node)?.uri();
        (!uri.is_empty()).then(|| build_internal_drag_payload("text/uri-list", uri))
    }
}

struct A11yDragContributor;
impl DragPayloadContributor for A11yDragContributor {
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let label = store.try_row::<Accessibility>(node)?.label();
        (!label.is_empty()).then(|| build_internal_drag_payload("text/uri-list", label))
    }
}

struct TextDragContributor;
impl DragPayloadContributor for TextDragContributor {
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let text = store.try_row::<TextContent>(node)?.text();
        (!text.is_empty()).then(|| build_internal_drag_payload("text/plain", text))
    }
}

#[test]
fn empty_registry_is_compact_and_zero_alloc() {
    assert!(
        std::mem::size_of::<DragPayloadRegistry>() <= 32,
        "DragPayloadRegistry must stay <= 32 B inline, got {} B",
        std::mem::size_of::<DragPayloadRegistry>()
    );
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.edit::<DummyUriItem>(node).uri("https://nv.dev");
    tx.commit_into(&mut changes);

    let reg = DragPayloadRegistry::new();
    assert!(reg.is_empty());
    assert_eq!(reg.len(), 0);

    let (res, allocs) = count_allocs(|| {
        let mut out = None;
        for _ in 0..100 {
            out = reg.contribute(&store, node);
        }
        out
    });
    assert_eq!(res, None);
    assert_eq!(
        allocs, 0,
        "empty DragPayloadRegistry fast path allocated {allocs} times"
    );
}

#[test]
fn registered_contributors_supply_drag_payload_in_order_and_respect_explicit_data() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let link_node = tx.create();
    let labeled_node = tx.create();
    let text_node = tx.create();
    let both_node = tx.create();
    let plain_node = tx.create();
    tx.edit::<DummyUriItem>(link_node).uri("https://example.test/docs");
    tx.edit::<Accessibility>(labeled_node).label("https://example.test/hero.png");
    tx.edit::<TextContent>(text_node).text("Hello drag");
    tx.edit::<DummyUriItem>(both_node).uri(""); // empty -> falls through to TextContent
    tx.edit::<TextContent>(both_node).text("Fallback text");
    tx.commit_into(&mut changes);

    let mut reg = DragPayloadRegistry::new();
    assert!(!reg.register(DummyUriItem::slot(), Arc::new(UriItemDragContributor)));
    assert!(!reg.register(Accessibility::slot(), Arc::new(A11yDragContributor)));
    assert!(!reg.register(TextContent::slot(), Arc::new(TextDragContributor)));
    assert_eq!(reg.len(), 3);

    // Link contributor supplies URI-list payload.
    let lp = reg
        .resolve_internal_payload(&store, link_node, "", "")
        ;
    assert_eq!(lp.mime, "text/uri-list");
    assert_eq!(lp.uris, vec!["https://example.test/docs"]);
    assert_eq!(lp.text.as_deref(), Some("https://example.test/docs"));

    // Accessibility contributor supplies URI-list payload.
    let ip = reg.contribute(&store, labeled_node).expect("labeled payload");
    assert_eq!(ip.uris, vec!["https://example.test/hero.png"]);

    // TextContent contributor supplies text/plain payload.
    let tp = reg.contribute(&store, text_node).expect("text payload");
    assert_eq!(tp.mime, "text/plain");
    assert_eq!(tp.text.as_deref(), Some("Hello drag"));

    // Fallthrough when first matching contributor returns None.
    let bp = reg.contribute(&store, both_node).expect("fallthrough text payload");
    assert_eq!(bp.text.as_deref(), Some("Fallback text"));

    // Plain node with none of the registered tables returns None with 0 allocations.
    let (plain_res, plain_allocs) = count_allocs(|| reg.contribute(&store, plain_node));
    assert_eq!(plain_res, None);
    assert_eq!(plain_allocs, 0);

    // Explicit DragDrop data overrides contributors.
    let explicit = reg.resolve_internal_payload(&store, link_node, "text/plain", "custom-override");
    assert_eq!(explicit.mime, "text/plain");
    assert_eq!(explicit.text.as_deref(), Some("custom-override"));
}
