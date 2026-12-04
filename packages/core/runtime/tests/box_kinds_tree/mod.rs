//! [`fill`]'s tree mounted in a [`SurfaceRuntime`], plus one relayout frame.

#[allow(dead_code)]
mod fill;
pub use fill::*;

use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

/// A runtime at [`NARROW`] holding [`fill`]'s tree and its first leaf.
pub fn build(columns: usize, leaves: usize, gate: Gate) -> (SurfaceRuntime, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let first_leaf = {
        let mut tx = store.tx();
        let leaf = fill(&mut tx, columns, leaves, gate);
        tx.commit_into(&mut changes);
        leaf
    };
    let mut buf = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut buf);
    let mut rt = RuntimeBuilder::new().viewport(viewport(NARROW)).build();
    rt.submit_nv02(&buf).expect("submit");
    (rt, first_leaf)
}

/// One relayout frame at `width` (resize + tick, which lays out and publishes).
#[inline(never)]
pub fn relayout(rt: &mut SurfaceRuntime, width: f32) {
    rt.set_viewport(viewport(width)).expect("resize");
    rt.tick(0.0).expect("frame");
}
