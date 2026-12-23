//! Live-DOM structural rule admission ([`crate::StyleSheetCache::live`]): only classes shared by
//! two live nodes enter the sheet; per-instance declarations stay inline.

use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Layout, Position, Responsive, register_core_tables};
use nativeview_tables::{RowPatch, StylePatchExt};

use crate::StyleSheetCache;
use crate::table_system::WebTableRegistry;

fn setup() -> (NodeStore, ChangeSet, WebTableRegistry) {
    register_core_tables();
    (NodeStore::new(), ChangeSet::default(), WebTableRegistry::new())
}

/// Mounts `n` absolutely positioned cells at `top = base + i * 34` under the root.
fn mount_cells(store: &mut NodeStore, changes: &mut ChangeSet, base: f32, n: usize) -> Vec<NodeId> {
    let mut tx = store.tx();
    let cells: Vec<NodeId> = (0..n).map(|_| tx.create()).collect();
    for (i, &c) in cells.iter().enumerate() {
        tx.edit::<Layout>(c)
            .position(Position::Absolute)
            .inset_top(Length::points(base + 34.0 * i as f32))
            .width(Length::points(104.0))
            .height(Length::points(34.0));
    }
    tx.set_children(NodeId::ROOT, &cells);
    tx.commit_into(changes);
    cells
}

fn unmount(store: &mut NodeStore, changes: &mut ChangeSet, cells: &[NodeId]) {
    let mut tx = store.tx();
    for &c in cells {
        tx.remove(c);
    }
    tx.commit_into(changes);
}

#[test]
fn per_instance_cell_positions_stay_inline_across_virtualized_scrolling() {
    let (mut store, mut changes, registry) = setup();
    let mut sheet = StyleSheetCache::live();
    // Keyed virtualization: every scroll step unmounts the window and mounts fresh nodes at new,
    // never-before-seen positions; scrolling back revisits earlier positions on new nodes.
    let mut window = Vec::new();
    for step in (0..40).chain((0..40).rev()) {
        unmount(&mut store, &mut changes, &window);
        window = mount_cells(&mut store, &mut changes, 340.0 * step as f32, 10);
        for &c in &window {
            // Warm + element sync resolve the same node twice per commit.
            let _ = sheet.resolve_node(&store, c, &registry);
            let res = sheet.resolve_node(&store, c, &registry);
            assert!(res.inline_fallback.contains("top:"), "unshared cell position must stay inline");
            assert!(!res.classes.contains(" n"), "no structural class for an unshared style: {}", res.classes);
        }
    }
    assert_eq!(sheet.rule_count(), 0, "800 unique cell positions must not enter the stylesheet");
}

#[test]
fn single_node_size_churn_stays_inline() {
    let (mut store, mut changes, registry) = setup();
    let mut sheet = StyleSheetCache::live();
    let spacer = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    // Includes revisited heights (scrolling back and forth) on the same node.
    for step in (0..50u32).chain(0..50) {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(34.0 * (step as f32 + 1.0)));
        tx.commit_into(&mut changes);
        let res = sheet.resolve_node(&store, spacer, &registry);
        assert!(res.inline_fallback.contains("height:"));
    }
    assert_eq!(sheet.rule_count(), 0);
}

#[test]
fn style_shared_by_two_live_nodes_enters_the_sheet_once() {
    let (mut store, mut changes, registry) = setup();
    let mut sheet = StyleSheetCache::live();
    let rows = {
        let mut tx = store.tx();
        let rows: Vec<NodeId> = (0..50).map(|_| tx.create()).collect();
        for &r in &rows {
            tx.edit::<Layout>(r).height(Length::points(48.0)).padding_left(Length::points(12.0));
        }
        tx.set_children(NodeId::ROOT, &rows);
        tx.commit_into(&mut changes);
        rows
    };
    let results: Vec<_> = rows.iter().map(|&r| sheet.resolve_node(&store, r, &registry)).collect();
    assert!(results[0].inline_fallback.contains("height:48px"), "first holder is not shared yet");
    for res in &results[1..] {
        assert!(res.inline_fallback.is_empty(), "shared rows use the class");
        assert!(res.classes.split(' ').any(|t| t.starts_with('n') && t.len() > 2));
    }
    assert_eq!(sheet.rule_count(), 1, "50 identical rows share exactly one rule");
    // The first holder picks up the admitted class on its next resolve.
    let again = sheet.resolve_node(&store, rows[0], &registry);
    assert!(again.inline_fallback.is_empty());
    assert_eq!(again.classes, results[1].classes);
}

#[test]
fn unmounted_holder_does_not_admit_a_revisited_style() {
    let (mut store, mut changes, registry) = setup();
    let mut sheet = StyleSheetCache::live();
    let first = mount_cells(&mut store, &mut changes, 0.0, 1);
    let _ = sheet.resolve_node(&store, first[0], &registry);
    unmount(&mut store, &mut changes, &first);
    let revisit = mount_cells(&mut store, &mut changes, 0.0, 1);
    let res = sheet.resolve_node(&store, revisit[0], &registry);
    assert!(res.inline_fallback.contains("top:"), "{}", res.inline_fallback);
    assert_eq!(sheet.rule_count(), 0);
}

#[test]
fn nodes_with_state_rules_always_keep_their_structural_class() {
    let (mut store, mut changes, registry) = setup();
    let mut sheet = StyleSheetCache::live();
    let cells = mount_cells(&mut store, &mut changes, 0.0, 1);
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(cells[0]).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            RowPatch::new().opacity(0.5),
        )])));
        tx.commit_into(&mut changes);
    }
    let res = sheet.resolve_node(&store, cells[0], &registry);
    // Inline declarations would outrank the `:hover` layer.
    assert!(!res.inline_fallback.contains("top:"), "{}", res.inline_fallback);
    assert!(sheet.rule_count() >= 1);
}

#[test]
fn ssr_sheet_admits_every_class() {
    let (mut store, mut changes, registry) = setup();
    let mut sheet = StyleSheetCache::new();
    let cells = mount_cells(&mut store, &mut changes, 0.0, 5);
    for &c in &cells {
        let res = sheet.resolve_node(&store, c, &registry);
        assert!(res.inline_fallback.is_empty(), "SSR output never relies on inline style");
    }
    assert_eq!(sheet.rule_count(), 5);
}
