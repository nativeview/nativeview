//! `[INV:container-query-zero-alloc-layout]`: the `@container` machinery adds zero heap
//! allocations to layout. On a 200-node card grid (50 `inline-size` containers x 3 querying
//! leaves) a resize across the breakpoint allocates exactly what the same tree without any
//! container query allocates (Taffy's own per-pass flex scratch), never drifts between rounds,
//! and clean frames allocate nothing.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;
#[path = "support/cq_harness.rs"]
mod cq_harness;

use counting_alloc::count_allocs;
use cq_harness::{Harness, VIEWPORT, build_card_grid};
use nve_engine::Viewport;
use nve_tables::tables::Responsive;

const WIDTHS: [f32; 4] = [900.0, 1000.0, 961.0, 959.0];

fn vp(width: f32) -> Viewport {
    Viewport { width, ..VIEWPORT }
}

fn resize_round(h: &mut Harness) -> Vec<usize> {
    WIDTHS
        .iter()
        .map(|&w| {
            count_allocs(|| assert!(h.relayout(vp(w)), "resize to {w} must run a pass")).1
        })
        .collect()
}

#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    counting_alloc::assert_counts_only_this_thread();
}

#[test]
fn container_resize_relayout_adds_zero_allocations() {
    let mut queried = Harness::default();
    let grid = build_card_grid(&mut queried, 50, 3);

    // Same tree and containment, no `@container` rules: Taffy's own allocation baseline.
    let mut plain = Harness::default();
    let plain_grid = build_card_grid(&mut plain, 50, 3);
    plain.commit(|tx| {
        for &leaf in &plain_grid.leaves {
            tx.detach::<Responsive>(leaf);
        }
    });
    assert_eq!(plain.layout.responsive_node_count(), 0);
    assert_eq!(plain.layout.container_node_count(), 50);

    // Warm every scratch buffer (scratch paragraph store, stacks, caches) for both trees.
    for _ in 0..3 {
        resize_round(&mut queried);
        resize_round(&mut plain);
    }
    // The queries really flip: 500px cards are wide, 480.5px cards are narrow.
    queried.relayout(vp(1000.0));
    assert_eq!(queried.width(grid.leaves[0]), 120.0);
    queried.relayout(vp(959.0));
    assert_eq!(queried.width(grid.leaves[0]), 40.0);

    let (q1, q2) = (resize_round(&mut queried), resize_round(&mut plain));
    let q3 = resize_round(&mut queried);
    assert_eq!(q1, q3, "container-query relayout allocations drift between rounds");
    assert_eq!(
        q1, q2,
        "container queries must add zero allocations over Taffy's own per-pass scratch"
    );

    // Clean frames: no pass, no allocation.
    let (_, clean) = count_allocs(|| {
        for _ in 0..200 {
            assert!(!queried.relayout(vp(959.0)));
        }
    });
    assert_eq!(clean, 0, "clean container-query frames allocated {clean} times");
}

