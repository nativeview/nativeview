//! Real headless-Chrome `wasm32` test: removing a subtree detaches it from the document once, at
//! its root, instead of removing every descendant from the live DOM.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_dom_removal`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::NodeId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::{register_core_tables, TextContent};
use wasm_bindgen::JsValue;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

/// Starts a `MutationObserver` over `root`'s subtree; the returned function hands back the
/// number of nodes removed from the observed (live) tree since then.
fn observe_removals(root: &web_sys::Element) -> js_sys::Function {
    let start = js_sys::Function::new_with_args(
        "root",
        "const o = new MutationObserver(() => {});
         o.observe(root, { childList: true, subtree: true });
         return () => o.takeRecords().reduce((n, r) => n + r.removedNodes.length, 0);",
    );
    start.call1(&JsValue::NULL, root).expect("observe").into()
}

fn removed_count(take: &js_sys::Function) -> u32 {
    take.call0(&JsValue::NULL).expect("takeRecords").as_f64().expect("count") as u32
}

#[wasm_bindgen_test]
fn removing_a_subtree_detaches_only_its_root() {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    let container = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&container).expect("append");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    // ROOT -> [keep, list -> 3 rows -> 2 cells each].
    let (_keep, list) = {
        let mut tx = store.tx();
        let keep = tx.create();
        tx.edit::<TextContent>(keep).text("stays");
        let list = tx.create();
        let rows: Vec<NodeId> = (0..3)
            .map(|r| {
                let row = tx.create();
                let cells: Vec<NodeId> = (0..2)
                    .map(|c| {
                        let cell = tx.create();
                        tx.edit::<TextContent>(cell).text(&format!("{r}:{c}"));
                        cell
                    })
                    .collect();
                tx.set_children(row, &cells);
                row
            })
            .collect();
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[keep, list]);
        tx.commit_into(&mut changes);
        (keep, list)
    };
    backend.commit(&store, &changes).expect("mount");
    assert_eq!(container.query_selector_all("[data-nv-id]").expect("query").length(), 1 + 2 + 3 + 6);

    let take = observe_removals(&container);
    {
        let mut tx = store.tx();
        tx.remove(list);
        tx.commit_into(&mut changes);
    }
    assert_eq!(changes.removed.len(), 1 + 3 + 6, "the store removes the whole subtree");
    backend.commit(&store, &changes).expect("remove");

    assert_eq!(removed_count(&take), 1, "one live DOM removal: the subtree root");
    assert_eq!(container.query_selector_all("[data-nv-id]").expect("query").length(), 2);
    container.remove();
}
