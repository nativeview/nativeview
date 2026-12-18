//! Style memoization and stylesheet registration have separate allocation contracts.
//! A new rule shares one class allocation with the registration set. Resolving a twin
//! returns the same applied style without allocating even on its first use.

use std::rc::Rc;
use nativeview_backend_web::{StyleSheetCache, WebTableRegistry};
use nativeview_backend_web::state_css::format_cursor_rule;
use nativeview_tables::CursorKind;
use nativeview_tables::tables::{Interaction, Visual};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

use nativeview_test_support::count_allocs;

const PROBES: u32 = 8;

fn rgb(i: u32) -> Rgba {
    Rgba::rgb((i % 251) as u8, (i / 251 % 251) as u8, 7)
}

#[test]
fn counting_alloc_observes_allocations_on_this_thread_only() {
    nativeview_test_support::assert_counts_only_this_thread();
}

/// Per-probe `(new rule, known twin)` allocation counts after `prior` distinct rules.
fn registration_costs(prior: u32) -> Vec<(usize, usize)> {
    let mut store = NodeStore::new();
    let (prior_nodes, probes) = {
        let mut tx = store.tx();
        let styled = |tx: &mut nativeview_store::Transaction<'_>, color: Rgba| {
            let n = tx.create();
            tx.edit::<Visual>(n).background(color);
            n
        };
        let prior_nodes: Vec<NodeId> = (0..prior).map(|i| styled(&mut tx, rgb(i))).collect();
        let probes: Vec<(NodeId, NodeId)> = (0..PROBES)
            .map(|k| {
                let color = Rgba::rgb(3, k as u8, 250);
                (styled(&mut tx, color), styled(&mut tx, color))
            })
            .collect();
        tx.commit_into(&mut ChangeSet::default());
        (prior_nodes, probes)
    };
    let mut cache = StyleSheetCache::new();
    let systems = WebTableRegistry::new();
    for &n in &prior_nodes {
        let _ = cache.resolve_node(&store, n, &systems);
    }
    assert_eq!(cache.rule_count(), prior as usize);
    probes
        .iter()
        .map(|&(fresh, twin)| {
            let ((), new_rule) = count_allocs(|| drop(cache.resolve_node(&store, fresh, &systems)));
            let ((), hit) = count_allocs(|| drop(cache.resolve_node(&store, twin, &systems)));
            assert_eq!(hit, 0, "a sibling hit allocated after {prior} rules");
            // Force an independent memo miss with the same structural CSS to isolate
            // the incremental cost of admitting a new rule to the existing sheet.
            cache.set_id_scope(Some(format!("probe-{}", twin.raw())));
            let ((), known) = count_allocs(|| drop(cache.resolve_node(&store, twin, &systems)));
            (new_rule, known)
        })
        .collect()
}

#[test]
fn registering_a_new_structural_rule_costs_fixed_allocations_independent_of_cache_size() {
    let small = registration_costs(10);
    let large = registration_costs(1_000);
    let overhead = |costs: &[(usize, usize)]| -> (usize, usize) {
        let per: Vec<usize> = costs.iter().map(|&(new, known)| new - known).collect();
        (*per.iter().min().unwrap(), *per.iter().max().unwrap())
    };
    let (small_min, small_max) = overhead(&small);
    let (large_min, large_max) = overhead(&large);
    // Known twins resolve identically regardless of cache size.
    assert_eq!(
        small.iter().map(|c| c.1).collect::<Vec<_>>(),
        large.iter().map(|c| c.1).collect::<Vec<_>>()
    );
    // Steady state: exactly ONE shared `Rc<str>` class allocation (declarations are moved in,
    // never re-cloned); amortized `Vec`/set growth may add one more on a doubling boundary.
    assert_eq!(
        (small_min, large_min),
        (1, 1),
        "small={small:?} large={large:?}"
    );
    assert!(
        small_max <= 2 && large_max <= 2,
        "small={small:?} large={large:?}"
    );
}

#[test]
fn known_cursor_class_registers_with_zero_allocations() {
    let mut store = NodeStore::new();
    let (first, twin, auto_node) = {
        let mut tx = store.tx();
        let mut with_cursor = |cursor| {
            let n = tx.create();
            tx.edit::<Interaction>(n).cursor(cursor);
            n
        };
        let nodes = (
            with_cursor(CursorKind::Pointer),
            with_cursor(CursorKind::Pointer),
            with_cursor(CursorKind::Auto),
        );
        tx.commit_into(&mut ChangeSet::default());
        nodes
    };
    let mut cache = StyleSheetCache::new();
    let systems = WebTableRegistry::new();
    let ((), first_cost) = count_allocs(|| drop(cache.resolve_node(&store, first, &systems)));
    let rules = cache.rule_count();
    let Some((cls, _)) = format_cursor_rule(CursorKind::Pointer) else {
        unreachable!("Pointer has a cursor rule");
    };
    assert!(cache.knows_structural(cls));

    let first = cache.resolve_node(&store, first, &systems);
    let (twin_style, twin_cost) = count_allocs(|| cache.resolve_node(&store, twin, &systems));
    assert!(first_cost > 0);
    assert_eq!(twin_cost, 0);
    assert!(Rc::ptr_eq(&first, &twin_style));
    let auto = cache.resolve_node(&store, auto_node, &systems);
    assert!(!Rc::ptr_eq(&first, &auto));
    assert_eq!(first.classes, format!("{} {cls}", auto.classes));
    assert_eq!(cache.rule_count(), rules);
}
