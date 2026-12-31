//! `SceneDelta::record` allocates nothing once capacities warm, on every `box_kinds` path:
//! relayouts that keep every kind, responsive-epoch frames that flip every leaf (the `Responsive`
//! row-owner pass), and commits touching rows. Layout runs outside the measured window (Taffy's
//! flexbox pass allocates its per-container item vectors upstream).

use std::hint::black_box;

use nativeview_abi::{NV_BOX_KIND_BOX, NV_BOX_KIND_NONE, NvLayoutRect};
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Display, FlexDirection, Interaction, Layout, Overlay, OverlayFlags,
    OverlayLayer, Position, Responsive, TextContent, Typography, register_core_tables,
};
use nativeview_test_support::count_allocs;

use super::{SceneDelta, same_bits};
use crate::state::layout_rect_to_abi;

#[allow(dead_code)]
#[path = "../../../tests/box_kinds_tree/fill.rs"]
mod fill;
use fill::{fill, viewport, Gate, NARROW, WIDE};
mod inherited;

nativeview_test_support::install_counting_allocator!();

struct Fixture {
    store: NodeStore,
    scene: LaidOutScene<DynLayoutEngine>,
    delta: SceneDelta,
    /// The last commit's changes.
    changes: ChangeSet,
    /// A frame without a commit (resizes).
    no_changes: ChangeSet,
    leaf: NodeId,
}

impl Fixture {
    fn new(gate: Gate) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let leaf = {
            let mut tx = store.tx();
            let leaf = fill(&mut tx, 20, 50, gate);
            tx.commit_into(&mut changes);
            leaf
        };
        let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
        scene.set_viewport(viewport(NARROW));
        let _ = scene.commit_frame(&store, &changes);
        let mut delta = SceneDelta::default();
        delta.record(&store, &changes, &scene, true);
        Self { store, scene, delta, changes, no_changes: ChangeSet::default(), leaf }
    }

    /// Lays out at `width` (unmeasured), then returns the allocations of recording the frame.
    fn resize_allocs(&mut self, width: f32) -> usize {
        self.scene.set_viewport(viewport(width));
        assert!(self.scene.recompute_layout(&self.store), "the resize relayouts");
        let (store, scene, changes) = (&self.store, &self.scene, &self.no_changes);
        count_allocs(|| self.delta.record(store, changes, scene, true)).1
    }

    /// Commits a `display` toggle of the first leaf (unmeasured), then returns the allocations
    /// of recording the frame.
    fn touch_allocs(&mut self, display: Display) -> usize {
        let leaf = self.leaf;
        self.commit_allocs(|tx| { tx.edit::<Layout>(leaf).display(display); })
    }

    /// Commits `edit` (unmeasured), then returns the allocations of recording the frame.
    fn commit_allocs(&mut self, edit: impl FnOnce(&mut Transaction<'_>)) -> usize {
        let mut tx = self.store.tx();
        edit(&mut tx);
        tx.commit_into(&mut self.changes);
        let laid_out = self.scene.commit_frame(&self.store, &self.changes).layout_ran;
        let (store, scene, changes) = (&self.store, &self.scene, &self.changes);
        count_allocs(|| self.delta.record(store, changes, scene, laid_out)).1
    }

    fn kind(&self) -> u8 {
        self.delta.box_kinds[self.leaf.index()]
    }
}

