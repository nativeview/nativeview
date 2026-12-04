//! Zero-allocation `CountingAlloc` guard for `SkiaBackend::set_drag_over` state-rule updates.
//!
//! Enforces that 1,000 warm `:drag-over` enter/leave transitions updating declarative `StateRules`
//! perform **0 heap allocations**.

use std::hint::black_box;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::tables::{
    DragAcceptMask, DragDrop, Interaction, Layout as LayoutTable, StateRules, Visual,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn set_drag_over_with_state_rules_zero_alloc_guard() {
    let (probe_len, probe_allocs) = count_allocs(|| {
        let v = black_box(vec![0x5Au8; 64]);
        v.len()
    });
    assert_eq!(probe_len, 64);
    assert!(probe_allocs >= 1, "positive control probe must detect >= 1 allocation");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut drag_patch = RowPatch::new();
    drag_patch.set(Visual::BACKGROUND, Rgba::rgb(16, 185, 129));
    // Add a border ONLY while `:drag-over` is active (borderless 1-op <-> bordered 2-op toggle!)
    // so this guard also enforces `NodeChunkMeta::op_cap` slot reuse across asymmetric op counts.
    drag_patch.set(Visual::BORDER_WIDTH, 2.0f32);
    drag_patch.set(Visual::BORDER_COLOR, Rgba::rgb(56, 189, 248));
    let rules = StateRules::new(vec![StateStyleRule::new(
        InteractionState::DRAG_OVER,
        drag_patch,
    )]);

    // Transparent-to-bordered node (`0 -> 2 -> 0 -> 2` op-count toggle).
    let (zone_a, zone_b, zone_transparent) = {
        let mut tx = store.tx();
        let make_zone = |tx: &mut nativeview_store::Transaction<'_>, with_bg: bool| -> NodeId {
            let id = tx.create();
            tx.edit::<LayoutTable>(id)
                .width(Length::points(180.0))
                .height(Length::points(80.0));
            if with_bg {
                tx.edit::<Visual>(id).background(Rgba::rgb(30, 41, 59));
            }
            tx.edit::<Interaction>(id).state_rules(Some(rules.clone()));
            tx.edit::<DragDrop>(id).accept(DragAcceptMask::INTERNAL | DragAcceptMask::FILES);
            id
        };
        let a = make_zone(&mut tx, true);
        let b = make_zone(&mut tx, true);
        let c = make_zone(&mut tx, false);
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut changes);
        (a, b, c)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");

    // Warm tracker, `op_cap` high-water slots, and scene scratch buffers.
    assert!(backend.set_drag_over(&store, Some(zone_a)));
    assert!(backend.set_drag_over(&store, Some(zone_b)));
    assert!(backend.set_drag_over(&store, Some(zone_transparent)));
    assert!(backend.set_drag_over(&store, None));

    let (changes_seen, allocs) = count_allocs(|| {
        let mut changed = 0usize;
        for i in 0..1_000u32 {
            let target = match i % 4 {
                0 => Some(zone_a),
                1 => Some(zone_b),
                2 => Some(zone_transparent),
                _ => None,
            };
            if backend.set_drag_over(&store, black_box(target)) {
                changed += 1;
            }
        }
        changed
    });

    assert_eq!(
        allocs, 0,
        "1,000 warm asymmetric (1<->2 and 0<->2 op) set_drag_over transitions must perform 0 heap allocations"
    );
    assert_eq!(changes_seen, 1_000);
}
