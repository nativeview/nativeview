//! Positive-controlled `CountingAlloc` zero-allocation guards for ABI v9 top-layer portal
//! layout, overlay reconciliation on scroll/transform, stacking plan rebuild, and hit-testing.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;

use std::hint::black_box;

use nve_abi::InteractionEvent;
use nve_engine::Viewport;
use nve_layout::{LaidOutScene, SceneStackingStyleSource, StackingPlan, TaffyStoreLayout};
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::tables::{
    DebugId, Display, Interaction, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Scroll,
    ScrollAxes, Transform, Visual, core_realization_order,
};

use counting_alloc::{assert_counts_only_this_thread, count_allocs};

const VP: Viewport = Viewport {
    width: 800.0,
    height: 600.0,
    scale_factor: 1.0,
};

#[test]
fn top_layer_overlay_reconcile_stacking_and_hit_test_are_zero_alloc() {
    assert_counts_only_this_thread();

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (scroller, anchor, popover, modal) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));

        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(400.0))
            .height(Length::points(240.0));
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(scroller)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Scroll);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(400.0))
            .height(Length::points(800.0));

        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(120.0))
            .height(Length::points(36.0))
            .inset_top(Length::points(120.0))
            .inset_left(Length::points(40.0));
        tx.edit::<DebugId>(anchor).id("portal-anchor");
        tx.edit::<Transform>(anchor).translate_x(0.0);

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(180.0))
            .height(Length::points(80.0));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .anchor_id("portal-anchor")
            .options(
                OverlayFlags::OPEN
                    | OverlayFlags::LIGHT_DISMISS
                    | OverlayFlags::FLIP
                    | OverlayFlags::SHIFT,
            );
        tx.edit::<Interaction>(popover)
            .listen(InteractionEvent::Press);

        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(260.0))
            .height(Length::points(140.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.edit::<Interaction>(modal)
            .listen(InteractionEvent::Press);

        tx.set_children(spacer, &[anchor, popover, modal]);
        tx.set_children(scroller, &[spacer]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, anchor, popover, modal)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.open_overlays().len(), 2);

    // Warm StackingPlan + scroll/reconcile/hit-test scratch buffers.
    let mut plan = StackingPlan::default();
    for step in 0..4u32 {
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, (step as f32) * 12.0);
        let mut tx = store.tx();
        tx.edit::<Transform>(anchor)
            .translate_x((step as f32) * 4.0);
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        let style_src = SceneStackingStyleSource {
            interaction: scene.interaction_tracker(),
            resolve_transform: |_, tf| tf,
        };
        plan.build(&store, scene.open_overlays(), &style_src);
        let _ = scene.hit_test(&store, 400.0, 300.0);
    }

    // Steady-state scroll + transform + overlay reconcile + StackingPlan + hit_test: 0 heap allocs!
    let (hits, allocs) = count_allocs(|| {
        let mut hit_count = 0usize;
        for step in 0..50u32 {
            let y = ((step % 10) as f32) * 16.0;
            let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, y);
            {
                let mut tx = store.tx();
                tx.edit::<Transform>(anchor)
                    .translate_x(((step % 8) as f32) * 3.0);
                tx.commit_into(&mut changes);
            }
            scene.commit_frame(&store, &changes);
            assert!(scene.resolved_overlay(popover).is_some());
            assert!(scene.resolved_overlay(modal).is_some());
            let style_src = SceneStackingStyleSource {
                interaction: scene.interaction_tracker(),
                resolve_transform: |_, tf| tf,
            };
            plan.build(&store, scene.open_overlays(), &style_src);
            if black_box(scene.hit_test(&store, 400.0, 300.0)).is_some() {
                hit_count += 1;
            }
            black_box(scene.hit_test(&store, 10.0, 10.0));
        }
        hit_count
    });

    assert_eq!(hits, 50, "modal center hit_test must succeed on every step");
    assert_eq!(
        allocs, 0,
        "steady-state scroll + transform + overlay reconcile + StackingPlan + hit_test must allocate 0 bytes, got {allocs}"
    );
}

/// `root > [list > rows.., host > [closed_menu > [item], popover(open)]]` plus a detached
/// `spare` row that structural frames insert into / remove from `list`.
struct OverlayFrames {
    store: NodeStore,
    changes: ChangeSet,
    layout: TaffyStoreLayout,
    rows: Vec<NodeId>,
    with_spare: Vec<NodeId>,
    list: NodeId,
    host: NodeId,
    closed_menu: NodeId,
    popover: NodeId,
}

