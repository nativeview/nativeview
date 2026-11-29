//! Criterion `container_query`: `TaffyStoreLayout` viewport-resize relayout of a 202-node card
//! grid (50 `inline-size` containers x 3 querying leaves), alternating across the `480px`
//! breakpoint, against the identical tree without `@container` rules and without containers.
//! Prints heap allocations per frame (thread-local counting allocator) next to the latency.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/counting_alloc.rs"]
mod counting_alloc;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/cq_harness.rs"]
mod cq_harness;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nve_engine::Viewport;
    use nve_tables::tables::{ContainerType, Layout, Responsive};

    use crate::counting_alloc::count_allocs;
    use crate::cq_harness::{Harness, VIEWPORT, build_card_grid};

    /// Column widths 450 / 480.5 px: every frame crosses the breakpoint.
    const WIDTHS: [f32; 2] = [900.0, 961.0];

    #[derive(Clone, Copy)]
    enum Tree {
        /// `@container` rules on every leaf, every card an `inline-size` container.
        Queried,
        /// Containers kept, rules detached: isolates the query machinery.
        ContainersOnly,
        /// No containers, no `Responsive` rows: the zero-overhead fast path.
        Plain,
    }

    struct Fixture {
        h: Harness,
        frame: usize,
    }

    impl Fixture {
        fn new(tree: Tree) -> Self {
            let mut h = Harness::default();
            let grid = build_card_grid(&mut h, 50, 3);
            h.commit(|tx| {
                if !matches!(tree, Tree::Queried) {
                    for &leaf in &grid.leaves {
                        tx.detach::<Responsive>(leaf);
                    }
                }
                if matches!(tree, Tree::Plain) {
                    for &card in &grid.cards {
                        tx.edit::<Layout>(card).container_type(ContainerType::Normal);
                    }
                }
            });
            let mut fixture = Self { h, frame: 0 };
            for _ in 0..8 {
                fixture.run();
            }
            fixture
        }

        fn run(&mut self) -> bool {
            self.frame += 1;
            let width = WIDTHS[self.frame % WIDTHS.len()];
            self.h.relayout(Viewport { width, ..VIEWPORT })
        }
    }

    fn bench_container_query(c: &mut Criterion) {
        let mut group = c.benchmark_group("container_query");
        for (name, tree) in [
            ("grid_202_resize_queried", Tree::Queried),
            ("grid_202_resize_containers_only", Tree::ContainersOnly),
            ("grid_202_resize_plain", Tree::Plain),
        ] {
            let mut fixture = Fixture::new(tree);
            const FRAMES: usize = 200;
            let (_, allocs) = count_allocs(|| {
                for _ in 0..FRAMES {
                    assert!(fixture.run(), "every resize frame must run a pass");
                }
            });
            eprintln!(
                "container_query/{name}: {:.2} heap allocs/frame",
                allocs as f64 / FRAMES as f64
            );
            group.bench_function(name, |b| b.iter(|| black_box(fixture.run())));
        }
        group.finish();
    }

    criterion_group!(benches, bench_container_query);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    counting_alloc::assert_counts_only_this_thread();
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
