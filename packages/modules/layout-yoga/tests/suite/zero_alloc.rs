//! Zero-allocation steady-state clean-frame and paint-only verification for [`YogaLayoutEngine`]
//! with positive + cross-thread `CountingAlloc` isolation probes.

use nativeview_engine::Viewport;
use nativeview_layout::StoreLayoutEngine;
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Layout, Overlay, OverlayFlags, OverlayLayer, TextContent, Typography, Visual,
};
use crate::require::require_yoga_or_skip;

use nativeview_test_support::count_allocs;

#[test]
fn counting_alloc_positive_and_thread_isolation_probe() {
    nativeview_test_support::assert_counts_only_this_thread();
}

#[test]
fn yoga_steady_state_clean_and_paint_only_frames_are_zero_alloc() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 2.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, label) = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(240.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(card).opacity(1.0);
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Zero-alloc Yoga frame");
        tx.edit::<Typography>(label)
            .color(Rgba::BLACK)
            .font_size(16.0);
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, label)
    };

    assert_steady_state_zero_alloc(&mut store, &changes, card, label, vp);
}

/// Open and closed top-layer overlays must not reintroduce per-frame hoisting scans/allocations:
/// the O(N) hoist reconcile runs only when overlay rows, `display` or box topology change.
#[test]
fn yoga_steady_state_frames_with_open_and_closed_overlays_are_zero_alloc() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, label) = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(card).opacity(1.0);
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Overlay host");
        tx.edit::<Typography>(label)
            .color(Rgba::BLACK)
            .font_size(14.0);
        let open_ov = tx.create();
        tx.edit::<Layout>(open_ov)
            .width(Length::points(200.0))
            .height(Length::points(90.0));
        tx.edit::<Overlay>(open_ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        let closed_ov = tx.create();
        tx.edit::<Layout>(closed_ov)
            .width(Length::points(160.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(closed_ov).layer(OverlayLayer::Popover);
        tx.set_children(card, &[label, open_ov, closed_ov]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, label)
    };
    assert_steady_state_zero_alloc(&mut store, &changes, card, label, vp);
}

/// Lays out `changes`, warms one paint-only commit, then asserts 32 clean frames and 32
/// paint-only frames perform 0 heap allocations.
fn assert_steady_state_zero_alloc(
    store: &mut NodeStore,
    changes: &ChangeSet,
    card: NodeId,
    label: NodeId,
    vp: Viewport,
) {
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga available");
    yoga.sync_changes(store, changes);
    assert!(yoga.compute_layout(store, NodeId::ROOT, vp));

    // Warm one paint-only commit so `ChangeSet` scratch buffers reach steady capacity.
    let mut paint_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).opacity(0.75);
        tx.edit::<Typography>(label).color(Rgba::WHITE);
        tx.commit_into(&mut paint_changes);
    }
    yoga.sync_changes(store, &paint_changes);
    assert!(!yoga.compute_layout(store, NodeId::ROOT, vp));

    let empty = ChangeSet::default();
    let (_, clean_allocs) = count_allocs(|| {
        for _ in 0..32 {
            yoga.sync_changes(store, &empty);
            assert!(!yoga.compute_layout(store, NodeId::ROOT, vp));
        }
    });
    assert_eq!(
        clean_allocs, 0,
        "clean Yoga frames must perform 0 heap allocations"
    );

    let (_, paint_allocs) = count_allocs(|| {
        for i in 0..32u32 {
            {
                let mut tx = store.tx();
                tx.edit::<Visual>(card)
                    .opacity(if i.is_multiple_of(2) { 0.5 } else { 0.9 });
                tx.edit::<Typography>(label).color(if i.is_multiple_of(2) {
                    Rgba::BLACK
                } else {
                    Rgba::WHITE
                });
                tx.commit_into(&mut paint_changes);
            }
            yoga.sync_changes(store, &paint_changes);
            assert!(!yoga.compute_layout(store, NodeId::ROOT, vp));
        }
    });
    assert_eq!(
        paint_allocs, 0,
        "paint-only Visual::opacity + Typography::color Yoga frames must perform 0 heap allocations"
    );
}

