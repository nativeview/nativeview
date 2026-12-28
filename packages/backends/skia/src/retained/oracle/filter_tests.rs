//! Display-list oracle parity tests for `Visual::filter` (`PushFilter` / `PopFilter`) and
//! `Visual::backdrop_filter` (`PaintBackdropFilter`), verifying exact pixel-for-pixel agreement
//! between incremental [`crate::CompositorScene`] replay and [`SkiaBackend::rebuild_display_list`].

use nativeview_abi::SurfaceId;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{Display, Layout, Position, Visibility, Visual};

use super::tests::assert_scene_matches_fresh_display_list;
use crate::{PaintOp, SkiaBackend};

fn setup_backend(w: f32, h: f32) -> SkiaBackend {
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
    );
    backend
}

#[test]
fn oracle_emits_fading_edge_ops_outside_scrollbars_ltr_and_rtl() {
    use nativeview_tables::tables::{Direction, FlexDirection, Scroll, ScrollAxes, Scrollbars};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = setup_backend(200.0, 120.0);

    let (ltr_sc, rtl_sc) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        let ltr = tx.create();
        tx.edit::<Layout>(ltr)
            .width(Length::points(200.0))
            .height(Length::points(60.0));
        tx.edit::<Scroll>(ltr)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Auto)
            .fading_edge_length(20.0);
        let ltr_c = tx.create();
        tx.edit::<Layout>(ltr_c)
            .width(Length::points(200.0))
            .height(Length::points(240.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(ltr_c).background(Rgba::WHITE);
        tx.set_children(ltr, &[ltr_c]);

        let rtl = tx.create();
        tx.edit::<Layout>(rtl)
            .width(Length::points(200.0))
            .height(Length::points(60.0))
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl);
        tx.edit::<Scroll>(rtl)
            .axes(ScrollAxes::Horizontal)
            .scrollbars(Scrollbars::Auto)
            .fading_edge_length(24.0);
        let rtl_c = tx.create();
        tx.edit::<Layout>(rtl_c)
            .width(Length::points(500.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(rtl_c).background(Rgba::rgb(240, 240, 255));
        tx.set_children(rtl, &[rtl_c]);

        tx.set_children(NodeId::ROOT, &[ltr, rtl]);
        tx.commit_into(&mut changes);
        (ltr, rtl)
    };

    backend.commit(&store, &changes).expect("commit");
    backend.set_scroll_offset(&store, ltr_sc, 0.0, 40.0);
    backend.set_scroll_offset(&store, rtl_sc, 0.0, 0.0);

    let oracle_ops = backend.rebuild_display_list(&store).ops.clone();
    let fade_pushes: Vec<_> = oracle_ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::PushFadingEdge { edges, .. } => Some(*edges),
            _ => None,
        })
        .collect();
    assert_eq!(fade_pushes.len(), 2, "oracle must emit PushFadingEdge for both scrollers");
    // LTR vertical scrolled mid-way: top & bottom fade.
    assert!(fade_pushes[0].top > 0.0 && fade_pushes[0].bottom > 0.0);
    // RTL horizontal at scroll_x=0 (right start): left fades, right stays 0.
    assert!(fade_pushes[1].left > 0.0 && fade_pushes[1].right == 0.0);
    assert_scene_matches_fresh_display_list(&mut backend, &store, 200, 120, "fading_edge_ltr_rtl");
}

