//! Unit tests for `nativeview-hot-reload`:
//! - Direct O(1) `AnchorKey` patching (single instance + multi-instance `For` loops)
//! - O(1) swap-remove eviction on node destroy & stale-generation recycling safety
//! - `RowPatch`, `text_replacements`, `text_updates`, and `target_test_id` fallbacks
//! - `PendingHotPatchQueue` entry/byte caps and post-burst shrinking.

use nativeview_abi::ColorRgba;
use nativeview_engine::HotPatchMsg;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::tables::{register_core_tables, DebugId, Layout, TextContent, Visual};
use nativeview_tables::StylePatchExt;

use nativeview_hot_reload::{
    apply_hot_patch_now, AnchorKey, HotPatchIndex, InlineNodes, PendingHotPatchQueue,
    MAX_QUEUED_PATCHES, MAX_QUEUE_ARENA_BYTES,
};

fn encode_patch(patch: &RowPatch) -> Vec<u32> {
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    words
}

#[test]
fn multi_instance_for_loop_patching_and_o1_eviction_on_destroy() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();

    let row_anchor = AnchorKey::new(0xDEAD_BEEF_CAFE_0001);
    let label_anchor = AnchorKey::new(0xDEAD_BEEF_CAFE_0002);

    // Mount 4 `For` loop row instances under the same AnchorKey (spills InlineNodes -> Heap).
    let (rows, labels) = {
        let mut tx = store.tx();
        let mut rows = Vec::new();
        let mut labels = Vec::new();
        for _ in 0..4 {
            let r = tx.create();
            let l = tx.create();
            tx.edit::<Layout>(r).padding_top(Length::points(8.0));
            tx.edit::<TextContent>(l).text("Item");
            tx.set_children(r, &[l]);
            index.register_anchor(r, row_anchor);
            index.register_anchor(l, label_anchor);
            rows.push(r);
            labels.push(l);
        }
        tx.set_children(NodeId::ROOT, &rows);
        tx.commit_into(&mut changes);
        (rows, labels)
    };
    assert_eq!(index.nodes_for(row_anchor).len(), 4);
    assert_eq!(index.bound_node_count(), 8);

    // Patch all 4 row instances in one O(1) AnchorKey lookup (node_path = []).
    let row_patch = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: row_anchor.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: encode_patch(&RowPatch::new().padding(20.0).bg(ColorRgba::rgb(12, 34, 56))),
        text_updates: vec![],
        text_replacements: vec![],
    };
    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &row_patch));
        tx.commit_into(&mut changes);
    }
    for &r in &rows {
        assert_eq!(store.try_row::<Layout>(r).expect("Layout").padding_top(), Length::points(20.0));
        assert_eq!(store.try_row::<Visual>(r).expect("Visual").background(), Rgba::rgb(12, 34, 56));
    }

    // Evict row[1] (middle) and row[0] (first), verifying O(1) swap-remove keeps remaining slots valid.
    index.unbind_node(rows[1]);
    index.unbind_node(labels[1]);
    index.unbind_node(rows[0]);
    index.unbind_node(labels[0]);
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[rows[2], rows[3]]);
        tx.remove(rows[0]);
        tx.remove(labels[0]);
        tx.remove(rows[1]);
        tx.remove(labels[1]);
        tx.commit_into(&mut changes);
    }
    assert_eq!(index.nodes_for(row_anchor).len(), 2);
    assert_eq!(index.anchor_of(rows[0]), None);
    assert_eq!(index.anchor_of(rows[2]), Some(row_anchor));
    assert_eq!(index.anchor_of(rows[3]), Some(row_anchor));

    // Patch text across remaining 2 live instances.
    let text_patch = HotPatchMsg::TemplatePatch {
        generation: 2,
        template_key: label_anchor.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: vec![],
        text_updates: vec![],
        text_replacements: vec![("Item".into(), "Updated".into())],
    };
    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &text_patch));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.try_row::<TextContent>(labels[2]).expect("t2").text(), "Updated");
    assert_eq!(store.try_row::<TextContent>(labels[3]).expect("t3").text(), "Updated");

    // Unbind remaining nodes cleanly.
    index.unbind_node(rows[2]);
    index.unbind_node(rows[3]);
    index.unbind_node(labels[2]);
    index.unbind_node(labels[3]);
    assert!(index.nodes_for(row_anchor).is_empty());
    assert_eq!(index.bound_node_count(), 0);
}

#[test]
fn stale_generation_isolation_when_node_is_recycled() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();

    let key_old = AnchorKey::new(111);
    let key_new = AnchorKey::new(222);

    let old_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(0.5);
        tx.commit_into(&mut changes);
        n
    };
    index.register_anchor(old_node, key_old);

    // Remove old_node (without calling unbind_node first) and commit so its slot returns to the
    // free-list, then allocate a recycled node at the same index with a bumped generation.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(old_node);
        tx.commit_into(&mut changes);
    }
    let new_node = {
        let mut tx = store.tx();
        let n2 = tx.create();
        tx.set_children(NodeId::ROOT, &[n2]);
        tx.edit::<Visual>(n2).opacity(0.9);
        tx.commit_into(&mut changes);
        n2
    };
    assert_eq!(old_node.index(), new_node.index());
    assert_ne!(old_node.generation(), new_node.generation());

    // Registering new_node under key_new must not be disrupted by unbinding stale old_node.
    index.register_anchor(new_node, key_new);
    index.unbind_node(old_node);
    assert_eq!(index.anchor_of(new_node), Some(key_new));

    // Patching key_old must NOT touch new_node (old_node is not live!).
    let patch_old = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: key_old.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: encode_patch(&RowPatch::new().opacity(0.1)),
        text_updates: vec![],
        text_replacements: vec![],
    };
    {
        let mut tx = store.tx();
        assert!(!apply_hot_patch_now(&mut index, &mut tx, &patch_old));
        tx.commit_into(&mut changes);
    }
    assert!((store.try_row::<Visual>(new_node).expect("v").opacity() - 0.9).abs() < 1e-6);

    // Patching key_new updates new_node cleanly.
    let patch_new = HotPatchMsg::TemplatePatch {
        generation: 2,
        template_key: key_new.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: encode_patch(&RowPatch::new().opacity(0.25)),
        text_updates: vec![],
        text_replacements: vec![],
    };
    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &patch_new));
        tx.commit_into(&mut changes);
    }
    assert!((store.try_row::<Visual>(new_node).expect("v").opacity() - 0.25).abs() < 1e-6);
}

