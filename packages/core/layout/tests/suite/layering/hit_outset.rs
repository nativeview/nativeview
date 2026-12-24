//! `Interaction::hit_outset_*` in the shared hit walk: the outset ring claims a point only when the
//! exact hit there is the node's ancestor (real sibling boxes win), overlapping rings resolve in
//! paint order, clipping ancestors clip the ring, transforms scale it, sides stay physical under
//! RTL, `pointer-events: none` / `visibility: hidden` drop it, banded scrollers and spatial grids
//! never cull it, edits invalidate the cached plan, and the warm hit path allocates nothing.

use nativeview_abi::{EventSet, InteractionEvent};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout, SPATIAL_GRID_THRESHOLD};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    core_realization_order, Direction, FlexDirection, HitOutset, Interaction, Isolation, Layout,
    Overflow, PointerEvents, Position, Scroll, ScrollAxes, Transform, Visibility, Visual,
};
use nativeview_test_support::measure_allocs;

type Scene = LaidOutScene<TaffyStoreLayout>;

const VP: Viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };

/// An absolutely positioned `w x h` box at `(x, y)` inside its parent.
fn boxed(tx: &mut Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let n = tx.create();
    tx.edit::<Layout>(n)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    n
}

/// [`boxed`] plus a `Press` listener, so [`Scene::hit_test`] targets it.
fn button(tx: &mut Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let n = boxed(tx, x, y, w, h);
    tx.edit::<Interaction>(n).listeners(EventSet::one(InteractionEvent::Press));
    n
}

fn outset(tx: &mut Transaction<'_>, n: NodeId, o: HitOutset) {
    tx.edit::<Interaction>(n)
        .hit_outset_top(o.top)
        .hit_outset_right(o.right)
        .hit_outset_bottom(o.bottom)
        .hit_outset_left(o.left);
}

/// Builds a scene whose root fills the viewport, letting `build` add children of the root.
fn scene(build: impl FnOnce(&mut Transaction<'_>) -> Vec<NodeId>) -> (NodeStore, Scene, Vec<NodeId>) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let kids = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));
        let kids = build(&mut tx);
        tx.commit_into(&mut changes);
        kids
    };
    let mut scene = Scene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    assert!(scene.commit_frame(&store, &changes).layout_ran);
    (store, scene, kids)
}

#[test]
fn ring_claims_background_points_and_nothing_past_it() {
    let (store, scene, n) = scene(|tx| {
        let b = button(tx, 100.0, 100.0, 10.0, 10.0);
        outset(tx, b, HitOutset { top: 4, right: 6, bottom: 8, left: 10 });
        tx.set_children(NodeId::ROOT, &[b]);
        vec![b]
    });
    let b = Some(n[0]);
    for (x, y) in [(105.0, 105.0), (90.0, 105.0), (116.0, 105.0), (105.0, 96.0), (105.0, 118.0)] {
        assert_eq!(scene.hit_test(&store, x, y), b, "inside the ring at ({x}, {y})");
        assert_eq!(scene.hit_test_painted(&store, x, y), b, "painted hit at ({x}, {y})");
    }
    for (x, y) in [(89.5, 105.0), (116.5, 105.0), (105.0, 95.5), (105.0, 118.5), (89.0, 95.0)] {
        assert_eq!(scene.hit_test(&store, x, y), None, "outside the ring at ({x}, {y})");
        assert_eq!(scene.hit_test_painted(&store, x, y), Some(NodeId::ROOT));
    }
}

#[test]
fn sibling_real_bounds_win_over_the_ring_in_both_paint_orders() {
    for sibling_first in [true, false] {
        let (store, scene, n) = scene(|tx| {
            let b = button(tx, 100.0, 100.0, 10.0, 10.0);
            outset(tx, b, HitOutset::all(12.0));
            let s = button(tx, 80.0, 100.0, 16.0, 10.0);
            let kids = if sibling_first { [s, b] } else { [b, s] };
            tx.set_children(NodeId::ROOT, &kids);
            vec![b, s]
        });
        let (b, s) = (n[0], n[1]);
        assert_eq!(scene.hit_test(&store, 94.0, 105.0), Some(s), "sibling box, first={sibling_first}");
        assert_eq!(scene.hit_test(&store, 97.0, 105.0), Some(b), "gap ring, first={sibling_first}");
        // A non-interactive sibling still wins with its real box: the ring never reaches through.
        assert_eq!(scene.hit_test_painted(&store, 94.0, 105.0), Some(s));
    }
}

