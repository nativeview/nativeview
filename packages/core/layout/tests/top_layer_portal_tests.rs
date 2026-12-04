//! Falsifying tests for Slice B Top-Layer Portal Reparenting in `TaffyStoreLayout` & `LaidOutScene`:
//! 1. Closed overlay collapses to `0x0` with zero flex/flow push on siblings.
//! 2. Open overlay nested inside a narrow `120px` `overflow: hidden` + `Transform2D::rotate` card
//!    hoists to root viewport containing block (`800x600`) and computes full width/height.
//! 3. Nested open overlay inside an open overlay both hoist in DFS order against viewport CB.
//! 4. Hidden DOM ancestor (`Display::None` or closed outer overlay) suppresses hoisting.
//! 5. `measure_root` dry-run intrinsic measurement ignores open overlays.
//! 6. `mark_dirty` inside a hoisted open overlay invalidates `caches[root]` so relayout runs.
//! 7. Scroll chaining inside a scrollable open overlay stops at the overlay root (never chains into
//!    a background DOM scroll container) and modal overlays block stale latched background scroll.

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, ScrollInputKind, ScrollTouchPhase, SizeConstraints, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement, Position, Scroll, Transform, Visual,
};

fn make_scene() -> LaidOutScene<TaffyStoreLayout> {
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    });
    scene
}

#[test]
fn closed_overlay_has_zero_size_and_zero_sibling_push_and_open_hoists_to_viewport_cb() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut scene = make_scene();

    let (card, sib_before, ov, sib_after, ov_child) = {
        let mut tx = store.tx();
        let card = tx.create();
        let sib_before = tx.create();
        let ov = tx.create();
        let ov_child = tx.create();
        let sib_after = tx.create();

        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Transform>(card).rotate_deg(15.0);

        tx.edit::<Layout>(sib_before)
            .width(Length::points(100.0))
            .height(Length::points(24.0));
        tx.edit::<Layout>(sib_after)
            .width(Length::points(100.0))
            .height(Length::points(24.0));

        // 50% width on overlay: inside narrow 120px card it would be 60px,
        // but hoisted to 800x600 viewport CB it MUST resolve to 400px!
        tx.edit::<Layout>(ov)
            .position(Position::Static)
            .width(Length::percent(50.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(ov_child)
            .width(Length::percent(100.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::BACKDROP_SCRIM); // closed

        tx.set_children(ov, &[ov_child]);
        tx.set_children(card, &[sib_before, ov, sib_after]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, sib_before, ov, sib_after, ov_child)
    };

    scene.commit_frame(&store, &changes);
    let r_before = scene.layout_of(sib_before).expect("sib_before");
    let r_after = scene.layout_of(sib_after).expect("sib_after");
    let r_ov_closed = scene.layout_of(ov).expect("closed overlay rect");
    assert_eq!((r_ov_closed.width, r_ov_closed.height), (0.0, 0.0));
    assert!(
        (r_after.y - (r_before.y + r_before.height)).abs() < 0.01,
        "closed overlay must push siblings by 0px: before={r_before:?} after={r_after:?}"
    );
    assert!(scene.open_overlays().is_empty());

    // Open the overlay: siblings STILL do not move, and overlay sizes against 800x600 viewport CB!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).options(
            OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS,
        );
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    let r_after_open = scene.layout_of(sib_after).expect("sib_after open");
    assert!(
        (r_after_open.y - r_after.y).abs() < 0.01,
        "hoisted open overlay must not disturb DOM siblings"
    );
    let r_ov_open = scene.layout_of(ov).expect("open overlay rect");
    assert!(
        (r_ov_open.width - 400.0).abs() < 0.5 && (r_ov_open.height - 200.0).abs() < 0.5,
        "open overlay must size against 800x600 viewport CB (50% = 400px), got {r_ov_open:?}"
    );
    let r_child = scene.layout_of(ov_child).expect("ov_child rect");
    assert!(
        (r_child.width - 400.0).abs() < 0.5,
        "overlay child 100% must inherit 400px overlay width, got {r_child:?}"
    );
    let ro = scene.resolved_overlay(ov).expect("resolved overlay");
    assert!(ro.is_modal && ro.has_backdrop_scrim && ro.light_dismiss);
    assert!((ro.origin_x - 200.0).abs() < 1.0 && (ro.origin_y - 200.0).abs() < 1.0);

    // `measure_root` must ignore open overlays so intrinsic height == card height (100px), not 200px!
    let m = scene.layout_engine_mut().measure_root(
        &store,
        NodeId::ROOT,
        SizeConstraints::loose(800.0, f32::INFINITY),
        false,
    );
    assert!(
        (m.height - 100.0).abs() < 0.5 && m.width <= 120.5,
        "measure_root must exclude open overlays: got {m:?}, card={:?}",
        scene.layout_of(card)
    );

    // Mutate child size inside the hoisted overlay: `mark_dirty` must invalidate `caches[root]`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(ov_child).height(Length::points(90.0));
        tx.commit_into(&mut changes);
    }
    assert!(scene.commit_frame(&store, &changes).layout_ran);
    let r_child2 = scene.layout_of(ov_child).expect("ov_child updated");
    assert!(
        (r_child2.height - 90.0).abs() < 0.5,
        "mark_dirty inside hoisted overlay must relayout child to 90px, got {r_child2:?}"
    );
}

