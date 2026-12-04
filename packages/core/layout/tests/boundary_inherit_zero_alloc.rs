//! Hard allocation guards (`CountingAlloc`) for steady-state relayout containment boundaries and
//! subtree-scoped `propagate_inheritance`.

nativeview_test_support::install_counting_allocator!();

use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    ContainerType, FlexDirection, Layout, TextContent, Typography, core_realization_order,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

const VP: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};

fn build_1k_cards() -> (NodeStore, ChangeSet, TaffyStoreLayout, Vec<NodeId>, NodeId) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut cards = Vec::with_capacity(100);
    let mut target_leaf = NodeId::NULL;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);
        for c in 0..100usize {
            let card = tx.create();
            tx.edit::<Layout>(card)
                .width(Length::points(300.0))
                .height(Length::points(64.0))
                .flex_shrink(0.0)
                .container_type(ContainerType::Size);
            let mut kids = Vec::with_capacity(9);
            for k in 0..8 {
                let leaf = tx.create();
                tx.edit::<Layout>(leaf)
                    .width(Length::points(30.0))
                    .height(Length::points(16.0));
                if c == 50 && k == 0 {
                    target_leaf = leaf;
                }
                kids.push(leaf);
            }
            let txt = tx.create();
            tx.edit::<TextContent>(txt).text("Card title");
            kids.push(txt);
            tx.set_children(card, &kids);
            cards.push(card);
        }
        tx.set_children(NodeId::ROOT, &cards);
        tx.commit_into(&mut changes);
    }
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    (store, changes, layout, cards, target_leaf)
}

#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    assert_counts_only_this_thread();
}

#[test]
fn steady_state_boundary_relayout_is_strictly_bounded_and_drift_free() {
    let (mut store, mut changes, mut layout, _cards, target_leaf) = build_1k_cards();
    let mut frame = 0usize;
    let mut step = |store: &mut NodeStore, changes: &mut ChangeSet, layout: &mut TaffyStoreLayout| {
        frame += 1;
        let h = 16.0 + (frame % 16) as f32;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(target_leaf).height(Length::points(h));
            tx.commit_into(changes);
        }
        layout.sync_changes(store, changes);
        assert!(layout.compute_layout(store, NodeId::ROOT, VP));
        assert!(layout.changed_rects().is_some());
    };

    for _ in 0..32 {
        step(&mut store, &mut changes, &mut layout);
    }
    let bp_before = layout.boundary_pass_count();
    let mut round = || -> Vec<usize> {
        (0..16)
            .map(|_| count_allocs(|| step(&mut store, &mut changes, &mut layout)).1)
            .collect()
    };
    let (r1, r2) = (round(), round());
    assert_eq!(layout.boundary_pass_count(), bp_before + 32);
    assert_eq!(r1, r2, "boundary relayout allocations drifted between rounds");
    assert!(
        r1.iter().all(|&n| n <= 4),
        "boundary relayout exceeded Taffy single-card scratch (<= 4): {r1:?}"
    );
}

#[test]
fn steady_state_subtree_inheritance_paint_only_typo_is_zero_alloc() {
    let (mut store, mut changes, mut layout, cards, _target_leaf) = build_1k_cards();
    let card50 = cards[50];
    // Attach `Typography` once during setup so subsequent `.color(...)` edits are paint-only.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(card50).color(Rgba::BLACK);
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    let _ = layout.compute_layout(&store, NodeId::ROOT, VP);
    let mut frame = 0u32;
    let mut step = |store: &mut NodeStore, changes: &mut ChangeSet, layout: &mut TaffyStoreLayout| {
        frame += 1;
        let color = Rgba(0xFF00_0000 | (frame & 0x00FF_FFFF));
        {
            let mut tx = store.tx();
            tx.edit::<Typography>(card50).color(color);
            tx.commit_into(changes);
        }
        layout.sync_changes(store, changes);
        assert!(
            !layout.compute_layout(store, NodeId::ROOT, VP),
            "paint-only inherited color change must skip Taffy layout"
        );
    };

    for _ in 0..16 {
        step(&mut store, &mut changes, &mut layout);
    }
    let full_before = layout.full_inherit_walk_count();
    let visited_before = layout.inherit_nodes_visited();
    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            step(&mut store, &mut changes, &mut layout);
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state subtree inheritance allocated {allocs} times over 100 frames"
    );
    assert_eq!(layout.full_inherit_walk_count(), full_before);
    let per_frame_visited = (layout.inherit_nodes_visited() - visited_before) / 100;
    assert!(
        per_frame_visited <= 12,
        "subtree inheritance visited {per_frame_visited} nodes/frame (expected <= 12)"
    );
}
