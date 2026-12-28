//! Registration smoke test of `nativeview-media-picker-web`, plus a zero-allocation guard on its lookup.

use std::hint::black_box;

use nativeview_backend_web::WebTableRegistry;
use nativeview_store::NvTable;
use nativeview_test_support::count_allocs;
use nativeview_media_picker::MediaPicker;

nativeview_test_support::install_counting_allocator!();

#[test]
fn register_installs_the_media_picker_table_system() {
    let mut registry = WebTableRegistry::new();
    nativeview_media_picker_web::register(&mut registry);
    assert_eq!(registry.len(), 1);
    assert!(
        registry.contains(MediaPicker::slot()),
        "the media-picker web leaf is registered"
    );
    assert_eq!(registry.order_slots(), &[MediaPicker::slot()]);

    let (found, allocs) =
        count_allocs(|| (0..64).all(|_| registry.contains(black_box(MediaPicker::slot()))));
    assert!(found);
    assert_eq!(allocs, 0, "table-system lookup must make 0 heap allocations");
}

#[test]
fn ssr_attrs_emit_picker_id_radius_and_interactive() {
    use nativeview_backend_web::WebTableSystem as _;
    use nativeview_media_picker_web::MediaPickerWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<MediaPicker>(node)
        .picker_id(nativeview_media_picker::MediaPickerId(42))
        .border_radius_dp(18.0)
        .interactive(true);
    tx.commit_into(&mut ChangeSet::default());

    let mut out = String::new();
    MediaPickerWebSystem::new().write_ssr_attrs(&store, node, None, &mut out);
    assert!(out.contains("data-nv-media-picker-id=\"42\""), "got: {out}");
    assert!(out.contains("data-nv-media-picker-interactive=\"true\""), "got: {out}");
    assert!(out.contains("data-nv-media-picker-radius=\"18.0\""), "got: {out}");
}
