//! Differential parity, zero-alloc, and 10k-node O(subtree) scaling tests for auto-containment
//! relayout boundaries (`Overflow::Hidden | Scroll | Auto` on both axes + resolved definite
//! `width`/`height`) in [`TaffyStoreLayout`].

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{HeuristicTextMeasurer, TaffyStoreLayout, TextMeasurer};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    AlignItems, FlexDirection, Layout, Overflow, Position, Scroll, ScrollAxes, TextContent, Visual,
    core_realization_order,
};
use nativeview_test_support::count_allocs;

const VP: Viewport = Viewport {
    width: 1200.0,
    height: 900.0,
    scale_factor: 1.0,
};

fn new_store() -> NodeStore {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    store
}

fn same_rect_bits(a: Option<LayoutRect>, b: Option<LayoutRect>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.x.to_bits() == y.x.to_bits()
                && x.y.to_bits() == y.y.to_bits()
                && x.width.to_bits() == y.width.to_bits()
                && x.height.to_bits() == y.height.to_bits()
        }
        _ => false,
    }
}

fn snapshot_rects(store: &NodeStore, layout: &TaffyStoreLayout) -> HashMap<NodeId, Option<LayoutRect>> {
    let mut out = HashMap::new();
    for idx in 0..store.capacity() {
        if let Some(id) = store.id_at(idx)
            && !store.is_inline(id)
        {
            out.insert(id, layout.layout_of(id));
        }
    }
    out
}

#[expect(clippy::panic, reason = "a test helper that names what is missing")]
fn assert_full_parity(
    store: &NodeStore,
    layout: &TaffyStoreLayout,
    prev: &HashMap<NodeId, Option<LayoutRect>>,
    label: &str,
) {
    let got_slice = layout
        .changed_rects()
        .unwrap_or_else(|| panic!("{label}: expected Some(changed_rects)"));
    let mut fresh = TaffyStoreLayout::new();
    fresh.set_text_measurer(Arc::clone(layout.text_measurer()));
    fresh.invalidate_all(store);
    assert!(fresh.compute_layout(store, NodeId::ROOT, VP));

    let mut expected_changed = Vec::new();
    for idx in 0..store.capacity() {
        let Some(id) = store.id_at(idx) else {
            continue;
        };
        if store.is_inline(id) {
            continue;
        }
        let got = layout.layout_of(id);
        let want = fresh.layout_of(id);
        assert!(
            same_rect_bits(got, want),
            "{label}: rect mismatch for {id:?}: incremental={got:?} vs fresh={want:?}"
        );
        if want.is_some() && !same_rect_bits(prev.get(&id).copied().flatten(), want) {
            expected_changed.push(id);
        }
    }
    expected_changed.sort_unstable();
    let mut got_changed = got_slice.to_vec();
    got_changed.sort_unstable();
    let mut dedup = got_changed.clone();
    dedup.dedup();
    assert_eq!(got_changed.len(), dedup.len(), "{label}: duplicate changed_rects");
    assert_eq!(got_changed, expected_changed, "{label}: changed_rects mismatch");
}

fn make_box(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .width(Length::points(w))
        .height(Length::points(h))
        .flex_shrink(0.0);
    id
}

fn make_clipped_card(tx: &mut Transaction<'_>, w: f32, h: f32, overflow: Overflow) -> NodeId {
    let id = make_box(tx, w, h);
    tx.edit::<Layout>(id).flex_direction(FlexDirection::Column);
    tx.edit::<Visual>(id).overflow_x(overflow).overflow_y(overflow);
    id
}