#[test]
fn target_test_id_and_untargeted_text_replacement_fallbacks_work() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();

    let (panel, leaf_a, leaf_b) = {
        let mut tx = store.tx();
        let panel = tx.create();
        let leaf_a = tx.create();
        let leaf_b = tx.create();
        tx.edit::<DebugId>(panel).test_id("hero-panel");
        tx.edit::<TextContent>(leaf_a).text("Hello");
        tx.edit::<TextContent>(leaf_b).text("World");
        tx.set_children(panel, &[leaf_a]);
        tx.set_children(NodeId::ROOT, &[panel, leaf_b]);
        tx.commit_into(&mut changes);
        (panel, leaf_a, leaf_b)
    };

    // 1. `target_test_id` fallback patches `panel` and its subtree text.
    let by_tid = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: 0,
        node_path: vec![],
        target_test_id: Some("hero-panel".into()),
        row_patch_words: encode_patch(&RowPatch::new().radius(12.0)),
        text_updates: vec![],
        text_replacements: vec![("Hello".into(), "Welcome".into())],
    };
    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &by_tid));
        tx.commit_into(&mut changes);
    }
    assert!((store.try_row::<Visual>(panel).expect("v").border_radius() - 12.0).abs() < 1e-6);
    assert_eq!(store.try_row::<TextContent>(leaf_a).expect("a").text(), "Welcome");
    assert_eq!(store.try_row::<TextContent>(leaf_b).expect("b").text(), "World");

    // 2. Unkeyed exact `text_replacements` fallback finds `leaf_b` across live tree.
    let untargeted = HotPatchMsg::TemplatePatch {
        generation: 2,
        template_key: 0,
        node_path: vec![],
        target_test_id: None,
        row_patch_words: vec![],
        text_updates: vec![],
        text_replacements: vec![("World".into(), "NativeView".into())],
    };
    {
        let mut tx = store.tx();
        assert!(apply_hot_patch_now(&mut index, &mut tx, &untargeted));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.try_row::<TextContent>(leaf_b).expect("b").text(), "NativeView");
}

#[test]
fn pending_queue_enforces_caps_shrinks_bursts_and_applies_all() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();
    let mut queue = PendingHotPatchQueue::new();

    let key = AnchorKey::new(777);
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextContent>(n).text("Before");
        tx.commit_into(&mut changes);
        n
    };
    index.register_anchor(node, key);

    let tiny = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: key.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: encode_patch(&RowPatch::new().padding(14.0)),
        text_updates: vec![],
        text_replacements: vec![],
    };
    for _ in 0..MAX_QUEUED_PATCHES {
        assert!(queue.push(&tiny));
    }
    assert!(!queue.push(&tiny), "must reject once MAX_QUEUED_PATCHES is reached");
    assert_eq!(queue.len(), MAX_QUEUED_PATCHES);

    {
        let mut tx = store.tx();
        assert!(queue.apply_all(&mut index, &mut tx));
        tx.commit_into(&mut changes);
    }
    assert!(queue.is_empty());
    assert_eq!(store.try_row::<Layout>(node).expect("l").padding_top(), Length::points(14.0));
    assert!(
        queue.entries_capacity() <= 64,
        "oversized entry capacity must shrink after clear: {}",
        queue.entries_capacity()
    );

    // Non-TemplatePatch messages are rejected cleanly.
    assert!(!queue.push(&HotPatchMsg::DevStatus {
        message: "ok".into(),
        latency_ms: 1,
    }));

    // Single huge patch exceeding MAX_QUEUE_ARENA_BYTES is rejected without mutating arenas.
    let huge = HotPatchMsg::TemplatePatch {
        generation: 2,
        template_key: key.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: vec![],
        text_updates: vec![],
        text_replacements: vec![("Before".into(), "x".repeat(MAX_QUEUE_ARENA_BYTES + 1))],
    };
    assert!(!queue.push(&huge));
    assert!(queue.is_empty());
    assert_eq!(queue.arena_bytes(), 0);
}

#[test]
fn inline_nodes_stays_inline_for_two_and_spills_on_third() {
    let mut nodes = InlineNodes::new();
    let n1 = NodeId::new(1, 1);
    let n2 = NodeId::new(2, 1);
    let n3 = NodeId::new(3, 1);
    assert_eq!(nodes.push(n1), 0);
    assert_eq!(nodes.push(n2), 1);
    assert!(matches!(nodes, InlineNodes::Inline { len: 2, .. }));
    assert_eq!(nodes.as_slice(), &[n1, n2]);

    assert_eq!(nodes.push(n3), 2);
    assert!(matches!(nodes, InlineNodes::Heap(_)));
    assert_eq!(nodes.as_slice(), &[n1, n2, n3]);

    assert_eq!(nodes.swap_remove(0), Some(n3));
    assert_eq!(nodes.as_slice(), &[n3, n2]);
    assert_eq!(nodes.swap_remove(1), None);
    assert_eq!(nodes.as_slice(), &[n3]);
}
