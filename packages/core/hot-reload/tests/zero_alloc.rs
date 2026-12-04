//! `CountingAlloc` zero-allocation proofs for `nativeview-hot-reload`:
//! 1. Steady-state `apply_hot_patch_now` (O(1) `AnchorKey` -> `RowPatch` + `text_replacements`).
//! 2. Steady-state `PendingHotPatchQueue::push` + `apply_all`.

nativeview_test_support::install_counting_allocator!();

use nativeview_abi::ColorRgba;
use nativeview_engine::HotPatchMsg;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::tables::{register_core_tables, TextContent, Visual};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::measure_allocs;

use nativeview_hot_reload::{apply_hot_patch_now, AnchorKey, HotPatchIndex, PendingHotPatchQueue};

fn make_patch(anchor: AnchorKey, rgb: (u8, u8, u8), old_t: &str, new_t: &str) -> HotPatchMsg {
    let mut words = Vec::new();
    let patch = RowPatch::new().bg(ColorRgba::rgb(rgb.0, rgb.1, rgb.2));
    assert!(patch.write_words(&mut words));
    HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: anchor.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: words,
        text_updates: vec![],
        text_replacements: vec![(old_t.to_owned(), new_t.to_owned())],
    }
}

#[test]
fn steady_state_anchor_patch_and_pending_queue_are_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();
    let mut queue = PendingHotPatchQueue::new();

    let anchor = AnchorKey::new(0x1234_5678_9ABC_DEF0);
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::rgb(1, 2, 3));
        tx.edit::<TextContent>(n).text("Alpha123");
        tx.commit_into(&mut changes);
        n
    };
    index.register_anchor(node, anchor);

    let patch_a = make_patch(anchor, (10, 20, 30), "Alpha123", "Beta4567");
    let patch_b = make_patch(anchor, (40, 50, 60), "Beta4567", "Alpha123");

    // Warm up scratch buffers, ChangeSet, StrArena size class, and PendingHotPatchQueue arenas.
    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &patch_a));
        tx.commit_into(&mut changes);
    }
    {
        assert!(queue.push(&patch_b));
        let mut tx = store.tx();
        assert!(queue.apply_all(&mut index, &mut tx));
        tx.commit_into(&mut changes);
    }

    // 1. Direct `apply_hot_patch_now` steady state = 0 allocs!
    let (_, direct_stats) = measure_allocs(|| {
        for _ in 0..50 {
            let mut tx = store.tx();
            assert!(apply_hot_patch_now(&mut index, &mut tx, &patch_a));
            tx.commit_into(&mut changes);

            let mut tx = store.tx();
            assert!(apply_hot_patch_now(&mut index, &mut tx, &patch_b));
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(
        direct_stats.allocs, 0,
        "steady-state apply_hot_patch_now must perform 0 heap allocations, got {direct_stats:?}"
    );

    // 2. Queued `PendingHotPatchQueue::push` + `apply_all` steady state = 0 allocs!
    let (_, queue_stats) = measure_allocs(|| {
        for _ in 0..50 {
            assert!(queue.push(&patch_a));
            let mut tx = store.tx();
            assert!(queue.apply_all(&mut index, &mut tx));
            tx.commit_into(&mut changes);

            assert!(queue.push(&patch_b));
            let mut tx = store.tx();
            assert!(queue.apply_all(&mut index, &mut tx));
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(
        queue_stats.allocs, 0,
        "steady-state PendingHotPatchQueue push+apply_all must perform 0 heap allocations, got {queue_stats:?}"
    );
    assert_eq!(store.try_row::<Visual>(node).expect("v").background(), Rgba::rgb(40, 50, 60));
    assert_eq!(store.try_row::<TextContent>(node).expect("t").text(), "Alpha123");
}