fn commit_and_layout(
    store: &mut NodeStore,
    changes: &mut ChangeSet,
    layout: &mut TaffyStoreLayout,
    f: impl FnOnce(&mut Transaction<'_>),
) -> bool {
    let mut tx = store.tx();
    f(&mut tx);
    tx.commit_into(changes);
    layout.sync_changes(store, changes);
    layout.compute_layout(store, NodeId::ROOT, VP)
}

struct CountingMeasurer {
    calls: Arc<AtomicUsize>,
    outside_calls: Arc<AtomicUsize>,
}

impl TextMeasurer for CountingMeasurer {
    fn measure(
        &self,
        text: &str,
        style: &nativeview_layout::TextStyle<&str>,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if text.starts_with("Outside") {
            self.outside_calls.fetch_add(1, Ordering::Relaxed);
        }
        HeuristicTextMeasurer.measure(text, style, max_width)
    }
}

#[test]
fn auto_containment_card_scroll_and_topology_edits_parity() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let outside_calls = Arc::new(AtomicUsize::new(0));
    let mut layout = TaffyStoreLayout::new();
    layout.set_text_measurer(Arc::new(CountingMeasurer {
        calls: Arc::clone(&calls),
        outside_calls: Arc::clone(&outside_calls),
    }));

    let (card, card_text, a, b, c, outer_scroll, inner_scroll_leaf, static_card, oof_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let outside_text = tx.create();
        tx.edit::<TextContent>(outside_text).text("Outside sibling never re-measured");

        // Plain fixed-size `overflow: hidden` card (zero ContainerType::Size!).
        let card = make_clipped_card(&mut tx, 360.0, 220.0, Overflow::Hidden);
        let card_text = tx.create();
        tx.edit::<TextContent>(card_text).text("Initial card copy");
        let a = make_box(&mut tx, 100.0, 30.0);
        let b = make_box(&mut tx, 120.0, 35.0);
        let c = make_box(&mut tx, 140.0, 40.0);
        tx.set_children(card, &[card_text, a, b, c]);

        // Nested scroll containers (`ScrollAxes::Both` outer + `Overflow::Auto` inner).
        let outer_scroll = make_box(&mut tx, 400.0, 250.0);
        tx.edit::<Layout>(outer_scroll).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(outer_scroll).axes(ScrollAxes::Both);
        let inner_scroll = make_clipped_card(&mut tx, 320.0, 140.0, Overflow::Auto);
        let inner_scroll_leaf = make_box(&mut tx, 280.0, 200.0);
        tx.set_children(inner_scroll, &[inner_scroll_leaf]);
        tx.set_children(outer_scroll, &[inner_scroll]);

        // Static `overflow: hidden` card to verify OOF escape fallback.
        let static_card = make_clipped_card(&mut tx, 240.0, 160.0, Overflow::Hidden);
        let oof_child = make_box(&mut tx, 40.0, 20.0);
        tx.set_children(static_card, &[oof_child]);

        tx.set_children(NodeId::ROOT, &[outside_text, card, outer_scroll, static_card]);
        tx.commit_into(&mut changes);
        (card, card_text, a, b, c, outer_scroll, inner_scroll_leaf, static_card, oof_child)
    };

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_full_parity(&store, &layout, &HashMap::new(), "initial");
    assert_eq!(layout.boundary_pass_count(), 0);

    // 1. Text mutation inside fixed-size `overflow: hidden` card: boundary pass runs, 0 outside measures.
    let prev = snapshot_rects(&store, &layout);
    calls.store(0, Ordering::Relaxed);
    outside_calls.store(0, Ordering::Relaxed);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<TextContent>(card_text)
            .text("Updated card headline with longer wrapping text");
    }));
    assert_eq!(layout.boundary_pass_count(), 1);
    assert!(calls.load(Ordering::Relaxed) >= 1, "card_text should be measured");
    assert_eq!(outside_calls.load(Ordering::Relaxed), 0, "outside sibling must never be measured");
    assert_full_parity(&store, &layout, &prev, "card text mutation");

    // 2. Child reorder inside fixed-size `overflow: hidden` card: stays on boundary path!
    let prev = snapshot_rects(&store, &layout);
    calls.store(0, Ordering::Relaxed);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.set_children(card, &[c, card_text, a, b]);
    }));
    assert_eq!(layout.boundary_pass_count(), 2);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_full_parity(&store, &layout, &prev, "card child reorder");

    // 3. Child insert inside fixed-size `overflow: hidden` card: stays on boundary path!
    let prev = snapshot_rects(&store, &layout);
    let mut inserted = NodeId::NULL;
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        inserted = make_box(tx, 90.0, 25.0);
        tx.set_children(card, &[c, inserted, card_text, a, b]);
    }));
    assert_eq!(layout.boundary_pass_count(), 3);
    assert_full_parity(&store, &layout, &prev, "card child insert");

    // 4. Child remove inside fixed-size `overflow: hidden` card: stays on boundary path!
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.remove(inserted);
        tx.set_children(card, &[c, card_text, a, b]);
    }));
    assert_eq!(layout.boundary_pass_count(), 4);
    assert_full_parity(&store, &layout, &prev, "card child remove");

    // 5. Nested scroll container leaf mutation: hits inner auto-contained boundary!
    let prev = snapshot_rects(&store, &layout);
    calls.store(0, Ordering::Relaxed);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(inner_scroll_leaf).height(Length::points(360.0));
    }));
    assert_eq!(layout.boundary_pass_count(), 5);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_full_parity(&store, &layout, &prev, "nested scroll mutation");

    // 6. OOF child escaping static `overflow: hidden` card: falls back cleanly to full-root pass.
    let prev = snapshot_rects(&store, &layout);
    let bp = layout.boundary_pass_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(oof_child)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp);
    assert_full_parity(&store, &layout, &prev, "OOF escape fallback");

    // 7. Switching card overflow back to `Visible` invalidates boundary eligibility cleanly.
    let prev = snapshot_rects(&store, &layout);
    let bp = layout.boundary_pass_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Visible)
            .overflow_y(Overflow::Visible);
    }));
    assert_eq!(layout.boundary_pass_count(), bp);
    assert_full_parity(&store, &layout, &prev, "overflow visible fallback");

    // Subsequent edit inside now-visible `card` runs full-root pass (not boundary).
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(a).height(Length::points(55.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp);
    assert_full_parity(&store, &layout, &prev, "post-visible edit");
    let _ = (outer_scroll, static_card);
}