#[test]
fn a_ring_reaches_into_a_non_interactive_ancestor_but_not_a_cousin() {
    let (store, scene, n) = scene(|tx| {
        let card = boxed(tx, 40.0, 40.0, 200.0, 120.0);
        let b = button(tx, 20.0, 20.0, 12.0, 12.0);
        outset(tx, b, HitOutset::all(10.0));
        tx.set_children(card, &[b]);
        let cousin_parent = boxed(tx, 40.0, 40.0, 0.0, 0.0);
        let cousin = boxed(tx, 0.0, 0.0, 14.0, 60.0);
        tx.set_children(cousin_parent, &[cousin]);
        tx.set_children(NodeId::ROOT, &[card, cousin_parent]);
        vec![b, card, cousin]
    });
    let (b, card, cousin) = (n[0], n[1], n[2]);
    // Card padding around the button: the exact hit is the card, an ancestor, so the ring wins.
    assert_eq!(scene.hit_test(&store, 62.0, 80.0), Some(b));
    assert_eq!(scene.hit_test_painted(&store, 62.0, 80.0), Some(b));
    assert_eq!(scene.hit_test_painted(&store, 90.0, 120.0), Some(card));
    // The cousin (painted above, not an ancestor) owns its real box even inside the ring.
    assert_eq!(scene.hit_test_painted(&store, 52.0, 62.0), Some(cousin));
    assert_eq!(scene.hit_test(&store, 52.0, 62.0), None);
}

#[test]
fn overlapping_rings_resolve_in_paint_order() {
    for flip in [false, true] {
        let (store, scene, n) = scene(|tx| {
            let a = button(tx, 100.0, 100.0, 10.0, 10.0);
            let b = button(tx, 130.0, 100.0, 10.0, 10.0);
            outset(tx, a, HitOutset::all(16.0));
            outset(tx, b, HitOutset::all(16.0));
            if flip {
                tx.edit::<Visual>(a).z_index(Some(1));
            }
            tx.set_children(NodeId::ROOT, &[a, b]);
            vec![a, b]
        });
        let (a, b) = (n[0], n[1]);
        let top = if flip { a } else { b };
        // (120, 105) lies 10px past `a` and 10px before `b`: both rings contain it.
        assert_eq!(scene.hit_test(&store, 120.0, 105.0), Some(top), "flip={flip}");
        assert_eq!(scene.hit_test(&store, 114.0, 105.0), Some(if flip { a } else { b }));
        assert_eq!(scene.hit_test(&store, 98.0, 105.0), Some(a), "only a's ring");
        assert_eq!(scene.hit_test(&store, 142.0, 105.0), Some(b), "only b's ring");
        // Real boxes still beat the other ring.
        assert_eq!(scene.hit_test(&store, 105.0, 105.0), Some(a));
        assert_eq!(scene.hit_test(&store, 135.0, 105.0), Some(b));
    }
}

#[test]
fn clipping_ancestors_clip_the_ring_and_visible_overflow_does_not() {
    for clip in [false, true] {
        let (store, scene, n) = scene(|tx| {
            let parent = boxed(tx, 100.0, 100.0, 40.0, 40.0);
            if clip {
                tx.edit::<Visual>(parent).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
            }
            let b = button(tx, 0.0, 0.0, 10.0, 10.0);
            outset(tx, b, HitOutset::all(8.0));
            tx.set_children(parent, &[b]);
            tx.set_children(NodeId::ROOT, &[parent]);
            vec![b]
        });
        let b = Some(n[0]);
        assert_eq!(scene.hit_test(&store, 115.0, 105.0), b, "ring inside the parent, clip={clip}");
        let outside = scene.hit_test(&store, 95.0, 105.0);
        assert_eq!(outside, if clip { None } else { b }, "ring past the parent edge, clip={clip}");
    }
}

#[test]
fn scroll_viewport_clips_and_shifts_the_ring() {
    let (store, mut scene, n) = scene(|tx| {
        let sc = boxed(tx, 0.0, 0.0, 200.0, 100.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(sc).flex_direction(FlexDirection::Column);
        let content = boxed(tx, 0.0, 0.0, 200.0, 400.0);
        let b = button(tx, 50.0, 150.0, 10.0, 10.0);
        outset(tx, b, HitOutset::all(6.0));
        tx.set_children(content, &[b]);
        tx.set_children(sc, &[content]);
        tx.set_children(NodeId::ROOT, &[sc]);
        vec![sc, b]
    });
    let (sc, b) = (n[0], n[1]);
    assert_eq!(scene.hit_test(&store, 46.0, 145.0), None, "below the scroll viewport");
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 100.0);
    assert_eq!(scene.hit_test(&store, 46.0, 45.0), Some(b), "scrolled into view");
    assert_eq!(scene.hit_test(&store, 46.0, 43.0), None, "past the ring");
}

