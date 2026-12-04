//! Taffy vs Yoga parity tests for Slice B Top-Layer Portal Reparenting.

#[path = "support/rect_parity.rs"]
mod rect_parity;
#[path = "support/require_yoga.rs"]
mod require_yoga;

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, SizeConstraints, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Position, Visual,
};
use rect_parity::assert_rect_parity;
use require_yoga::require_yoga_or_skip;

#[test]
fn yoga_matches_taffy_for_closed_open_nested_and_reopened_top_layer_overlays() {
    if !require_yoga_or_skip() {
        return;
    }

    let vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);

    let (card, sib_a, ov, ov_child, nested, sib_b) = {
        let mut tx = store.tx();
        let card = tx.create();
        let sib_a = tx.create();
        let ov = tx.create();
        let ov_child = tx.create();
        let nested = tx.create();
        let sib_b = tx.create();

        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Layout>(sib_a)
            .width(Length::points(100.0))
            .height(Length::points(24.0));
        tx.edit::<Layout>(sib_b)
            .width(Length::points(100.0))
            .height(Length::points(24.0));

        tx.edit::<Layout>(ov)
            .position(Position::Static)
            .width(Length::percent(50.0))
            .height(Length::points(180.0));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE); // starts closed

        tx.edit::<Layout>(ov_child)
            .width(Length::percent(100.0))
            .height(Length::points(50.0));
        tx.edit::<Layout>(nested)
            .width(Length::percent(25.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(nested)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS);

        tx.set_children(ov, &[ov_child, nested]);
        tx.set_children(card, &[sib_a, ov, sib_b]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, sib_a, ov, ov_child, nested, sib_b)
    };

    let nodes = [NodeId::ROOT, card, sib_a, ov, ov_child, nested, sib_b];
    let check_parity = |label: &str, t: &mut LaidOutScene<TaffyStoreLayout>, y: &mut LaidOutScene<YogaLayoutEngine>, store: &NodeStore| {
        for &id in &nodes {
            let tr = t.layout_of(id).expect("taffy rect");
            let yr = y.layout_of(id).expect("yoga rect");
            assert_rect_parity(label, id, tr, yr);
        }
        let sc = SizeConstraints::loose(800.0, f32::INFINITY);
        let tm = t.layout_engine_mut().measure_root(store, NodeId::ROOT, sc, false);
        let ym = y.layout_engine_mut().measure_root(store, NodeId::ROOT, sc, false);
        assert!(
            (tm.width - ym.width).abs() < 1.0 && (tm.height - ym.height).abs() < 1.0,
            "{label} measure_root mismatch: taffy={tm:?} yoga={ym:?}"
        );
    };

    // 1. Closed overlay
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check_parity("closed", &mut taffy, &mut yoga, &store);

    // 2. Open outer modal + nested popover
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!((yoga.layout_of(ov).expect("yoga ov").width - 400.0).abs() < 0.5);
    assert!((yoga.layout_of(nested).expect("yoga nested").width - 200.0).abs() < 0.5);
    check_parity("open+nested", &mut taffy, &mut yoga, &store);

    // 3. Hide card with Display::None
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).display(Display::None);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!(yoga.open_overlays().is_empty());
    check_parity("hidden-ancestor", &mut taffy, &mut yoga, &store);

    // 4. Restore card + close + reopen outer overlay
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).display(Display::Flex);
        tx.edit::<Overlay>(ov).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check_parity("reclosed", &mut taffy, &mut yoga, &store);

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check_parity("reopened", &mut taffy, &mut yoga, &store);
}