#[test]
fn dirty_boundary_cap_supports_64_and_falls_back_at_65() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    const N: usize = 65;
    let mut leaves = Vec::with_capacity(N);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
        let mut cards = Vec::with_capacity(N);
        for _ in 0..N {
            let card = make_clipped_card(&mut tx, 200.0, 40.0, Overflow::Hidden);
            let leaf = make_box(&mut tx, 80.0, 20.0);
            tx.set_children(card, &[leaf]);
            cards.push(card);
            leaves.push(leaf);
        }
        tx.set_children(NodeId::ROOT, &cards);
        tx.commit_into(&mut changes);
    }

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // 64 disjoint dirty boundaries in one frame stay on boundary fast-path.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        for &leaf in &leaves[..64] {
            tx.edit::<Layout>(leaf).width(Length::points(110.0));
        }
    }));
    assert_eq!(layout.boundary_pass_count(), 1);
    assert_full_parity(&store, &layout, &prev, "64 dirty boundaries");

    // 65 disjoint dirty boundaries exceed MAX_DIRTY_BOUNDARIES (64) and fall back cleanly.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        for &leaf in &leaves[..65] {
            tx.edit::<Layout>(leaf).width(Length::points(130.0));
        }
    }));
    assert_eq!(layout.boundary_pass_count(), 1);
    assert_full_parity(&store, &layout, &prev, "65 dirty boundaries fallback");
}

#[test]
fn auto_contained_10k_node_single_card_edit_is_o_subtree_and_zero_alloc() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    // 1,000 fixed-size `overflow: hidden` cards * 10 nodes each = 10,001 nodes.
    const CARDS: usize = 1_000;
    const CHILDREN_PER_CARD: usize = 9;
    let mut target_leaf = NodeId::NULL;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
        let mut cards = Vec::with_capacity(CARDS);
        for c in 0..CARDS {
            let card = make_clipped_card(&mut tx, 320.0, 120.0, Overflow::Hidden);
            let mut kids = Vec::with_capacity(CHILDREN_PER_CARD);
            for k in 0..CHILDREN_PER_CARD {
                let child = make_box(&mut tx, 60.0 + (k as f32) * 4.0, 12.0);
                kids.push(child);
            }
            if c == CARDS / 2 {
                target_leaf = kids[4];
            }
            tx.set_children(card, &kids);
            cards.push(card);
        }
        tx.set_children(NodeId::ROOT, &cards);
        tx.commit_into(&mut changes);
    }

    // Measure full-root pass.
    layout.sync_changes(&store, &changes);
    let t_full_start = Instant::now();
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let full_elapsed = t_full_start.elapsed();

    // Warm up one boundary pass so scratch buffers are at steady-state capacity.
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(target_leaf).height(Length::points(18.0));
    }));
    assert_eq!(layout.boundary_pass_count(), 1);

    // Steady-state single-card edit across 10k nodes: 0 heap allocations and O(subtree) work.
    let (_, probe_allocs) = count_allocs(|| std::hint::black_box(Box::new(0u8)));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive control must observe heap allocation"
    );
    let prev_full = layout.full_layout_count();
    let prev_bp = layout.boundary_pass_count();
    let t_inc_start = Instant::now();
    let (ran, allocs) = count_allocs(|| {
        commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
            tx.edit::<Layout>(target_leaf).height(Length::points(22.0));
        })
    });
    let inc_elapsed = t_inc_start.elapsed();
    assert!(ran);
    assert_eq!(layout.boundary_pass_count(), prev_bp + 1);
    assert_eq!(
        layout.full_layout_count(),
        prev_full,
        "steady-state auto-contained edit must not trigger a full-root layout pass"
    );
    assert_eq!(allocs, 0, "steady-state auto-contained boundary pass must be 0-alloc");
    eprintln!(
        "10k-node auto-contained boundary: full={:?}, incremental={:?} ({:.1}x faster)",
        full_elapsed,
        inc_elapsed,
        full_elapsed.as_secs_f64() / inc_elapsed.as_secs_f64().max(1e-9),
    );
}