impl OverlayFrames {
    fn new() -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let list = tx.create();
        let rows: Vec<NodeId> = (0..16)
            .map(|_| {
                let row = tx.create();
                tx.edit::<Layout>(row)
                    .width(Length::points(200.0))
                    .height(Length::points(20.0));
                row
            })
            .collect();
        let spare = tx.create();
        tx.edit::<Layout>(spare).height(Length::points(20.0));
        let host = tx.create();
        let closed_menu = tx.create();
        let item = tx.create();
        tx.edit::<Layout>(item).height(Length::points(24.0));
        tx.edit::<Overlay>(closed_menu).layer(OverlayLayer::Menu);
        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.set_children(closed_menu, &[item]);
        tx.set_children(host, &[closed_menu, popover]);
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[list, host]);
        tx.commit_into(&mut changes);
        let mut with_spare = rows.clone();
        with_spare.push(spare);
        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        Self {
            store,
            changes,
            layout,
            rows,
            with_spare,
            list,
            host,
            closed_menu,
            popover,
        }
    }

    /// Commits `edit` (unmeasured), then returns the allocations of `sync_changes` (engine and
    /// `TopLayerIndex` state: must be 0) and of `compute_layout` (Taffy's per-pass scratch).
    fn frame(&mut self, edit: impl FnOnce(&mut nve_store::Transaction<'_>)) -> (usize, usize) {
        let mut tx = self.store.tx();
        edit(&mut tx);
        tx.commit_into(&mut self.changes);
        let (_, sync) = count_allocs(|| self.layout.sync_changes(&self.store, &self.changes));
        let (_, pass) = count_allocs(|| self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
        (sync, pass)
    }

    /// Runs `lane(i)` for 4 warm-up frames, then two 8-frame rounds: engine state allocates 0
    /// and Taffy's pass scratch allocates the same in both rounds (no amortized growth).
    fn assert_lane(&mut self, name: &str, mut lane: impl FnMut(&mut Self, u32) -> (usize, usize)) {
        for i in 0..4 {
            lane(self, i);
        }
        let mut round = |base: u32| -> Vec<usize> {
            (base..base + 8)
                .map(|i| {
                    let (sync, pass) = lane(self, i);
                    assert_eq!(sync, 0, "{name}: sync_changes allocated {sync} times");
                    pass
                })
                .collect()
        };
        let (a, b) = (round(4), round(12));
        assert_eq!(a, b, "{name}: layout pass allocations drift between rounds");
    }
}

#[test]
fn overlay_open_close_structural_and_display_toggle_frames_skip_inherit_walks_and_allocate_0() {
    assert_counts_only_this_thread();
    let mut f = OverlayFrames::new();
    assert_eq!(f.layout.top_layer().hoisted(), &[f.popover]);

    // 1. Open -> close -> open of a menu: the index recomputes, the menu's DOM parent and the
    //    root reshape, and no frame takes the full inheritance walk.
    let walks = f.layout.inherit_walk_count();
    let recomputes = f.layout.top_layer().recompute_count();
    let menu = f.closed_menu;
    f.assert_lane("open/close", |f, i| {
        let open = i % 2 == 0;
        let opts = if open {
            OverlayFlags::OPEN
        } else {
            OverlayFlags::empty()
        };
        let out = f.frame(|tx| {
            tx.edit::<Overlay>(menu).options(opts);
        });
        let expected: &[NodeId] = if open {
            &[menu, f.popover]
        } else {
            &[f.popover]
        };
        assert_eq!(f.layout.top_layer().hoisted(), expected);
        out
    });
    assert_eq!(
        f.layout.inherit_walk_count(),
        walks,
        "open/close must not walk the box tree"
    );
    assert_eq!(f.layout.top_layer().recompute_count(), recomputes + 20);

    // 2. Structural frames with overlays present (insert / remove a sibling row): the full walk
    //    still runs (positive control), the index does not recompute (`list` is no overlay
    //    ancestor), and engine state stays allocation-free.
    let walks = f.layout.inherit_walk_count();
    let recomputes = f.layout.top_layer().recompute_count();
    let (list, rows, with_spare) = (f.list, f.rows.clone(), f.with_spare.clone());
    f.assert_lane("structural", |f, i| {
        let kids = if i % 2 == 0 { &with_spare } else { &rows };
        f.frame(|tx| tx.set_children(list, kids))
    });
    assert_eq!(f.layout.inherit_walk_count(), walks + 20);
    assert_eq!(f.layout.top_layer().recompute_count(), recomputes);

    // 3. A leaf `display` toggle next to a closed overlay: no inheritance walk, no index
    //    recompute, while layout really moves the following row.
    {
        let mut tx = f.store.tx();
        tx.edit::<Overlay>(menu).options(OverlayFlags::empty());
        tx.commit_into(&mut f.changes);
        f.layout.sync_changes(&f.store, &f.changes);
        f.layout.compute_layout(&f.store, NodeId::ROOT, VP);
    }
    let walks = f.layout.inherit_walk_count();
    let recomputes = f.layout.top_layer().recompute_count();
    let (leaf, next) = (f.rows[3], f.rows[4]);
    f.assert_lane("display toggle", |f, i| {
        let hidden = i % 2 == 0;
        let out = f.frame(|tx| {
            tx.edit::<Layout>(leaf)
                .display(if hidden { Display::None } else { Display::Flex });
        });
        let y = f.layout.layout_of(next).expect("next row").y;
        assert_eq!(
            y,
            if hidden { 60.0 } else { 80.0 },
            "toggle must relayout siblings"
        );
        assert!(out.1 > 0, "the toggle must run a Taffy pass");
        out
    });
    assert_eq!(
        f.layout.inherit_walk_count(),
        walks,
        "display toggle must not walk the box tree"
    );
    assert_eq!(f.layout.top_layer().recompute_count(), recomputes);

    // Positive control: hiding the overlays' ancestor does recompute and un-hoists the popover.
    let host = f.host;
    f.frame(|tx| {
        tx.edit::<Layout>(host).display(Display::None);
    });
    assert_eq!(f.layout.top_layer().recompute_count(), recomputes + 1);
    assert!(f.layout.top_layer().hoisted().is_empty());
}
