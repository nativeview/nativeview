//! Architectural invariant guards for CSS `@container` queries and the scene style cascade:
//! - `[INV:container-query-cycle-free-single-pass]`
//! - `[INV:container-query-zero-alloc-layout]`
//! - `[INV:single-style-cascade]`

#[path = "../../../core/layout/tests/support/counting_alloc.rs"]
mod counting_alloc;
#[path = "../../../core/layout/tests/support/cq_harness.rs"]
mod cq_harness;

use counting_alloc::count_allocs;
use cq_harness::{Harness, Leaves, VIEWPORT, build_card_grid, resize_column};
use nve_arch_invariants::repo_index;
use nve_engine::Viewport;
use nve_layout::TaffyStoreLayout;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, RowPatch};
use nve_tables::StylePatchExt;
use nve_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nve_tables::tables::{
    AlignItems, ContainerType, FlexDirection, Layout, Responsive, core_realization_order,
};

/// Enforces [INV:container-query-cycle-free-single-pass]: a query container's queried size never
/// depends on the descendants that query it (CSS Containment 3 size containment), so a
/// self-sizing descendant that would flip the breakpoint it depends on converges in one pass,
/// and `container-type` costs zero extra `Layout` words.
#[test]
fn container_queries_resolve_in_one_cycle_free_pass() {
    assert_eq!(
        Layout::DESC.defaults.len(),
        26,
        "[INV:container-query-cycle-free-single-pass] container-type must pack into existing Layout words"
    );

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (container, leaf) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart);
        let container = tx.create();
        tx.edit::<Layout>(container).container_type(ContainerType::InlineSize);
        // Narrow => 600px (would make an unconstrained container wide); wide => 40px.
        let leaf = tx.create();
        tx.edit::<Layout>(leaf).height(Length::points(10.0));
        tx.edit::<Responsive>(leaf).container_rules(Some(ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::max_width(479), RowPatch::new().width_px(600.0)),
            ContainerRule::new(ContainerQuery::min_width(480), RowPatch::new().width_px(40.0)),
        ])));
        tx.set_children(container, &[leaf]);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
        (container, leaf)
    };
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VIEWPORT));
    let width = |id| layout.layout_of(id).expect("laid out").width;
    assert_eq!(
        width(container),
        0.0,
        "[INV:container-query-cycle-free-single-pass] inline-size containment must ignore content width"
    );
    assert_eq!(width(leaf), 600.0, "[INV:container-query-cycle-free-single-pass] narrow rule applies");
    assert!(
        !layout.compute_layout(&store, NodeId::ROOT, VIEWPORT),
        "[INV:container-query-cycle-free-single-pass] a converged tree must not need a second pass"
    );
}

/// Allocations of a SplitPane-style container-only resize (column width edited through the store
/// at a fixed viewport) on a 202-node card grid, after warm-up.
fn container_only_resize_allocs(containers: bool, leaves: Leaves) -> Vec<usize> {
    let mut h = Harness::default();
    let grid = build_card_grid(&mut h, 50, 3, containers, leaves);
    let widths = [450.0, 500.0, 480.5, 479.5];
    let round = |h: &mut Harness| -> Vec<usize> {
        widths
            .iter()
            .map(|&w| count_allocs(|| resize_column(h, &grid, w)).1)
            .collect()
    };
    for _ in 0..3 {
        round(&mut h);
    }
    round(&mut h)
}

/// Enforces [INV:container-query-zero-alloc-layout]: measured, not name-matched. Query machinery
/// (containment + rule evaluation + cache keys + memo) adds zero allocations to a container-only
/// resize over the same tree without queries, flipping rules allocate like their unqueried twin,
/// and clean frames allocate nothing. (`nve-layout`'s `container_query_zero_alloc` covers the
/// full stimulus x fixture matrix.)
#[test]
fn container_query_layout_adds_zero_allocations() {
    counting_alloc::assert_counts_only_this_thread();
    let plain = container_only_resize_allocs(false, Leaves::Unqueried);
    assert_eq!(
        container_only_resize_allocs(true, Leaves::Identical),
        plain,
        "[INV:container-query-zero-alloc-layout] query machinery must add zero allocations"
    );
    assert_eq!(
        container_only_resize_allocs(true, Leaves::Flipping),
        container_only_resize_allocs(true, Leaves::Unqueried),
        "[INV:container-query-zero-alloc-layout] flipping rules must allocate like their twin"
    );

    let mut h = Harness::default();
    build_card_grid(&mut h, 50, 3, true, Leaves::Flipping);
    h.relayout(Viewport { width: 959.0, ..VIEWPORT });
    let (_, clean) = count_allocs(|| {
        for _ in 0..100 {
            assert!(!h.relayout(Viewport { width: 959.0, ..VIEWPORT }));
        }
    });
    assert_eq!(clean, 0, "[INV:container-query-zero-alloc-layout] clean frames must not allocate");
}

/// Enforces [INV:single-style-cascade]: every scene consumer (paint, stacking, hit-testing,
/// semantics, cursor) reads one `base -> @media -> @container -> state` cascade through
/// `StyleCascade`; nothing overlays state rules by hand, which is how responsive patches went
/// missing from stacking and hit-testing.
#[test]
fn state_rules_are_overlaid_only_by_the_style_cascade() {
    const ALLOWED: &[&str] = &[
        // Definition and its state-only resolvers.
        "packages/core/tables/src/interaction.rs",
        // The one cascade.
        "packages/core/layout/src/scene/style_cascade.rs",
        // Inline paragraph runs compile responsive patches first, then state, per run.
        "packages/core/layout/src/paragraph/compile.rs",
    ];
    let idx = repo_index();
    let mut offenders = Vec::new();
    for rel in idx.rs_files_under("packages") {
        if ALLOWED.contains(&rel.as_str()) || rel.contains("/tests/") || rel.ends_with("_tests.rs") {
            continue;
        }
        let Some(src) = idx.read_text(&rel) else { continue };
        if src.contains("visit_state_rules_in_cascade(") {
            offenders.push(rel);
        }
    }
    assert!(
        offenders.is_empty(),
        "[INV:single-style-cascade] overlay state rules through `StyleCascade` (LaidOutScene::style_cascade), not by hand: {offenders:?}"
    );
}