#[test]
fn transforms_scale_the_ring_with_the_box() {
    let (store, scene, n) = scene(|tx| {
        let b = button(tx, 100.0, 100.0, 10.0, 10.0);
        outset(tx, b, HitOutset::all(5.0));
        tx.edit::<Transform>(b).scale_x(2.0).scale_y(2.0).origin_x(0.0).origin_y(0.0);
        tx.set_children(NodeId::ROOT, &[b]);
        vec![b]
    });
    let b = Some(n[0]);
    // Box paints at 100..120; the 5px ring becomes 10px: 90..130.
    assert_eq!(scene.hit_test(&store, 91.0, 110.0), b);
    assert_eq!(scene.hit_test(&store, 129.0, 110.0), b);
    assert_eq!(scene.hit_test(&store, 89.0, 110.0), None);
    assert_eq!(scene.hit_test(&store, 131.0, 110.0), None);
}

#[test]
fn sides_stay_physical_in_right_to_left_layouts() {
    let (store, scene, n) = scene(|tx| {
        let row = boxed(tx, 0.0, 0.0, 400.0, 40.0);
        tx.edit::<Layout>(row).direction(Direction::Rtl).flex_direction(FlexDirection::Row);
        let b = tx.create();
        tx.edit::<Layout>(b).width(Length::points(20.0)).height(Length::points(20.0));
        tx.edit::<Interaction>(b).listeners(EventSet::one(InteractionEvent::Press));
        outset(tx, b, HitOutset { top: 0, right: 0, bottom: 0, left: 12 });
        tx.set_children(row, &[b]);
        tx.set_children(NodeId::ROOT, &[row]);
        vec![b]
    });
    let b = n[0];
    let r = scene.layout_of(b).expect("laid out");
    assert!(r.x > 300.0, "RTL row starts the button at the right edge: {r:?}");
    assert_eq!(scene.hit_test(&store, r.x - 6.0, r.y + 10.0), Some(b), "left ring");
    assert_eq!(scene.hit_test(&store, r.x + r.width + 2.0, r.y + 10.0), None, "no right ring");
}

#[test]
fn pointer_events_none_and_hidden_nodes_have_no_ring() {
    let (mut store, mut scene, n) = scene(|tx| {
        let wrap = boxed(tx, 100.0, 100.0, 10.0, 10.0);
        let b = button(tx, 0.0, 0.0, 10.0, 10.0);
        outset(tx, b, HitOutset::all(10.0));
        tx.set_children(wrap, &[b]);
        let h = button(tx, 200.0, 100.0, 10.0, 10.0);
        outset(tx, h, HitOutset::all(10.0));
        tx.edit::<Visual>(h).visibility(Visibility::Hidden);
        tx.set_children(NodeId::ROOT, &[wrap, h]);
        vec![wrap, b, h]
    });
    let (wrap, b) = (n[0], n[1]);
    assert_eq!(scene.hit_test(&store, 95.0, 105.0), Some(b));
    assert_eq!(scene.hit_test(&store, 195.0, 105.0), None, "hidden: no ring");
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(wrap).pointer_events(Some(PointerEvents::None));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.hit_test(&store, 95.0, 105.0), None, "inherited pointer-events: none");
    assert_eq!(scene.hit_test(&store, 105.0, 105.0), None);
}

#[test]
fn clamping_negative_nan_and_huge_values() {
    assert_eq!(HitOutset::all(-4.0), HitOutset::ZERO);
    assert_eq!(HitOutset::all(f32::NAN), HitOutset::ZERO);
    assert_eq!(HitOutset::all(f32::NEG_INFINITY), HitOutset::ZERO);
    assert_eq!(HitOutset::all(1.0e9), HitOutset::all(255.0));
    assert_eq!(HitOutset::all(f32::INFINITY), HitOutset::ZERO);
    assert_eq!(HitOutset::xy(3.4, 7.6), HitOutset { top: 8, right: 3, bottom: 8, left: 3 });

    let (store, scene, n) = scene(|tx| {
        let b = button(tx, 0.0, 0.0, 0.0, 0.0);
        outset(tx, b, HitOutset::all(1.0e9));
        tx.set_children(NodeId::ROOT, &[b]);
        vec![b]
    });
    // A zero-size box still gets the 255px ring, and the ring stays bounded by the viewport root.
    assert_eq!(scene.hit_test(&store, 254.0, 254.0), Some(n[0]));
    assert_eq!(scene.hit_test(&store, 256.0, 10.0), None);
}