#[test]
fn record_is_allocation_free_on_every_box_kind_path() {
    let (_, probe) = count_allocs(|| black_box(Vec::<u64>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations on this thread");

    for gate in [Gate::None, Gate::Stable, Gate::Flip] {
        let mut f = Fixture::new(gate);
        for _ in 0..3 {
            f.resize_allocs(WIDE);
            f.resize_allocs(NARROW);
            f.touch_allocs(Display::None);
            f.touch_allocs(Display::Flex);
        }
        let mut allocs = 0;
        for _ in 0..4 {
            allocs += f.resize_allocs(WIDE);
            let wide = if gate == Gate::Flip { NV_BOX_KIND_NONE } else { NV_BOX_KIND_BOX };
            assert_eq!(f.kind(), wide, "{gate:?}");
            if gate == Gate::Flip {
                assert!(f.delta.dirty.len() >= 1000, "{gate:?}: every leaf flipped: {}", f.delta.dirty.len());
            }
            allocs += f.resize_allocs(NARROW);
            assert_eq!(f.kind(), NV_BOX_KIND_BOX, "{gate:?}");
            allocs += f.touch_allocs(Display::None);
            assert_eq!(f.kind(), NV_BOX_KIND_NONE, "{gate:?}");
            allocs += f.touch_allocs(Display::Flex);
            assert_eq!(f.kind(), NV_BOX_KIND_BOX, "{gate:?}");
        }
        assert_eq!(allocs, 0, "{gate:?}: SceneDelta::record allocated");
    }
}

/// Full `1..cap` reference oracle mirroring `SceneDelta::record` without incremental rect skipping.
#[allow(clippy::too_many_arguments)]
fn assert_delta_parity(
    inc: &mut SceneDelta,
    oracle: &mut SceneDelta,
    store: &NodeStore,
    changes: &ChangeSet,
    scene: &LaidOutScene<DynLayoutEngine>,
    laid_out: bool,
    expect_incremental: bool,
    label: &str,
) {
    let before = inc.incremental_rect_passes;
    inc.record(store, changes, scene, laid_out);
    if expect_incremental {
        assert_eq!(
            inc.incremental_rect_passes,
            before + 1,
            "{label}: expected O(changed) incremental rect pass"
        );
    }

    // Force the oracle to always perform the full `1..cap` scan while keeping its own prior
    // `locals` so `moved` matches exact frame-over-frame diffs.
    oracle.rects_hydrated = false;
    oracle.record(store, changes, scene, laid_out);

    assert_eq!(inc.rects.len(), oracle.rects.len(), "{label}: rects len");
    for (i, (a, b)) in inc.rects.iter().zip(&oracle.rects).enumerate() {
        assert!(same_bits(a, b), "{label}: rects[{i}] mismatch inc={a:?} oracle={b:?}");
    }
    assert_eq!(inc.locals.len(), oracle.locals.len(), "{label}: locals len");
    for (i, (a, b)) in inc.locals.iter().zip(&oracle.locals).enumerate() {
        assert!(same_bits(a, b), "{label}: locals[{i}] mismatch inc={a:?} oracle={b:?}");
    }
    assert_eq!(inc.box_kinds, oracle.box_kinds, "{label}: box_kinds mismatch");
    assert_eq!(inc.dirty, oracle.dirty, "{label}: dirty mismatch");
    assert_eq!(inc.removed, oracle.removed, "{label}: removed mismatch");

    let mut inc_moved = inc.moved.clone();
    inc_moved.sort_unstable();
    let dedup_len = {
        let mut d = inc_moved.clone();
        d.dedup();
        d.len()
    };
    assert_eq!(inc_moved.len(), dedup_len, "{label}: duplicate entries in moved");
    let mut oracle_moved = oracle.moved.clone();
    oracle_moved.sort_unstable();
    assert_eq!(inc_moved, oracle_moved, "{label}: moved mismatch");

    // Cross-check `rects[idx]` directly against `scene.layout_of`.
    if laid_out {
        for (idx, rect) in inc.rects.iter().enumerate().take(store.capacity()).skip(1) {
            let id = store.id_at(idx).filter(|&nid| !store.is_inline(nid));
            let want = id.and_then(|n| scene.layout_of(n).map(layout_rect_to_abi)).unwrap_or_default();
            assert!(
                same_bits(rect, &want),
                "{label}: rects[{idx}] differs from layout_of ({rect:?} vs {want:?})",
            );
        }
    }
}

#[test]
fn incremental_scene_delta_matches_full_scan_oracle_across_all_transitions() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (top_spacer, parent_box, in_flow_child, oof_child, overlay, leaf_to_remove, detached_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);

        let top_spacer = tx.create();
        tx.edit::<Layout>(top_spacer)
            .width(Length::points(200.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);

        let parent_box = tx.create();
        tx.edit::<Layout>(parent_box)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);

        let in_flow_child = tx.create();
        tx.edit::<Layout>(in_flow_child)
            .width(Length::points(100.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);

        // OOF child anchored to ROOT (because parent_box is static): when parent_box moves,
        // oof_child's absolute rect stays fixed while its parent-relative `local` shifts!
        let oof_child = tx.create();
        tx.edit::<Layout>(oof_child)
            .position(Position::Absolute)
            .inset_left(Length::points(12.0))
            .inset_top(Length::points(15.0))
            .width(Length::points(24.0))
            .height(Length::points(24.0));

        let overlay = tx.create();
        tx.edit::<Layout>(overlay)
            .width(Length::points(140.0))
            .height(Length::points(60.0))
            .inset_left(Length::points(50.0))
            .inset_top(Length::points(50.0));
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::empty());

        tx.set_children(parent_box, &[in_flow_child, oof_child, overlay]);

        let leaf_to_remove = tx.create();
        tx.edit::<Layout>(leaf_to_remove)
            .width(Length::points(90.0))
            .height(Length::points(25.0))
            .flex_shrink(0.0);

        let detached_box = tx.create();
        tx.edit::<Layout>(detached_box)
            .width(Length::points(70.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);
        let detached_child = tx.create();
        tx.edit::<Layout>(detached_child)
            .width(Length::points(30.0))
            .height(Length::points(10.0));
        tx.set_children(detached_box, &[detached_child]);

        tx.set_children(NodeId::ROOT, &[top_spacer, parent_box, leaf_to_remove, detached_box]);
        tx.commit_into(&mut changes);
        (top_spacer, parent_box, in_flow_child, oof_child, overlay, leaf_to_remove, detached_box)
    };

    let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
    scene.set_viewport(viewport(800.0));
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert!(laid);

    let mut inc = SceneDelta::default();
    let mut oracle = SceneDelta::default();
    // Initial hydration runs full pass.
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, false, "initial");

    // 1. Single leaf edit.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(in_flow_child).width(Length::points(145.0));
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert!(laid);
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, true, "single leaf edit");

    // 2. Parent move with in-flow + OOF children (growing top_spacer moves parent_box & in_flow_child
    //    while oof_child's absolute rect stays fixed -> oof_child's local shifts and joins `moved`!).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(top_spacer).height(Length::points(90.0));
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert!(laid);
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, true, "parent move + OOF child");
    assert!(
        inc.moved.contains(&(oof_child.index() as u32)),
        "OOF child whose parent moved must appear in moved"
    );

    // 3. Top-layer hoist & unhoist.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(overlay).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "top-layer hoist");

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(overlay).options(OverlayFlags::empty());
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "top-layer unhoist");

    // 4. Display:none toggle (hide & show).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(in_flow_child).display(Display::None);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "display:none hide");

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(in_flow_child).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "display:none show");

    // 5. Remove (without reuse), then create reusing freed slot, plus remove+reuse in same commit!
    {
        let mut tx = store.tx();
        tx.remove(leaf_to_remove);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "remove slot");
    assert_eq!(inc.rects[leaf_to_remove.index()], NvLayoutRect::default());

    let reused = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(55.0)).height(Length::points(22.0));
        tx.set_children(NodeId::ROOT, &[top_spacer, parent_box, n, detached_box]);
        tx.commit_into(&mut changes);
        n
    };
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "slot reuse");

    // Remove and reuse in the exact same transaction.
    {
        let mut tx = store.tx();
        tx.remove(reused);
        let n2 = tx.create();
        tx.edit::<Layout>(n2).width(Length::points(77.0)).height(Length::points(19.0));
        tx.set_children(NodeId::ROOT, &[top_spacer, parent_box, n2, detached_box]);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "same-tx remove+reuse");

    // 6. Detach live subtree without removal.
    {
        let mut tx = store.tx();
        tx.detach_child(detached_box);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "detach live subtree");

    // 7. Viewport resize + explicit `all_rects_changed` path (dead root).
    scene.set_viewport(viewport(420.0));
    let laid = scene.recompute_layout(&store);
    assert!(laid);
    let empty = ChangeSet::default();
    assert_delta_parity(&mut inc, &mut oracle, &store, &empty, &scene, true, true, "viewport resize");

    assert!(scene.layout_engine_mut().compute_layout(&store, NodeId::NULL, viewport(420.0)));
    assert!(scene.changed_rects().is_none());
    assert_delta_parity(&mut inc, &mut oracle, &store, &empty, &scene, true, false, "changed_rects None dead root");
}

