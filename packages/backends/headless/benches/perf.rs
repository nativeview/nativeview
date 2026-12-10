//! Criterion benchmarks for `nativeview-backend-headless`: 256-node `HeadlessBackend::commit`
//! (Taffy flexbox layout + `NvSceneView` publication), coordinate `hit_test`, and hit testing
//! through wide sibling lists with one shared or many distinct `z_index` levels.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/z_siblings.rs"]
mod z_siblings;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_layout::{SceneStackingStyleSource, StackingPlan};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{
        Display, Isolation, Layout, Position, TextContent, Visual,
    };

    fn bench_headless_commit_and_hit_test(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let ids: Vec<NodeId> = {
            let mut tx = store.tx();
            let nodes: Vec<NodeId> = (0..256)
                .map(|i| {
                    let mut nm = tx.spawn();
                    nm.edit::<Layout>()
                        .width(Length::points(240.0))
                        .height(Length::points(32.0));
                    nm.edit::<Visual>()
                        .background(Rgba::rgb(30, 41, 59))
                        .opacity(1.0);
                    if i % 4 == 0 {
                        nm.edit::<TextContent>().text("Headless Item");
                    }
                    nm.id()
                })
                .collect();
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
            nodes
        };

        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            nativeview_abi::SurfaceId::ROOT,
            Viewport {
                width: 1280.0,
                height: 720.0,
                scale_factor: 2.0,
            },
        );
        backend
            .commit(&store, &changes)
            .expect("initial headless bench commit");

        let mut tick = 0u32;
        c.bench_function("headless_incremental_visual_commit_256_nodes", |b| {
            b.iter(|| {
                tick = tick.wrapping_add(1);
                let mut tx = store.tx();
                for &id in &ids[..16] {
                    tx.edit::<Visual>(id)
                        .opacity(((tick & 255) as f32) / 255.0);
                }
                tx.commit_into(&mut changes);
                let stats = backend
                    .commit(&store, &changes)
                    .expect("incremental headless commit");
                black_box(stats.mutation_count)
            });
        });

        c.bench_function("headless_hit_test_256_nodes", |b| {
            b.iter(|| black_box(backend.hit_test(&store, black_box(120.0), black_box(320.0))));
        });
    }

    /// Worst case for sibling ordering: the hit lands on the sibling visited last.
    fn bench_hit_test_z_siblings(c: &mut Criterion) {
        let mut group = c.benchmark_group("headless_hit_test_z_siblings");
        for n in [64, 1_000, 4_000] {
            for (shape, distinct_z) in [("uniform", false), ("distinct", true)] {
                let fixture = super::z_siblings::ZSiblings::new(n, distinct_z);
                assert!(fixture.hit_bottom(), "{shape}/{n}: wrong target");
                let (x, y) = super::z_siblings::ZSiblings::BOTTOM;
                group.bench_function(format!("{shape}/{n}"), |b| {
                    b.iter(|| {
                        black_box(fixture.backend.hit_test(
                            &fixture.store,
                            black_box(x),
                            black_box(y),
                        ))
                    });
                });
            }
        }
        group.finish();
    }

    fn bench_stacking_plan_build(c: &mut Criterion) {
        let mut group = c.benchmark_group("stacking_plan_build_4000_nodes");
        for (label, mixed_sc) in [("uniform_static", false), ("mixed_z_nested_sc_contents", true)] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            {
                let mut tx = store.tx();
                let mut groups = Vec::with_capacity(200);
                for g in 0..200usize {
                    let grp = tx.create();
                    if mixed_sc && g % 5 == 0 {
                        tx.edit::<Layout>(grp).display(Display::Contents);
                    } else if mixed_sc && g % 4 == 0 {
                        tx.edit::<Layout>(grp).position(Position::Relative);
                        tx.edit::<Visual>(grp).isolation(Isolation::Isolate);
                    }
                    let mut kids = Vec::with_capacity(20);
                    for k in 0..20usize {
                        let id = tx.create();
                        if mixed_sc {
                            tx.edit::<Layout>(id).position(Position::Relative);
                            tx.edit::<Visual>(id)
                                .z_index(Some(((g * 7 + k * 3) % 15) as i32 - 5));
                        }
                        kids.push(id);
                    }
                    tx.set_children(grp, &kids);
                    groups.push(grp);
                }
                tx.set_children(NodeId::ROOT, &groups);
                tx.commit_into(&mut changes);
            }
            let interaction = nativeview_engine::InteractionTracker::new();
            let style = SceneStackingStyleSource::new(nativeview_layout::StyleCascade {
                    responsive: &nativeview_layout::NoResponsivePatches,
                    interaction: Some(&interaction),
                    inert: None,
                }, |_, base| base);
            let mut plan = StackingPlan::default();
            plan.build(&store, &[], &[], &style);
            group.bench_function(label, |b| {
                b.iter(|| {
                    plan.build(&store, &[], &[], &style);
                    black_box(plan.ordered_items.len())
                });
            });
        }
        group.finish();
    }

    criterion_group!(
        benches,
        bench_headless_commit_and_hit_test,
        bench_hit_test_z_siblings,
        bench_stacking_plan_build
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