#[test]
fn banded_scroll_lists_and_spatial_grids_never_cull_a_ring() {
    let rows = 64usize;
    let (store, scene, n) = scene(|tx| {
        let list = boxed(tx, 0.0, 0.0, 200.0, 300.0);
        tx.edit::<Scroll>(list).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(list).isolation(Isolation::Isolate);
        let kids: Vec<NodeId> = (0..rows)
            .map(|i| button(tx, 20.0, i as f32 * 40.0, 10.0, 10.0))
            .collect();
        for &k in &kids {
            outset(tx, k, HitOutset::xy(4.0, 14.0));
        }
        tx.set_children(list, &kids);
        let grid = boxed(tx, 200.0, 0.0, 200.0, 300.0);
        tx.edit::<Visual>(grid).isolation(Isolation::Isolate);
        let cells: Vec<NodeId> = (0..(SPATIAL_GRID_THRESHOLD + 16))
            .map(|i| button(tx, (i % 12) as f32 * 16.0, (i / 12) as f32 * 20.0, 4.0, 4.0))
            .collect();
        for &c in &cells {
            outset(tx, c, HitOutset::all(5.0));
        }
        tx.set_children(grid, &cells);
        tx.set_children(NodeId::ROOT, &[list, grid]);
        let mut out = kids;
        out.extend(cells);
        out
    });
    // Row 3 sits at y=120..130; its ring spans 106..144 while the rows are 40px apart.
    assert_eq!(scene.hit_test(&store, 25.0, 107.0), Some(n[3]));
    assert_eq!(scene.hit_test(&store, 25.0, 143.0), Some(n[3]));
    assert_eq!(scene.hit_test(&store, 25.0, 146.0), Some(n[4]), "next row's ring");
    // Grid cell 13 (row 1, col 1) sits at (216, 20); its ring spans 211..225 x 15..29.
    let cell = n[rows + 13];
    assert_eq!(scene.hit_test(&store, 212.0, 16.0), Some(cell));
    assert_eq!(scene.hit_test(&store, 224.0, 28.0), Some(cell));
    assert_eq!(scene.hit_test(&store, 226.0, 30.0), None);
}

#[test]
fn editing_an_outset_invalidates_the_cached_plan() {
    let (mut store, mut scene, n) = scene(|tx| {
        let b = button(tx, 100.0, 100.0, 10.0, 10.0);
        tx.set_children(NodeId::ROOT, &[b]);
        vec![b]
    });
    let b = n[0];
    assert_eq!(scene.hit_test(&store, 95.0, 105.0), None);
    for (px, expect) in [(8u8, Some(b)), (0u8, None), (6u8, Some(b))] {
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            outset(&mut tx, b, HitOutset { top: px, right: px, bottom: px, left: px });
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.hit_test(&store, 95.0, 105.0), expect, "outset {px}");
    }
}

#[test]
fn warm_hit_path_with_rings_allocates_nothing() {
    let (store, scene, n) = scene(|tx| {
        let kids: Vec<NodeId> = (0..40)
            .map(|i| {
                let b = button(tx, (i % 8) as f32 * 40.0, (i / 8) as f32 * 40.0, 8.0, 8.0);
                outset(tx, b, HitOutset::all(12.0));
                b
            })
            .collect();
        tx.set_children(NodeId::ROOT, &kids);
        kids
    });
    let probe = |x: f32, y: f32| (scene.hit_test(&store, x, y), scene.hit_test_painted(&store, x, y));
    let _ = probe(28.0, 4.0);
    let ((hit, painted), stats) = measure_allocs(|| probe(28.0, 4.0));
    assert_eq!(hit, Some(n[1]), "ring of the button at x=40");
    assert_eq!(painted, Some(n[1]));
    assert_eq!(stats.allocs, 0, "warm hit tests with outsets must allocate 0 times");
}

#[test]
fn state_rule_hit_outset_activates_on_focus_and_keeps_warm_hits_zero_alloc() {
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::StylePatchExt;

    let (store, mut scene, n) = scene(|tx| {
        let b = button(tx, 100.0, 100.0, 10.0, 10.0);
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::FOCUS),
            RowPatch::new().hit_outset(10.0),
        )]);
        tx.edit::<Responsive>(b).style_rules(Some(&rules));
        tx.set_children(NodeId::ROOT, &[b]);
        vec![b]
    });
    let b = n[0];
    assert!(scene.has_hit_outsets(&store));
    assert_eq!(scene.hit_test(&store, 94.0, 105.0), None, "inactive focus rule has no ring");
    assert_eq!(scene.hit_test(&store, 105.0, 105.0), Some(b), "exact box hits");

    let _ = scene.set_focus_in_store(&store, Some(b), FocusModality::Keyboard);
    assert_eq!(scene.hit_test(&store, 94.0, 105.0), Some(b), "active focus rule adds 10px ring");
    let _ = scene.hit_test(&store, 94.0, 105.0);
    let (hit, stats) = measure_allocs(|| scene.hit_test(&store, 94.0, 105.0));
    assert_eq!(hit, Some(b));
    assert_eq!(stats.allocs, 0, "warm state-rule hit_outset test must allocate 0 times");

    let _ = scene.set_focus_in_store(&store, None, FocusModality::Keyboard);
    assert_eq!(scene.hit_test(&store, 94.0, 105.0), None, "blur removes ring");
}