#[test]
fn localized_scene_delta_record_is_zero_alloc_on_large_tree() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(1000.0))
            .height(Length::points(1000.0))
            .flex_direction(FlexDirection::Column);
        let mut panels = Vec::with_capacity(40);
        let mut leaf0 = NodeId::NULL;
        for p in 0..40 {
            let panel = tx.create();
            tx.edit::<Layout>(panel)
                .width(Length::points(500.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0)
                .container_type(ContainerType::Size);
            let mut leaves = Vec::with_capacity(50);
            for l in 0..50 {
                let leaf = tx.create();
                tx.edit::<Layout>(leaf)
                    .width(Length::points(8.0))
                    .height(Length::points(12.0))
                    .flex_shrink(0.0);
                if p == 0 && l == 0 {
                    leaf0 = leaf;
                }
                leaves.push(leaf);
            }
            tx.set_children(panel, &leaves);
            panels.push(panel);
        }
        tx.set_children(NodeId::ROOT, &panels);
        tx.commit_into(&mut changes);
        leaf0
    };
    let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
    scene.set_viewport(viewport(1000.0));
    let _ = scene.commit_frame(&store, &changes);
    let mut delta = SceneDelta::default();
    delta.record(&store, &changes, &scene, true);

    for i in 0..6u32 {
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(target).width(Length::points(if i % 2 == 0 { 12.0 } else { 8.0 }));
            tx.commit_into(&mut changes);
        }
        let laid = scene.commit_frame(&store, &changes).layout_ran;
        assert!(laid);
        let before_inc = delta.incremental_rect_passes;
        let (_, allocs) = count_allocs(|| delta.record(&store, &changes, &scene, true));
        assert_eq!(delta.incremental_rect_passes, before_inc + 1);
        if i >= 2 {
            assert_eq!(allocs, 0, "localized SceneDelta::record must allocate 0 bytes in steady state");
        }
    }
}

