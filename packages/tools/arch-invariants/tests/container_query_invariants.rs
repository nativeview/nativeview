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
/// cursor, scroll extents, scroll anchoring, focus traversal, semantics) reads one
/// `base -> @media -> @container -> state` cascade through `StyleCascade` (or a
/// `SemanticStyleOracle`): nothing reads `StateRules` resources by hand, and no scene consumer
/// reads the base-only `display` helpers, which is how responsive patches went missing from
/// stacking, hit-testing, scrolling and focus.
#[test]
fn scene_consumers_read_style_only_through_the_cascade() {
    /// Files that may read `StateRules` resources directly.
    const STATE_RULES_READERS: &[&str] = &[
        // Definition and its state-only resolvers.
        "packages/core/tables/src/interaction.rs",
        "packages/core/tables/src/lib.rs",
        // The one cascade.
        "packages/core/layout/src/scene/style_cascade.rs",
        // Inline paragraph runs compile responsive patches first, then state, per run.
        "packages/core/layout/src/paragraph/compile.rs",
        // Emits state rules as CSS; the browser runs the cascade.
        "packages/backends/web/src/stylesheet.rs",
    ];
    /// Scene consumers: base-only `display` reads are forbidden here.
    const SCENE_CONSUMERS: &[&str] = &[
        "packages/core/layout/src/scene/",
        "packages/core/engine/src/",
        "packages/backends/headless/src/",
        "packages/backends/skia/src/",
        "hosts/skia-shell/src/",
    ];
    const BASE_DISPLAY_READS: &[&str] =
        &["is_node_display_none(", "is_subtree_display_none(", "is_display_contents("];
    let is_test = |rel: &str| rel.contains("/tests/") || rel.ends_with("tests.rs");
    // A free-function call: not a method (`.name(` / `SemanticStyleOracle::name(`), definition
    // (`fn name(`) or longer ident.
    let calls_free_fn = |src: &str, name: &str| {
        src.match_indices(name).any(|(at, _)| {
            let head = &src[..at];
            let prev = head.chars().next_back();
            !prev.is_some_and(|c| c == '.' || c == '_' || c.is_alphanumeric())
                && !head.ends_with("fn ")
                && !head.ends_with("SemanticStyleOracle::")
        })
    };
    /// Audited hand reads of base `Layout` / `Visual` rows in scene consumers, as an exact
    /// ratchet (a new read fails; a removed one must lower its count). Each either seeds a cascade
    /// fold, or is a known bypass tracked in `docs/BACKLOG.md`.
    const BASE_STYLE_ROW_READS: &[(&str, usize)] = &[
        // Seeds every bypass-free fold: `EffectiveBox::base`, `stacking_style`, oracle visibility.
        ("packages/core/layout/src/scene/style_cascade.rs", 3),
        // Sticky position + insets: base row, then one cascade visit.
        ("packages/core/layout/src/scene/hit_test.rs", 1),
        // `layout_snapshot_of`: the base snapshot callers fold patches onto.
        ("packages/core/layout/src/scene/snapshot.rs", 1),
        // Background fill: cascade visit first, base row only when no patch set it.
        ("packages/backends/skia/src/display_list.rs", 1),
        // Resource-change invalidation (which chunks reference a changed resource), not styling.
        ("packages/backends/skia/src/retained/sync_dirty.rs", 1),
        // BACKLOG (base-row style bypasses): box shadows, paragraph insets, overlay insets,
        // scroll-axis overflow, text-input padding.
        ("packages/backends/skia/src/oracle_display_list.rs", 1),
        ("packages/backends/skia/src/retained/emit.rs", 1),
        ("packages/backends/skia/src/retained/paragraph_arena.rs", 1),
        ("packages/core/layout/src/scene/hit_test_helpers.rs", 2),
        ("packages/core/layout/src/scene/overlay_scene.rs", 1),
        ("packages/core/layout/src/scene/scroll.rs", 1),
        ("packages/backends/skia/src/text_input.rs", 1),
    ];
    const BASE_ROW_READS: &[&str] = &[
        "try_row::<Layout>",
        "try_row::<NveLayout>",
        "try_row::<LayoutTable>",
        "try_row::<Visual>",
    ];
    let idx = repo_index();
    let mut offenders = Vec::new();
    for root in ["packages", "hosts"] {
        for rel in idx.rs_files_under(root) {
            if is_test(&rel) {
                continue;
            }
            let Some(src) = idx.read_text(&rel) else { continue };
            if !STATE_RULES_READERS.contains(&rel.as_str())
                && (src.contains("resource::<StateRules>") || src.contains("visit_state_rules_in_cascade("))
            {
                offenders.push(format!("{rel}: reads StateRules by hand"));
            }
            if SCENE_CONSUMERS.iter().any(|dir| rel.starts_with(dir)) {
                let reads: usize = BASE_ROW_READS.iter().map(|r| src.matches(r).count()).sum();
                let audited = BASE_STYLE_ROW_READS
                    .iter()
                    .find(|(path, _)| *path == rel)
                    .map_or(0, |&(_, n)| n);
                if reads != audited {
                    offenders.push(format!(
                        "{rel}: {reads} base Layout/Visual row reads, audited {audited} (route new reads through the cascade; lower the count when one is removed)"
                    ));
                }
                for name in BASE_DISPLAY_READS {
                    if calls_free_fn(&src, name) {
                        offenders.push(format!("{rel}: base-only `{name}..)`"));
                    }
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "[INV:single-style-cascade] read style through `StyleCascade` (LaidOutScene::style_cascade) or a `SemanticStyleOracle`: {offenders:?}"
    );
}
