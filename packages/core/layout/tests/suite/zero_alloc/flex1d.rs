//! Hard zero-allocation guard (`CountingAlloc`) for `SIMPLE_FLEX_1D` dirty layout passes on a
//! realistic 1,001-node / 301-container multi-level flex UI tree.
//!
//! Verifies that steady-state dirty layout passes (leaf size edits, `flex_grow` edits, text
//! content edits, true full-tree width invalidation across all 301 containers / 1,000 moved
//! descendants, and `capture_box_edges = true` passes) perform strictly **0 heap allocations per
//! dirty frame** (down from ~241+ Taffy per-pass scratch allocs).

use crate::flex_tree::{CARD_COUNT, FlexUi, TEXT_LABELS, TOTAL_NODES, VP};
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{Layout, TextContent};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs, measure_allocs};

#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    assert_counts_only_this_thread();
}

#[test]
fn multiple_commits_before_first_layout_match_a_live_tree() {
    let mut ui = FlexUi::new();
    let mut cold = TaffyStoreLayout::new();
    let (_, stats) = measure_allocs(|| cold.sync_changes(&ui.store, &ui.changes));
    eprintln!("initial sync of {TOTAL_NODES} nodes: {stats:?}");
    // The host may receive another commit before it has a viewport or any cached boxes.
    ui.edit_leaf_size(CARD_COUNT - 1);
    cold.sync_changes(&ui.store, &ui.changes);
    assert!(cold.compute_layout(&ui.store, NodeId::ROOT, VP));
    assert_eq!(cold.full_inherit_walk_count(), 1);
    for id in (0..ui.store.capacity()).filter_map(|i| ui.store.id_at(i)) {
        let expected = ui.layout.layout_of(id).expect("live box");
        assert_eq!(cold.layout_of(id), Some(expected), "mismatch at {id:?}");
    }
    assert!(!cold.compute_layout(&ui.store, NodeId::ROOT, VP));
}

#[test]
fn replacing_icons_across_cards_keeps_sync_allocation_free_after_warmup() {
    let mut ui = FlexUi::new();
    // Replace enough independent subtrees to promote local inheritance to a full walk,
    // then replace a single icon. Recycled slots must expose only the latest generation.
    for (frame, count) in [CARD_COUNT, CARD_COUNT, CARD_COUNT, 1].into_iter().enumerate() {
        let full_before = ui.layout.full_inherit_walk_count();
        let mut tx = ui.store.tx();
        for (&card, icon) in ui.cards.iter().zip(&mut ui.size_leaves).take(count) {
            tx.remove(*icon);
            *icon = tx.create();
            tx.edit::<Layout>(*icon)
                .width(Length::points(20.0))
                .height(Length::points(20.0));
            tx.insert_child(card, 0, *icon);
        }
        tx.commit_into(&mut ui.changes);
        assert_eq!(ui.changes.created.len(), count);
        assert_eq!(ui.changes.children.len(), count);
        let (_, allocs) = count_allocs(|| ui.layout.sync_changes(&ui.store, &ui.changes));
        if frame > 0 {
            assert_eq!(allocs, 0, "warmed sync of {count} changed cards");
        }
        assert!(ui.layout.compute_layout(&ui.store, NodeId::ROOT, VP));
        assert_eq!(
            ui.layout.full_inherit_walk_count(),
            full_before + u64::from(count == CARD_COUNT)
        );
        for &id in &ui.changes.removed {
            assert_eq!(ui.layout.layout_of(id), None);
        }
        for &id in &ui.changes.created {
            assert_eq!(ui.layout.layout_of(id).expect("new icon").width, 20.0);
        }
    }
}

