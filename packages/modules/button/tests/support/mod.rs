//! Fixtures shared by the `nativeview-button` tests and benchmarks.

use nativeview_button::{Button, ButtonRole, ButtonSize, ButtonVariant, Pressable};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

/// A store holding one `Button` node and one `Pressable` node.
pub fn store_with_rows() -> (NodeStore, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    let press = tx.create();
    tx.set_children(NodeId::ROOT, &[btn, press]);
    tx.edit::<Button>(btn)
        .label("Continue")
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Md)
        .role(ButtonRole::Submit)
        .tint(Some(Rgba::rgb(37, 99, 235)));
    tx.edit::<Pressable>(press).role(ButtonRole::Button);
    tx.commit_into(&mut ChangeSet::default());
    (store, btn, press)
}
