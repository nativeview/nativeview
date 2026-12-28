//! Fixtures shared by the `nativeview-media-picker` tests and benchmarks.

use std::sync::Arc;

use nativeview_abi::{OwnedHostOps, SurfaceToken};
use nativeview_media_picker::{
    box_media_picker_host_ops, DirectMediaPickerClient, MediaPicker, MemoryMediaPicker,
    NvModMediaPickerHostOps,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

/// A store holding one node whose `MediaPicker` row has `picker_id`.
#[allow(dead_code)]
pub fn store_with_row(picker_id: u32) -> (NodeStore, NodeId) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<MediaPicker>(node)
        .picker_id(nativeview_media_picker::MediaPickerId(picker_id))
        .border_radius_dp(16.0)
        .interactive(true);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    (store, node)
}

/// A [`MemoryMediaPicker`] behind the Direct-FFI host ops a native host would register.
pub fn host_ops() -> (Arc<MemoryMediaPicker>, OwnedHostOps<NvModMediaPickerHostOps>) {
    let host = Arc::new(MemoryMediaPicker::new());
    let ops = box_media_picker_host_ops(host.clone());
    (host, ops)
}

/// A Direct-FFI client over `ops`.
pub fn client(ops: &OwnedHostOps<NvModMediaPickerHostOps>) -> DirectMediaPickerClient {
    DirectMediaPickerClient::from_owned_ops(ops, SurfaceToken::NULL).expect("valid host ops")
}