#[test]
fn dirty_1k_flex_layout_is_strictly_zero_alloc_in_steady_state() {
    let mut ui = FlexUi::new();

    // Warm store arenas, change-set vectors, changed_rects, and FlexScratch across all edit lanes.
    for f in 0..200 {
        ui.edit_leaf_size(f);
        ui.edit_flex_grow(f);
        ui.edit_text(f);
    }
    for f in 0..8 {
        ui.edit_full_tree_width(f);
    }

    // 1. Dirty leaf size edits (uncontained -> invalidates up to root): 0 heap allocs.
    let before_size = ui.layout.layout_of(ui.size_leaves[0]).expect("laid out");
    let (_, size_allocs) = count_allocs(|| {
        for f in 200..300 {
            ui.edit_leaf_size(f);
        }
    });
    assert_eq!(
        size_allocs, 0,
        "100 dirty leaf-size frames allocated {size_allocs} times (expected 0)"
    );
    assert_ne!(
        ui.layout.layout_of(ui.size_leaves[0]),
        Some(before_size),
        "leaf-size edit must change layout"
    );

    // 2. Dirty flex_grow edits: 0 heap allocs + verified rect width change.
    let before_grow = ui.layout.layout_of(ui.grow_leaves[0]).expect("laid out");
    let (_, grow_allocs) = count_allocs(|| {
        for f in 200..300 {
            ui.edit_flex_grow(f);
        }
    });
    assert_eq!(
        grow_allocs, 0,
        "100 dirty flex_grow frames allocated {grow_allocs} times (expected 0)"
    );
    assert_ne!(
        ui.layout.layout_of(ui.grow_leaves[0]),
        Some(before_grow),
        "flex_grow edit must change tag_a layout"
    );

    // 3. Dirty text content edits (sync + compute_layout only — text arena append is excluded):
    //    0 heap allocs + verified text leaf rect width change.
    let before_text = ui.layout.layout_of(ui.text_leaves[0]).expect("laid out");
    let mut text_layout_allocs = 0usize;
    for f in 200..300 {
        let len = ui.text_leaves.len();
        let leaf = ui.text_leaves[f % len];
        let text = TEXT_LABELS[(f / len) % TEXT_LABELS.len()];
        {
            let mut tx = ui.store.tx();
            tx.edit::<TextContent>(leaf).text(text);
            tx.commit_into(&mut ui.changes);
        }
        let (_, n) = count_allocs(|| {
            ui.layout.sync_changes(&ui.store, &ui.changes);
            assert!(ui.layout.compute_layout(&ui.store, NodeId::ROOT, VP));
        });
        text_layout_allocs += n;
    }
    assert_eq!(
        text_layout_allocs, 0,
        "100 dirty text-edit layout passes allocated {text_layout_allocs} times (expected 0)"
    );
    assert_ne!(
        ui.layout.layout_of(ui.text_leaves[0]),
        Some(before_text),
        "text edit must change title layout"
    );

    // 4. Full-tree dirty relayout across all 301 flex containers & 1,001 nodes (varying root
    //    inner width so every card, body, meta, and leaf misses CacheTree): 0 heap allocs.
    let (_, full_allocs) = count_allocs(|| {
        for f in 8..40 {
            ui.edit_full_tree_width(f);
        }
    });
    assert_eq!(
        full_allocs, 0,
        "32 full-tree 1k-node dirty relayout passes allocated {full_allocs} times (expected 0)"
    );
    let moved = ui.layout.changed_rects().expect("exact changed_rects").len();
    assert_eq!(
        moved,
        TOTAL_NODES - 1,
        "full-tree width edit must move all 1,000 non-root nodes (moved={moved})"
    );

    // 5. Dirty pass with `capture_box_edges = true` also stays strictly 0 heap allocs after warm-up.
    ui.layout.set_capture_box_edges(true);
    ui.edit_full_tree_width(40);
    let (_, edges_allocs) = count_allocs(|| {
        for f in 41..56 {
            ui.edit_full_tree_width(f);
        }
    });
    assert_eq!(
        edges_allocs, 0,
        "dirty full-tree frames with capture_box_edges=true allocated {edges_allocs} times (expected 0)"
    );
    assert!(ui.layout.box_edges_of(ui.cards[0]).is_some());
}