#[test]
fn auto_contained_baseline_alignment_change_falls_back_with_parity() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    let (card_first_child, sibling) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Baseline);

        // Auto-contained `overflow: hidden` fixed-size card in a baseline-aligned flex row.
        let card = make_clipped_card(&mut tx, 200.0, 120.0, Overflow::Hidden);
        let card_first_child = make_box(&mut tx, 80.0, 20.0);
        tx.edit::<Layout>(card_first_child).margin_top(Length::points(4.0));
        let card_second_child = make_box(&mut tx, 80.0, 20.0);
        tx.set_children(card, &[card_first_child, card_second_child]);

        let sibling = tx.create();
        tx.edit::<TextContent>(sibling).text("Baseline sibling");

        tx.set_children(NodeId::ROOT, &[card, sibling]);
        tx.commit_into(&mut changes);
        (card_first_child, sibling)
    };

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_full_parity(&store, &layout, &HashMap::new(), "baseline initial");

    // Mutate first child's `margin-top` and `height` inside the auto-contained card:
    // the card's `first_baselines` changes, so `try_run_boundary_pass` must fall back to a
    // full-root pass and align the sibling identically to a fresh layout.
    let prev = snapshot_rects(&store, &layout);
    let prev_bp = layout.boundary_pass_count();
    let prev_full = layout.full_layout_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(card_first_child)
            .margin_top(Length::points(36.0))
            .height(Length::points(40.0));
    }));
    assert_eq!(layout.boundary_pass_count(), prev_bp, "baseline delta must fall back");
    assert_eq!(layout.full_layout_count(), prev_full + 1);
    assert_full_parity(&store, &layout, &prev, "baseline child margin/height mutation");
    let _ = sibling;
}

#[test]
fn overflow_clip_is_not_auto_contained_and_preserves_min_size_parity() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    let (row, card, child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        let row = make_box(&mut tx, 100.0, 120.0);
        tx.edit::<Layout>(row).flex_direction(FlexDirection::Row);

        // `overflow: clip` is NOT a scroll container, so `min-width: auto` still depends on
        // child content size (default `flex_shrink: 1`).
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip);

        let child = make_box(&mut tx, 50.0, 40.0);
        tx.set_children(card, &[child]);
        tx.set_children(row, &[card]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (row, card, child)
    };

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_full_parity(&store, &layout, &HashMap::new(), "overflow clip initial");

    // Grow child from 50px to 150px: card's automatic minimum width grows from 50px to 150px,
    // expanding card inside the 100px flex row. Must not auto-contain and must match fresh layout.
    let prev = snapshot_rects(&store, &layout);
    let prev_bp = layout.boundary_pass_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(child).width(Length::points(150.0));
    }));
    assert_eq!(layout.boundary_pass_count(), prev_bp, "overflow: clip must not auto-contain");
    assert_full_parity(&store, &layout, &prev, "overflow clip child growth");
    assert_eq!(
        layout.layout_of(card).expect("card rect").width,
        150.0,
        "overflow: clip flex item must expand to child automatic min-width"
    );
    let _ = row;
}
