//! Architectural invariant guards for CSS `@container` queries and the scene style cascade:
//! - `[INV:container-query-cycle-free-single-pass]`
//! - `[INV:container-query-zero-alloc-layout]`
//! - `[INV:single-style-cascade]`

nativeview_test_support::install_counting_allocator!();
#[path = "../../../core/layout/tests/support/cq_harness.rs"]
mod cq_harness;

use nativeview_test_support::count_allocs;
use cq_harness::{Harness, Leaves, VIEWPORT, build_card_grid, resize_column};
use nativeview_arch_invariants::repo_index;
use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, ContainerType, FlexDirection, Layout, Responsive, core_realization_order,
};

/// Enforces [INV:container-query-cycle-free-single-pass]: a query container's queried size never
/// depends on the descendants that query it (CSS Containment 3 size containment), so a
/// self-sizing descendant that would flip the breakpoint it depends on converges in one pass.
#[test]
fn container_queries_resolve_in_one_cycle_free_pass() {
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
        tx.edit::<Responsive>(leaf).style_rules(Some(&StyleRules::new(vec![
            StyleRule::container(ContainerQuery::max_width(479), RowPatch::new().width_px(600.0)),
            StyleRule::container(ContainerQuery::min_width(480), RowPatch::new().width_px(40.0)),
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
/// and clean frames allocate nothing. (`nativeview-layout`'s `container_query_zero_alloc` covers the
/// full stimulus x fixture matrix.)
#[test]
fn container_query_layout_adds_zero_allocations() {
    nativeview_test_support::assert_counts_only_this_thread();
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
    /// Files that may read `StyleRules` resources directly.
    const STYLE_RULES_READERS: &[&str] = &[
        // Definition, lookup helper, and `@container` display-switch predicate.
        "packages/core/tables/src/interaction.rs",
        "packages/core/tables/src/media.rs",
        "packages/core/tables/src/tables/resources/rules/codec.rs",
        "packages/core/tables/src/lib.rs",
    ];
    /// Scene consumers: base-only `display` reads are forbidden here.
    const SCENE_CONSUMERS: &[&str] = &[
        "packages/core/compositor/src/",
        "packages/core/layout/src/scene/",
        "packages/core/engine/src/",
        "packages/backends/headless/src/",
        "packages/backends/skia/src/",
        "packages/backends/skia-desktop/src/",
        "hosts/skia-shell/src/",
    ];
    /// `SemanticStyleOracle` default static fallback definition (moved from `core/tables` to
    /// `core/engine` in `432366520d`): the only scene-consumer file allowed to call the static
    /// base-only display helpers directly.
    const ORACLE_DEFAULT_DISPLAY_READERS: &[&str] = &[
        "packages/core/engine/src/semantics/mod.rs",
    ];
    const BASE_DISPLAY_READS: &[&str] = &[
        "is_node_display_none(",
        "is_subtree_display_none(",
        "is_display_contents(",
        "generates_box(",
        "box_visual(",
        "node_clips_overflow(",
        "paint_of_box(",
    ];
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
        // Seeds every bypass-free fold inside `StyleCascade` (split into `style_cascade/`).
        ("packages/core/layout/src/scene/style_cascade/mod.rs", 9),
        ("packages/core/layout/src/scene/style_cascade/content_box.rs", 2),
        ("packages/core/layout/src/scene/style_cascade/borders.rs", 2),
        ("packages/core/layout/src/scene/style_cascade/effective_box.rs", 1),
        // `SemanticStyleOracle::visibility` default static fallback (moved in `432366520d`).
        ("packages/core/engine/src/semantics/mod.rs", 1),
        // Sticky position + insets: base row, then one cascade visit.
        ("packages/core/layout/src/scene/hit/mod.rs", 1),
        // `layout_snapshot_of` / `visual_snapshot_of`: base snapshots callers fold patches onto.
        ("packages/core/layout/src/scene/snapshot.rs", 2),
        // Background fill: cascade visit first, base row only when no patch set it (`effective_background_fill_res`).
        ("packages/core/layout/src/scene/interaction.rs", 1),
    ];
    // Matches both unqualified and path-qualified `row::<T>` / `try_row::<T>` reads of base
    // `Layout` / `Visual` tables (e.g. `try_row::<nativeview_tables::tables::Layout>`).
    let count_base_style_row_reads = |src: &str| -> usize {
        src.match_indices("row::<")
            .filter(|&(at, _)| {
                let tail = &src[at + "row::<".len()..];
                let Some(end) = tail.find('>') else {
                    return false;
                };
                let ty = tail[..end].trim();
                let leaf = ty.rsplit("::").next().unwrap_or(ty).trim();
                matches!(leaf, "Layout" | "NvLayout" | "LayoutTable" | "Visual")
            })
            .count()
    };
    let idx = repo_index();
    let mut offenders = Vec::new();
    for root in ["packages", "hosts"] {
        for rel in idx.rs_files_under(root) {
            if idx.is_test_tooling(&rel) {
                continue;
            }
            let Some(src) = idx.read_text(&rel) else { continue };
            if !STYLE_RULES_READERS.contains(&rel.as_str())
                && src.contains("resource::<StyleRules>")
            {
                offenders.push(format!("{rel}: reads StyleRules by hand"));
            }
            if SCENE_CONSUMERS.iter().any(|dir| rel.starts_with(dir)) {
                let reads = count_base_style_row_reads(&src);
                let audited = BASE_STYLE_ROW_READS
                    .iter()
                    .find(|(path, _)| *path == rel)
                    .map_or(0, |&(_, n)| n);
                if reads != audited {
                    offenders.push(format!(
                        "{rel}: {reads} base Layout/Visual row reads, audited {audited} (route new reads through the cascade; lower the count when one is removed)"
                    ));
                }
                if !ORACLE_DEFAULT_DISPLAY_READERS.contains(&rel.as_str()) {
                    for name in BASE_DISPLAY_READS {
                        if calls_free_fn(&src, name) {
                            offenders.push(format!("{rel}: base-only `{name}..)`"));
                        }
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