#[test]
fn oracle_emits_filter_and_backdrop_ops_and_matches_scene_pixel_for_pixel() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = setup_backend(240.0, 160.0);

    let (filtered_node, glass_node, hidden_filtered) = {
        let mut tx = store.tx();
        let stripe = tx.create();
        tx.edit::<Layout>(stripe)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(200.0))
            .height(Length::points(140.0));
        tx.edit::<Visual>(stripe).background(Rgba::rgb(220, 38, 38));

        let filtered = tx.create();
        tx.edit::<Layout>(filtered)
            .position(Position::Absolute)
            .inset_left(Length::points(30.0))
            .inset_top(Length::points(30.0))
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        let filter_res = FilterListRes(FilterList::from_slice(&[
            Filter::Blur(2.0),
            Filter::Invert(1.0),
            Filter::DropShadow {
                x: 4.0,
                y: 4.0,
                blur: 2.0,
                spread: 2.0,
                color: Rgba::new(0, 0, 0, 180),
            },
        ]));
        tx.edit::<Visual>(filtered)
            .background(Rgba::rgb(16, 185, 129))
            .border_radius(8.0)
            .filter(Some(&filter_res));

        let glass = tx.create();
        tx.edit::<Layout>(glass)
            .position(Position::Absolute)
            .inset_left(Length::points(120.0))
            .inset_top(Length::points(30.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        let backdrop_res = FilterListRes(FilterList::from_slice(&[
            Filter::Blur(6.0),
            Filter::Saturate(1.5),
        ]));
        let shape = BoxShapeRes(BoxShape::squircle(12.0));
        tx.edit::<Visual>(glass)
            .background(Rgba::new(255, 255, 255, 80))
            .border_shape(Some(&shape))
            .backdrop_filter(Some(&backdrop_res));

        let hidden = tx.create();
        tx.edit::<Layout>(hidden)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(hidden)
            .visibility(Visibility::Hidden)
            .background(Rgba::rgb(255, 255, 0))
            .filter(Some(&filter_res))
            .backdrop_filter(Some(&backdrop_res));

        tx.set_children(NodeId::ROOT, &[stripe, filtered, glass, hidden]);
        tx.commit_into(&mut changes);
        (filtered, glass, hidden)
    };

    backend.commit(&store, &changes).expect("initial filter commit");

    // Verify oracle emits concrete PushFilter / PopFilter / PaintBackdropFilter ops and elides hidden node.
    let ops = backend.rebuild_display_list(&store).ops.clone();
    let push_count = ops.iter().filter(|op| matches!(op, PaintOp::PushFilter(_))).count();
    let pop_count = ops.iter().filter(|op| matches!(op, PaintOp::PopFilter)).count();
    let backdrop_count = ops.iter().filter(|op| matches!(op, PaintOp::PaintBackdropFilter { .. })).count();
    assert_eq!(push_count, 1, "expected 1 PushFilter op (hidden node elided)");
    assert_eq!(pop_count, 1, "PushFilter / PopFilter must stay balanced");
    assert_eq!(backdrop_count, 1, "expected 1 PaintBackdropFilter op (hidden node elided)");

    assert_scene_matches_fresh_display_list(&mut backend, &store, 240, 160, "initial filter + backdrop");

    // Mutate to morphology + directional blur, and reveal the previously hidden filtered node.
    {
        let mut tx = store.tx();
        let morph = FilterListRes(FilterList::from_slice(&[
            Filter::Dilate { x: 2.0, y: 1.0 },
            Filter::DirectionalBlur { angle: 45.0, blur: 3.0 },
        ]));
        tx.edit::<Visual>(filtered_node).filter(Some(&morph));
        tx.edit::<Visual>(hidden_filtered).visibility(Visibility::Visible);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("mutate morphology + reveal");
    assert_scene_matches_fresh_display_list(
        &mut backend,
        &store,
        240,
        160,
        "morphology + directional blur + revealed",
    );

    // Clear filters and set `display: contents` on glass node: oracle must elide both cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(filtered_node).filter(None);
        tx.edit::<Visual>(hidden_filtered).filter(None).backdrop_filter(None);
        tx.edit::<Layout>(glass_node).display(Display::Contents);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("clear filters + display contents");
    let ops_after = backend.rebuild_display_list(&store).ops.clone();
    assert!(
        !ops_after.iter().any(|op| matches!(
            op,
            PaintOp::PushFilter(_) | PaintOp::PopFilter | PaintOp::PaintBackdropFilter { .. }
        )),
        "cleared and display:contents filters must emit zero filter ops"
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 240, 160, "cleared filters");
}