#[test]
fn nested_open_overlays_and_hidden_dom_ancestor_suppression() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut scene = make_scene();

    let (wrapper, outer_ov, inner_ov) = {
        let mut tx = store.tx();
        let wrapper = tx.create();
        let outer_ov = tx.create();
        let inner_ov = tx.create();

        tx.edit::<Layout>(wrapper)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Layout>(outer_ov)
            .width(Length::points(300.0))
            .height(Length::points(220.0));
        tx.edit::<Overlay>(outer_ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);

        tx.edit::<Layout>(inner_ov)
            .width(Length::percent(25.0)) // 25% of 800 = 200px when hoisted to root!
            .height(Length::points(60.0));
        tx.edit::<Overlay>(inner_ov)
            .layer(OverlayLayer::Popover)
            .placement(OverlayPlacement::BottomStart)
            .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS);

        tx.set_children(outer_ov, &[inner_ov]);
        tx.set_children(wrapper, &[outer_ov]);
        tx.set_children(NodeId::ROOT, &[wrapper]);
        tx.commit_into(&mut changes);
        (wrapper, outer_ov, inner_ov)
    };

    scene.commit_frame(&store, &changes);
    let open = scene.open_overlays();
    assert_eq!(open.len(), 2, "both outer modal and nested popover open");
    assert_eq!(open[0].node, outer_ov);
    assert_eq!(open[1].node, inner_ov);
    let r_inner = scene.layout_of(inner_ov).expect("inner_ov");
    assert!(
        (r_inner.width - 200.0).abs() < 0.5,
        "nested open overlay must size against 800px viewport CB, got {r_inner:?}"
    );

    // Closing outer overlay must suppress nested inner overlay even though inner has OPEN set!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(outer_ov).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        scene.open_overlays().is_empty(),
        "closed outer overlay must suppress nested open overlay"
    );

    // Reopen outer, then hide `wrapper` with Display::None -> both suppressed!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(outer_ov)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.edit::<Layout>(wrapper).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        scene.open_overlays().is_empty(),
        "Display::None DOM ancestor must suppress hoisted overlays"
    );
}

#[test]
fn scroll_chain_stops_at_open_overlay_root_and_modal_blocks_latched_background_scroll() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut scene = make_scene();

    let (page_scroll, dlg, dlg_scroll) = {
        let mut tx = store.tx();
        let page_scroll = tx.create();
        let page_tall = tx.create();
        let dlg = tx.create();
        let dlg_scroll = tx.create();
        let dlg_tall = tx.create();

        tx.edit::<Layout>(page_scroll)
            .width(Length::points(800.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(page_scroll);
        tx.edit::<Layout>(page_tall)
            .width(Length::points(800.0))
            .height(Length::points(2000.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(dlg)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Overlay>(dlg)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);

        tx.edit::<Layout>(dlg_scroll)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(dlg_scroll);
        tx.edit::<Layout>(dlg_tall)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);

        tx.set_children(dlg_scroll, &[dlg_tall]);
        tx.set_children(dlg, &[dlg_scroll]);
        tx.set_children(page_scroll, &[page_tall, dlg]);
        tx.set_children(NodeId::ROOT, &[page_scroll]);
        tx.commit_into(&mut changes);
        (page_scroll, dlg, dlg_scroll)
    };

    scene.commit_frame(&store, &changes);

    // Scroll inside dialog past its bottom (max = 200): dialog scrolls to 200, page_scroll stays 0!
    let _ = scene.apply_scroll_chain(&store, dlg_scroll, 0.0, 500.0, ScrollInputKind::Instant);
    assert_eq!(scene.scroll_offset(dlg_scroll).1, 200.0);
    assert_eq!(
        scene.scroll_offset(page_scroll).1,
        0.0,
        "scroll inside open overlay must NEVER chain into DOM ancestor page_scroll"
    );

    // Close modal, start a trackpad gesture on page_scroll, reopen modal mid-gesture, then send Moved:
    // stale background latch MUST NOT scroll page_scroll behind the newly-opened modal!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.apply_scroll_chain(
        &store,
        page_scroll,
        0.0,
        30.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 100,
        },
    );
    assert_eq!(scene.scroll_offset(page_scroll).1, 30.0);

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.apply_scroll_chain(
        &store,
        NodeId::NULL,
        0.0,
        80.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 116,
        },
    );
    assert_eq!(
        scene.scroll_offset(page_scroll).1,
        30.0,
        "stale background scroll latch must be blocked once a modal overlay opens"
    );
}
