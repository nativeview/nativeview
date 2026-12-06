//! Fixtures shared by the `nativeview-native-component` tests and benchmarks.

use nativeview_native_component::{NativeComponent, NativeComponentProps};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

/// A store holding one `nv.native_component` node named `name` with `props` bytes.
pub fn store_with_row(name: &str, props: &[u8]) -> (NodeStore, NodeId) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<NativeComponent>(node)
        .component(name)
        .props(Some(&NativeComponentProps(props.into())));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    (store, node)
}