#[test]
fn focus_recovery_double_layout_and_reparent_under_detached_match_oracle() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut focus_grow = RowPatch::new();
    focus_grow.set(Typography::FONT_SIZE, 28.0f32);
    let focus_rules = StyleRules::new(vec![StyleRule::new(
        RulePredicate::state(InteractionState::FOCUS),
        focus_grow,
    )]);

    let (spacer, btn_a, btn_b, detached_host, live_sub, live_grandchild) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(600.0))
            .height(Length::points(500.0))
            .flex_direction(FlexDirection::Column);
        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(200.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);
        let btn_a = tx.create();
        tx.edit::<Layout>(btn_a)
            .width(Length::points(120.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(btn_a).focusable(true).tab_index(Some(0));

        let btn_b = tx.create();
        tx.edit::<Layout>(btn_b)
            .width(Length::points(120.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(btn_b).text("Recovered");
        tx.edit::<Typography>(btn_b).font_size(14.0);
        tx.edit::<Interaction>(btn_b)
            .focusable(true)
            .tab_index(Some(0));
        tx.edit::<Responsive>(btn_b).style_rules(Some(&focus_rules));

        let btn_c = tx.create();
        tx.edit::<Layout>(btn_c)
            .width(Length::points(120.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(btn_c).focusable(true).tab_index(Some(0));

        let detached_host = tx.create();
        tx.edit::<Layout>(detached_host)
            .width(Length::points(80.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);
        let detached_inner = tx.create();
        tx.edit::<Layout>(detached_inner)
            .width(Length::points(60.0))
            .height(Length::points(20.0));
        tx.set_children(detached_host, &[detached_inner]);

        let live_sub = tx.create();
        tx.edit::<Layout>(live_sub)
            .width(Length::points(100.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        let live_child = tx.create();
        tx.edit::<Layout>(live_child)
            .width(Length::points(80.0))
            .height(Length::points(20.0));
        let live_grandchild = tx.create();
        tx.edit::<Layout>(live_grandchild)
            .width(Length::points(40.0))
            .height(Length::points(10.0));
        tx.set_children(live_child, &[live_grandchild]);
        tx.set_children(live_sub, &[live_child]);

        tx.set_children(NodeId::ROOT, &[spacer, btn_a, btn_b, btn_c, detached_host, live_sub]);
        tx.commit_into(&mut changes);
        (spacer, btn_a, btn_b, detached_inner, live_sub, live_grandchild)
    };

    let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
    scene.set_viewport(viewport(600.0));
    assert!(scene.commit_frame(&store, &changes).layout_ran);
    let _ = scene.set_focus_in_store(&store, Some(btn_a), FocusModality::Keyboard);

    let mut inc = SceneDelta::default();
    let mut oracle = SceneDelta::default();
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, false, "init");

    // Bug #1: double-layout focus recovery commit moving Pass 1 + Pass 2 siblings.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(55.0));
        tx.edit::<Interaction>(btn_a).disabled(true);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran && out.focus_layout_ran);
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, true, "double-layout focus");

    // Bug #1b: focus recovery without Pass 2 relayout must still preserve Pass 1 changed_rects.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(85.0));
        tx.edit::<Interaction>(btn_b).disabled(true);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, true, "focus recovery pass1");

    // Bug #3: detach outer host, then reparent live laid-out subtree under nested detached container.
    let outer_detached = store.parent(detached_host).expect("detached_host parent");
    {
        let mut tx = store.tx();
        tx.detach_child(outer_detached);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "detach outer");

    assert_ne!(inc.rects[live_grandchild.index()], NvLayoutRect::default());
    {
        let mut tx = store.tx();
        tx.set_children(detached_host, &[live_sub]);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(
        &mut inc,
        &mut oracle,
        &store,
        &changes,
        &scene,
        laid,
        laid,
        "reparent live subtree under already-detached nested container",
    );
    assert_eq!(inc.rects[live_grandchild.index()], NvLayoutRect::default());
}

#[test]
fn edge_cases_contents_reparent_inline_reuse_size_only_reset_and_epoch_wrap() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (top, contents_wrap, box_a, box_b, mover, para, span_flip, same_slot) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(600.0))
            .height(Length::points(500.0))
            .flex_direction(FlexDirection::Column);
        let top = tx.create();
        tx.edit::<Layout>(top).width(Length::points(200.0)).height(Length::points(30.0)).flex_shrink(0.0);

        let contents_wrap = tx.create();
        tx.edit::<Layout>(contents_wrap).display(Display::Contents);
        let contents_oof = tx.create();
        tx.edit::<Layout>(contents_oof)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        let contents_inflow = tx.create();
        tx.edit::<Layout>(contents_inflow).width(Length::points(50.0)).height(Length::points(20.0));
        tx.set_children(contents_wrap, &[contents_inflow, contents_oof]);

        let box_a = tx.create();
        tx.edit::<Layout>(box_a)
            .width(Length::points(180.0))
            .height(Length::points(60.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let box_b = tx.create();
        tx.edit::<Layout>(box_b)
            .width(Length::points(180.0))
            .height(Length::points(60.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let mover = tx.create();
        tx.edit::<Layout>(mover).width(Length::points(40.0)).height(Length::points(20.0));
        tx.set_children(box_a, &[mover]);

        let para = tx.create();
        tx.edit::<Layout>(para).width(Length::points(200.0)).flex_shrink(0.0);
        tx.edit::<TextContent>(para).text("");
        let span_flip = tx.create();
        tx.edit::<Layout>(span_flip).display(Display::Inline);
        tx.edit::<TextContent>(span_flip).text("flip");
        tx.set_children(para, &[span_flip]);

        let same_slot = tx.create();
        tx.edit::<Layout>(same_slot).width(Length::points(90.0)).height(Length::points(20.0)).flex_shrink(0.0);

        tx.set_children(NodeId::ROOT, &[top, contents_wrap, box_a, box_b, para, same_slot]);
        tx.commit_into(&mut changes);
        (top, contents_wrap, box_a, box_b, mover, para, span_flip, same_slot)
    };

    let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
    scene.set_viewport(viewport(600.0));
    assert!(scene.commit_frame(&store, &changes).layout_ran);

    let mut inc = SceneDelta::default();
    let mut oracle = SceneDelta::default();
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, true, false, "init");

    // 1. Container size-only edit (width/height change with fixed origin) -> Fix #5 parity.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(box_a).width(Length::points(240.0));
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "size-only container");

    // 2. Move contents_wrap's siblings (OOF child under display:contents).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(top).height(Length::points(50.0));
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "contents + OOF");

    // 3. Reparent `mover` from `box_a` to `box_b`.
    {
        let mut tx = store.tx();
        tx.set_children(box_a, &[]);
        tx.set_children(box_b, &[mover]);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "reparent mover");

    // 4. Inline -> box -> inline transition.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(span_flip).display(Display::Block).width(Length::points(80.0)).height(Length::points(20.0));
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "inline->box");

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(span_flip).display(Display::Inline);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "box->inline");

    // 5. Same-rect slot reuse in a single tx (remove + create with identical geometry).
    {
        let mut tx = store.tx();
        tx.remove(same_slot);
        let repl = tx.create();
        tx.edit::<Layout>(repl).width(Length::points(90.0)).height(Length::points(20.0)).flex_shrink(0.0);
        tx.set_children(NodeId::ROOT, &[top, contents_wrap, box_a, box_b, para, repl]);
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, "same-rect slot reuse");

    // 6. Epoch wrap-around (`u32::MAX - 1` -> `u32::MAX` -> `1` -> `2`).
    inc.epoch = u32::MAX - 1;
    for (step, h) in [(0, 42.0), (1, 48.0), (2, 36.0)] {
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(top).height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        let laid = scene.commit_frame(&store, &changes).layout_ran;
        assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, laid, &format!("epoch wrap {step}"));
    }

    // 7. Reset + re-hydration.
    inc.reset();
    oracle.reset();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(top).height(Length::points(40.0));
        tx.commit_into(&mut changes);
    }
    let laid = scene.commit_frame(&store, &changes).layout_ran;
    assert_delta_parity(&mut inc, &mut oracle, &store, &changes, &scene, laid, false, "post-reset hydrate");
}
