//! Hard zero-allocation guard (`CountingAlloc`) for `SIMPLE_FLEX_1D` dirty layout passes on a
//! realistic 1,001-node / 301-container multi-level flex UI tree.
//!
//! Verifies that steady-state dirty layout passes (leaf size edits, `flex_grow` edits, text
//! content edits, true full-tree width invalidation across all 301 containers / 1,000 moved
//! descendants, and `capture_box_edges = true` passes) perform strictly **0 heap allocations per
//! dirty frame** (down from ~241+ Taffy per-pass scratch allocs).

nativeview_test_support::install_counting_allocator!();

#[path = "support/flex_tree.rs"]
mod flex_tree;

use flex_tree::{FlexUi1k, TEXT_LABELS, TOTAL_NODES, VP};
use nativeview_store::NodeId;
use nativeview_tables::tables::TextContent;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    assert_counts_only_this_thread();
}

#[test]
fn dirty_1k_flex_layout_is_strictly_zero_alloc_in_steady_state() {
    let mut ui = FlexUi1k::new();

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
