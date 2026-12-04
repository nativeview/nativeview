//! Criterion `container_query`: `TaffyStoreLayout` relayout of a 202-node card grid (50 cards x
//! 3 leaves) under three stimuli (viewport resize crossing the 480px breakpoint, viewport resize
//! crossing none, container-only resize through the store) for:
//! - `plain`: no containers, no rules (baseline);
//! - `overhead`: containers + rules that set the base value again (same layout work as `plain`,
//!   so the delta is pure query + containment machinery);
//! - `flipping`: containers + rules that really change leaf widths;
//! - `typography` / `plain_text`: text leaves with / without `@container` font-size rules.
//!
//! Prints heap allocations per frame (thread-local counting allocator) next to the latency.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();
#[cfg(not(target_arch = "wasm32"))]
#[path = "../../../core/layout/tests/support/cq_harness.rs"]
mod cq_harness;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;

    use nativeview_test_support::count_allocs;
    use crate::cq_harness::{CardGrid, Harness, Leaves, VIEWPORT, build_card_grid, resize_column};

    #[derive(Clone, Copy)]
    enum Stimulus {
        Viewport(&'static [f32]),
        Column(&'static [f32]),
    }

    const STIMULI: [(&str, Stimulus); 3] = [
        ("crossing", Stimulus::Viewport(&[900.0, 961.0])),
        ("no_breakpoint", Stimulus::Viewport(&[1002.0, 1006.0])),
        ("container_only", Stimulus::Column(&[450.0, 500.0])),
    ];

    const FIXTURES: [(&str, bool, Leaves); 5] = [
        ("plain", false, Leaves::Unqueried),
        ("overhead", true, Leaves::Identical),
        ("flipping", true, Leaves::Flipping),
        ("plain_text", true, Leaves::PlainText),
        ("typography", true, Leaves::Typography),
    ];

    struct Fixture {
        h: Harness,
        grid: CardGrid,
        stimulus: Stimulus,
        frame: usize,
    }

    impl Fixture {
        fn new(containers: bool, leaves: Leaves, stimulus: Stimulus) -> Self {
            let mut h = Harness::default();
            let grid = build_card_grid(&mut h, 50, 3, containers, leaves);
            let mut fixture = Self { h, grid, stimulus, frame: 0 };
            for _ in 0..8 {
                fixture.run();
            }
            fixture
        }

        fn run(&mut self) {
            self.frame += 1;
            match self.stimulus {
                Stimulus::Viewport(widths) => {
                    let width = widths[self.frame % widths.len()];
                    assert!(self.h.relayout(Viewport { width, ..VIEWPORT }));
                }
                Stimulus::Column(widths) => {
                    resize_column(&mut self.h, &self.grid, widths[self.frame % widths.len()]);
                }
            }
        }
    }

    fn bench_container_query(c: &mut Criterion) {
        let mut group = c.benchmark_group("container_query");
        for (stimulus_name, stimulus) in STIMULI {
            for (fixture_name, containers, leaves) in FIXTURES {
                let text = matches!(leaves, Leaves::PlainText | Leaves::Typography);
                if text && stimulus_name == "no_breakpoint" {
                    continue;
                }
                let name = format!("{stimulus_name}/{fixture_name}");
                let mut fixture = Fixture::new(containers, leaves, stimulus);
                const FRAMES: usize = 200;
                let (_, allocs) = count_allocs(|| {
                    for _ in 0..FRAMES {
                        fixture.run();
                    }
                });
                eprintln!(
                    "container_query/{name}: {:.2} heap allocs/frame",
                    allocs as f64 / FRAMES as f64
                );
                group.bench_function(&name, |b| b.iter(|| fixture.run()));
                black_box(&fixture.grid);
            }
        }
        group.finish();
    }

    criterion_group!(benches, bench_container_query);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    nativeview_test_support::assert_counts_only_this_thread();
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
