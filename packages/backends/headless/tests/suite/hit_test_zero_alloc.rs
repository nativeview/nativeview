//! `hit_test` / `hit_test_interaction` never allocate in steady state: uniform `z_index`
//! siblings walk in DOM order, mixed ones sort `(z, index)` keys in a stack buffer (≤ 64
//! siblings) or in scratch kept by the backend across queries (warmed once).

#[path = "../support/z_siblings.rs"]
mod z_siblings;

use nativeview_test_support::count_allocs;
use z_siblings::ZSiblings;

#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    nativeview_test_support::assert_counts_only_this_thread();
}

#[test]
fn hit_testing_z_ordered_siblings_never_allocates() {
    for (n, distinct_z) in [(300, false), (64, true), (300, true)] {
        let fixture = ZSiblings::new(n, distinct_z);
        assert!(fixture.hit_bottom(), "warm-up query");
        let (all_hit, allocs) = count_allocs(|| (0..20).all(|_| fixture.hit_bottom()));
        assert!(
            all_hit,
            "{n} siblings, distinct z {distinct_z}: wrong target"
        );
        assert_eq!(allocs, 0, "{n} siblings, distinct z {distinct_z}");
    }
}

#[test]
fn stacking_plan_rebuild_and_mixed_sc_contents_hit_test_zero_allocs() {
    use nativeview_abi::{EventSet, InteractionEvent, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Display, Interaction, Isolation, Layout, Position, Visual, core_realization_order,
    };

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (target, flip_node) = {
        let mut tx = store.tx();
        let mut root_kids = Vec::with_capacity(60);
        let mut first_leaf = NodeId::NULL;
        let mut flip_node = NodeId::NULL;
        for g in 0..60usize {
            let group = tx.create();
            if g % 4 == 0 {
                tx.edit::<Layout>(group).display(Display::Contents);
            } else {
                tx.edit::<Layout>(group)
                    .position(Position::Relative)
                    .width(Length::points(20.0))
                    .height(Length::points(20.0));
                if g % 3 == 0 {
                    tx.edit::<Visual>(group).isolation(Isolation::Isolate);
                }
            }
            let mut kids = Vec::with_capacity(5);
            for k in 0..5usize {
                let leaf = tx.create();
                tx.edit::<Layout>(leaf)
                    .position(Position::Absolute)
                    .inset_left(Length::points((g * 4) as f32))
                    .inset_top(Length::points((k * 4) as f32))
                    .width(Length::points(4.0))
                    .height(Length::points(4.0));
                let z = if g == 0 && k == 0 {
                    10
                } else {
                    ((g * 7 + k * 3) % 11) as i32 - 3
                };
                tx.edit::<Visual>(leaf).z_index(Some(z));
                tx.edit::<Interaction>(leaf).listeners(EventSet::one(InteractionEvent::Press));
                if first_leaf.is_null() {
                    first_leaf = leaf;
                }
                if g == 1 && k == 0 {
                    flip_node = leaf;
                }
                kids.push(leaf);
            }
            tx.set_children(group, &kids);
            root_kids.push(group);
        }
        tx.set_children(NodeId::ROOT, &root_kids);
        tx.commit_into(&mut changes);
        (first_leaf, flip_node)
    };

    let mut backend = HeadlessBackend::new().with_mutation_tracking(false);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 400.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");

    // Warm up StackingPlan capacity once.
    assert_eq!(backend.hit_test(&store, 1.0, 1.0), Some(target));
    // Warm up a commit-epoch change rebuild once so store tx scratch is also warm.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(flip_node).z_index(Some(2));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warmup rebuild commit");
    assert_eq!(backend.hit_test(&store, 1.0, 1.0), Some(target));

    // Steady-state cache-miss rebuild (z_index & opacity flips crossing SC boundary) + hit_test: 0 allocs!
    let (ok, allocs) = count_allocs(|| {
        for step in 0..10i32 {
            let mut tx = store.tx();
            if step % 2 == 0 {
                tx.edit::<Visual>(flip_node).z_index(None).opacity(1.0);
            } else {
                tx.edit::<Visual>(flip_node).z_index(Some(-2)).opacity(0.5);
            }
            tx.commit_into(&mut changes);
            if backend.commit(&store, &changes).is_err() {
                return false;
            }
            if backend.hit_test(&store, 1.0, 1.0) != Some(target) {
                return false;
            }
        }
        true
    });
    assert!(ok, "mixed SC + display:contents hit_test must return exact target");
    assert_eq!(
        allocs, 0,
        "steady-state StackingPlan cache-miss rebuild + hit_test must perform 0 allocs, got {allocs}"
    );
}

#[test]
fn hit_testing_3d_flipped_card_allocates_zero_bytes() {
    use nativeview_abi::{EventSet, InteractionEvent, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        BackfaceVisibility, Interaction, Layout, Position, Transform, TransformStyle,
        core_realization_order,
    };

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (flipper, front_btn, back_btn) = {
        let mut tx = store.tx();
        let flipper = tx.create();
        tx.edit::<Layout>(flipper)
            .position(Position::Absolute)
            .inset_left(Length::points(50.0))
            .inset_top(Length::points(50.0))
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        tx.edit::<Transform>(flipper)
            .perspective(900.0)
            .transform_style(TransformStyle::Preserve3d)
            .rotate_y(0.0);

        let back = tx.create();
        tx.edit::<Layout>(back)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        tx.edit::<Transform>(back)
            .rotate_y(180.0)
            .backface_visibility(BackfaceVisibility::Hidden);
        let back_btn = tx.create();
        tx.edit::<Layout>(back_btn)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(160.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(back_btn).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(back, &[back_btn]);

        let front = tx.create();
        tx.edit::<Layout>(front)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        tx.edit::<Transform>(front).backface_visibility(BackfaceVisibility::Hidden);
        let front_btn = tx.create();
        tx.edit::<Layout>(front_btn)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(160.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(front_btn).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(front, &[front_btn]);

        tx.set_children(flipper, &[back, front]);
        tx.set_children(NodeId::ROOT, &[flipper]);
        tx.commit_into(&mut changes);
        (flipper, front_btn, back_btn)
    };

    let mut backend = HeadlessBackend::new().with_mutation_tracking(false);
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("initial commit");

    // Warm up front and flipped states once.
    assert_eq!(backend.hit_test(&store, 150.0, 110.0), Some(front_btn));
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(flipper).rotate_y(180.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("flip commit");
    assert_eq!(backend.hit_test(&store, 150.0, 110.0), Some(back_btn));

    // Steady-state 3D hit-testing with perspective unprojection + backface culling: 0 allocs!
    let (ok, allocs) = count_allocs(|| {
        (0..32).all(|_| backend.hit_test(&store, 150.0, 110.0) == Some(back_btn))
    });
    assert!(ok, "3D flipped card must hit back_btn");
    assert_eq!(allocs, 0, "warm 3D hit-testing must perform 0 allocs, got {allocs}");
}
