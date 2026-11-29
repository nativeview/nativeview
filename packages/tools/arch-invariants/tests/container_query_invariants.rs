//! Architectural invariant guards for CSS `@container` queries:
//! - `[INV:container-query-cycle-free-single-pass]`
//! - `[INV:container-query-zero-alloc-layout]`

use nve_arch_invariants::repo_index;
use nve_engine::Viewport;
use nve_layout::TaffyStoreLayout;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, RowPatch};
use nve_tables::StylePatchExt;
use nve_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nve_tables::tables::{
    AlignItems, ContainerType, FlexDirection, Layout, Responsive, core_realization_order,
};

const VP: Viewport = Viewport {
    width: 1000.0,
    height: 800.0,
    scale_factor: 1.0,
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
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let width = |id| layout.layout_of(id).expect("laid out").width;
    assert_eq!(
        width(container),
        0.0,
        "[INV:container-query-cycle-free-single-pass] inline-size containment must ignore content width"
    );
    assert_eq!(width(leaf), 600.0, "[INV:container-query-cycle-free-single-pass] narrow rule applies");
    assert!(
        !layout.compute_layout(&store, NodeId::ROOT, VP),
        "[INV:container-query-cycle-free-single-pass] a converged tree must not need a second pass"
    );
}

/// Enforces [INV:container-query-zero-alloc-layout]: the `CountingAlloc` guard comparing
/// container-query relayout against Taffy's own allocation baseline stays active, and the
/// query hot path never formats, collects, or boxes.
#[test]
fn container_query_layout_hot_path_stays_allocation_free() {
    let idx = repo_index();
    let guard = idx
        .read_text("packages/core/layout/tests/container_query_zero_alloc.rs")
        .expect("read container_query_zero_alloc.rs");
    for needle in [
        "fn container_resize_relayout_adds_zero_allocations",
        "container queries must add zero allocations over Taffy's own per-pass scratch",
        "clean container-query frames allocated",
    ] {
        assert!(
            guard.contains(needle),
            "[INV:container-query-zero-alloc-layout] container_query_zero_alloc.rs must keep `{needle}`"
        );
    }
    assert!(
        !guard.contains("#[ignore]"),
        "[INV:container-query-zero-alloc-layout] the zero-alloc guard must not be ignored"
    );
    for hot in [
        "packages/core/layout/src/taffy_store/container_layout.rs",
        "packages/core/layout/src/taffy_store/responsive.rs",
    ] {
        let src = idx.read_text(hot).expect("read hot path");
        for forbidden in ["format!(", ".collect", "Box::new(", ".to_string()", "vec!["] {
            assert!(
                !src.contains(forbidden),
                "[INV:container-query-zero-alloc-layout] {hot} must not allocate via `{forbidden}`"
            );
        }
    }
}