/// Open -> close -> open, structural (insert / remove a sibling), and leaf `display` toggles
/// next to a closed overlay: every frame (sync + layout) allocates 0 times once warm, the
/// `TopLayerIndex` recomputes only for frames that can change the hoisted set, and only those
/// re-attach hoisted overlays.
#[test]
fn yoga_overlay_open_close_structural_and_display_toggle_frames_are_zero_alloc() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (list, rows, with_spare, host, menu, popover) = {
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
        let menu = tx.create();
        tx.edit::<Overlay>(menu).layer(OverlayLayer::Menu);
        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.set_children(host, &[menu, popover]);
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[list, host]);
        tx.commit_into(&mut changes);
        let mut with_spare = rows.clone();
        with_spare.push(spare);
        (list, rows, with_spare, host, menu, popover)
    };
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga available");
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(yoga.top_layer().hoisted(), &[popover]);

    // Commits `edit` (unmeasured) and returns the allocations of sync + layout.
    let mut frame = |yoga: &mut YogaLayoutEngine,
                     edit: &mut dyn FnMut(&mut nativeview_store::Transaction<'_>)| {
        let mut tx = store.tx();
        edit(&mut tx);
        tx.commit_into(&mut changes);
        let (ran, allocs) = count_allocs(|| {
            yoga.sync_changes(&store, &changes);
            yoga.compute_layout(&store, NodeId::ROOT, vp)
        });
        assert!(ran, "every lane frame must run a Yoga pass");
        (allocs, yoga.layout_of(rows[4]).map(|r| r.y))
    };
    // 4 warm-up frames, then 16 measured frames that must allocate 0 times.
    let mut lane = |yoga: &mut YogaLayoutEngine,
                    name: &str,
                    edit: &mut dyn FnMut(u32, &mut nativeview_store::Transaction<'_>)| {
        for i in 0..20u32 {
            let (allocs, _) = frame(yoga, &mut |tx| edit(i, tx));
            if i >= 4 {
                assert_eq!(allocs, 0, "{name} frame {i} allocated {allocs} times");
            }
        }
    };

    let (recomputes, reattach) = (
        yoga.top_layer().recompute_count(),
        yoga.hoist_reconcile_count(),
    );
    lane(&mut yoga, "open/close", &mut |i, tx| {
        let opts = if i % 2 == 0 {
            OverlayFlags::OPEN
        } else {
            OverlayFlags::empty()
        };
        tx.edit::<Overlay>(menu).options(opts);
    });
    assert_eq!(yoga.top_layer().recompute_count(), recomputes + 20);
    assert_eq!(
        yoga.hoist_reconcile_count(),
        reattach + 20,
        "each open/close re-attaches once"
    );
    assert_eq!(
        yoga.top_layer().hoisted(),
        &[popover],
        "the 20th frame closed the menu"
    );

    let (recomputes, reattach) = (
        yoga.top_layer().recompute_count(),
        yoga.hoist_reconcile_count(),
    );
    lane(&mut yoga, "structural", &mut |i, tx| {
        tx.set_children(list, if i % 2 == 0 { &with_spare } else { &rows });
    });
    assert_eq!(
        yoga.top_layer().recompute_count(),
        recomputes,
        "`list` is no overlay ancestor"
    );
    assert_eq!(yoga.hoist_reconcile_count(), reattach);

    let leaf = rows[3];
    lane(&mut yoga, "display toggle", &mut |i, tx| {
        let display = if i % 2 == 0 {
            nativeview_tables::tables::Display::None
        } else {
            nativeview_tables::tables::Display::Flex
        };
        tx.edit::<Layout>(leaf).display(display);
    });
    assert_eq!(
        yoga.top_layer().recompute_count(),
        recomputes,
        "leaf toggle skips the index"
    );
    assert_eq!(
        yoga.hoist_reconcile_count(),
        reattach,
        "leaf toggle skips hoist re-attachment"
    );

    // Positive control: hiding the overlays' ancestor recomputes and re-attaches.
    let (_, _) = frame(&mut yoga, &mut |tx| {
        tx.edit::<Layout>(host)
            .display(nativeview_tables::tables::Display::None);
    });
    assert_eq!(yoga.top_layer().recompute_count(), recomputes + 1);
    assert_eq!(yoga.hoist_reconcile_count(), reattach + 1);
    assert!(yoga.top_layer().hoisted().is_empty());
}


#[test]
fn warmed_yoga_clamped_and_nested_placeholder_relayout_allocates_zero_bytes() {
    use nativeview_layout::LaidOutScene;
    use nativeview_tables::tables::{
        core_realization_order, register_core_tables, Display, TextAlign, TextOverflow,
    };
    if !require_yoga_or_skip() {
        return;
    }
    register_core_tables();
    let vp = Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);

    let (outer_w, badge) = {
        let mut tx = store.tx();
        let [outer_p, outer_w, inner_p, prefix, badge, tail] = [(); 6].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[outer_p]);
        tx.set_children(outer_p, &[outer_w, tail]);
        tx.set_children(outer_w, &[inner_p]);
        tx.set_children(inner_p, &[prefix, badge]);
        tx.edit::<Layout>(outer_p).width(Length::points(220.0));
        tx.edit::<Typography>(outer_p)
            .font_size(16.0)
            .text_align(TextAlign::Center)
            .max_lines(core::num::NonZeroU16::new(1))
            .text_overflow(TextOverflow::Ellipsis);
        tx.edit::<TextContent>(outer_p).text("");
        tx.edit::<Layout>(outer_w).display(Display::InlineBlock).width(Length::points(90.0)).height(Length::points(24.0));
        tx.edit::<Layout>(inner_p).width(Length::points(90.0));
        tx.edit::<Typography>(inner_p).font_size(14.0);
        tx.edit::<TextContent>(inner_p).text("");
        tx.edit::<TextContent>(prefix).text("Key ");
        tx.edit::<Layout>(badge).display(Display::InlineBlock).width(Length::points(26.0)).height(Length::points(18.0));
        tx.edit::<TextContent>(tail).text(" very long trailing content that triggers outer ellipsis");
        tx.commit_into(&mut changes);
        (outer_w, badge)
    };
    // Warm all scratch buffers (prelayout, rect collection, ellipsis reconciliation, nested layout,
    // and both SpanPool text size classes crossed between 90px and 102px).
    for w in [90.0f32, 92.0, 94.0, 102.0, 90.0] {
        { let mut tx = store.tx(); tx.edit::<Layout>(outer_w).width(Length::points(w)); tx.commit_into(&mut changes); }
        yoga.commit_frame(&store, &changes);
    }
    for i in 0..4u32 {
        { let mut tx = store.tx(); tx.edit::<Layout>(outer_w).width(Length::points(96.0 + (i as f32) * 2.0)); tx.commit_into(&mut changes); }
        let (_, allocs) = count_allocs(|| {
            yoga.commit_frame(&store, &changes);
        });
        assert_eq!(allocs, 0, "warmed clamped + nested Yoga placeholder relayout frame {i} allocated {allocs} times");
    }
    assert!(yoga.layout_of(badge).is_some_and(|r| r.width > 0.0));
}
