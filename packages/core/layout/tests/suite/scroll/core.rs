//! Core tests for `InstantScrollPhysics` default, `Scroll::axes` enforcement, `Shift+Wheel`
//! normalization, `overscroll-behavior` 3x3 chaining & per-axis isolation, Layer-1 CSS scroll
//! anchoring (`overflow-anchor: auto | none`), and custom [`ScrollPhysicsEngine`] contract hooks.

use nativeview_engine::Viewport;
use nativeview_layout::{
    InstantScrollPhysics, LaidOutScene, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult,
    ScrollGestureEnd, ScrollInputKind, ScrollOffsets, ScrollPhysicsEngine, ScrollTimestampMs,
    ScrollTouchPhase, TaffyStoreLayout, normalize_shift_wheel,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, Overflow, OverflowAnchor, OverscrollBehavior, Scroll,
    ScrollAxes, Visual, register_core_tables,
};

pub(super) fn make_single_scroller(
    axes: ScrollAxes,
    vp_w: f32,
    vp_h: f32,
    content_w: f32,
    content_h: f32,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vp_w))
            .height(Length::points(vp_h));
        tx.edit::<Layout>(sc)
            .width(Length::points(vp_w))
            .height(Length::points(vp_h))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(axes).bounce(true);
        tx.edit::<Layout>(child)
            .width(Length::points(content_w))
            .height(Length::points(content_h))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: vp_w,
        height: vp_h,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, sc)
}

#[test]
fn instant_scroll_physics_is_zero_sized_default_with_immediate_clamping() {
    assert_eq!(std::mem::size_of::<InstantScrollPhysics>(), 0);
    let (store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 1000.0);
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.scroll_overscroll(sc), (0.0, 0.0));

    let out = scene.apply_scroll_chain(&store, sc, 0.0, 120.0, ScrollInputKind::DiscreteLines);
    assert!(out.consumed_y && out.any_visual_changed && out.any_clamped_changed);
    assert!(!out.active_physics);
    assert!((scene.scroll_offset(sc).1 - 120.0).abs() < 1e-3);
    assert_eq!(scene.step_scroll_physics(&store, 1.0 / 60.0), (false, false));

    // Past top edge produces zero overscroll and zero active animations.
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -500.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    assert_eq!(scene.scroll_offset(sc).1, 0.0);
    assert_eq!(scene.scroll_overscroll(sc), (0.0, 0.0));
    assert!(!scene.has_active_scroll_physics());
}

#[test]
fn scroll_axes_enforced_across_clamp_delta_and_reconcile() {
    let (mut store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 100.0, 100.0, 500.0, 500.0);
    assert_eq!(
        scene.set_scroll_offset_clamped(&store, sc, 80.0, 120.0),
        (0.0, 120.0, true)
    );
    assert_eq!(
        scene.apply_scroll_delta(&store, sc, 40.0, 30.0),
        (0.0, 150.0, true)
    );

    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Horizontal)
            .requested_scroll_x(Some(90.0))
            .requested_scroll_y(Some(200.0))
            .requested_scroll_seq(1);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert_eq!(scene.scroll_offset(sc), (90.0, 0.0));

    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc).axes(ScrollAxes::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert_eq!(scene.scroll_offset(sc), (0.0, 0.0));
}

#[test]
fn is_scroll_container_recognizes_visual_overflow_responsive_media_and_scroll_axes() {
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::{MediaQuery, RowPatch, StylePatchExt};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain_hidden, vis_auto, media_auto, scroll_none) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(1000.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Row);

        let plain_hidden = tx.create();
        tx.edit::<Layout>(plain_hidden)
            .width(Length::points(100.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(plain_hidden)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let vis_auto = tx.create();
        tx.edit::<Layout>(vis_auto)
            .width(Length::points(100.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(vis_auto)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Auto);

        let media_auto = tx.create();
        tx.edit::<Layout>(media_auto)
            .width(Length::points(100.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(media_auto)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(899)),
            RowPatch::new().overflow_y(Overflow::Auto),
        )]);
        tx.edit::<Responsive>(media_auto).style_rules(Some(&rules));

        let scroll_none = tx.create();
        tx.edit::<Layout>(scroll_none)
            .width(Length::points(100.0))
            .height(Length::points(200.0));
        tx.edit::<Scroll>(scroll_none).axes(ScrollAxes::None);

        tx.set_children(NodeId::ROOT, &[plain_hidden, vis_auto, media_auto, scroll_none]);
        tx.commit_into(&mut changes);
        (plain_hidden, vis_auto, media_auto, scroll_none)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 1000.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);

    assert!(!scene.is_scroll_container(&store, plain_hidden));
    assert!(scene.is_scroll_container(&store, vis_auto));
    assert!(!scene.is_scroll_container(&store, media_auto));
    assert!(!scene.is_scroll_container(&store, scroll_none));
    assert_eq!(scene.hit_test_scroll_container(&store, 50.0, 50.0), None);
    assert_eq!(scene.hit_test_scroll_container(&store, 150.0, 50.0), Some(vis_auto));
    assert_eq!(scene.hit_test_scroll_container(&store, 250.0, 50.0), None);
    assert_eq!(scene.hit_test_scroll_container(&store, 350.0, 50.0), None);

    // Narrow viewport (< 900px) activates the `@media (max-width: 899)` `overflow_y: Auto` rule.
    scene.set_viewport(Viewport {
        width: 390.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &ChangeSet::default());
    assert!(scene.is_scroll_container(&store, media_auto));
    let r = scene.layout_of(media_auto).expect("media_auto rect");
    assert_eq!(
        scene.hit_test_scroll_container(&store, r.x + r.width * 0.5, r.y + r.height * 0.5),
        Some(media_auto)
    );
}

#[test]
fn shift_wheel_normalization_matrix_and_zero_macos_double_swap() {
    assert_eq!(normalize_shift_wheel(0.0, 40.0, true), (40.0, 0.0));
    assert_eq!(normalize_shift_wheel(0.0, -48.0, true), (-48.0, 0.0));
    assert_eq!(normalize_shift_wheel(40.0, 0.0, true), (40.0, 0.0));
    assert_eq!(normalize_shift_wheel(12.0, 30.0, true), (12.0, 30.0));
    assert_eq!(normalize_shift_wheel(0.0, 40.0, false), (0.0, 40.0));
    assert_eq!(normalize_shift_wheel(f32::NAN, 40.0, true), (40.0, 0.0));
    assert_eq!(normalize_shift_wheel(0.0, f32::INFINITY, true), (0.0, 0.0));
}

#[test]
fn instant_overscroll_behavior_chaining_and_per_axis_isolation() {
    for inner_ob in [
        OverscrollBehavior::Auto,
        OverscrollBehavior::Contain,
        OverscrollBehavior::None,
    ] {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (outer, inner) = {
            let mut tx = store.tx();
            let outer = tx.create();
            let inner = tx.create();
            let leaf = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(200.0))
                .height(Length::points(200.0));
            tx.edit::<Layout>(outer)
                .width(Length::points(200.0))
                .height(Length::points(200.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(outer)
                .axes(ScrollAxes::Vertical)
                .overscroll_behavior_y(OverscrollBehavior::Auto);
            tx.edit::<Layout>(inner)
                .width(Length::points(200.0))
                .height(Length::points(500.0))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(inner)
                .axes(ScrollAxes::Vertical)
                .overscroll_behavior_y(inner_ob);
            tx.edit::<Layout>(leaf)
                .width(Length::points(200.0))
                .height(Length::points(900.0))
                .flex_shrink(0.0);
            tx.set_children(inner, &[leaf]);
            tx.set_children(outer, &[inner]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            (outer, inner)
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 200.0,
            height: 200.0,
            scale_factor: 1.0,
        });
        scene.commit_frame(&store, &changes);
        let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 100.0);
        let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 0.0);

        let _ = scene.apply_scroll_chain(&store, inner, 0.0, -50.0, ScrollInputKind::Instant);
        match inner_ob {
            OverscrollBehavior::Auto => {
                assert!((scene.scroll_offset(outer).1 - 50.0).abs() < 0.1);
            }
            OverscrollBehavior::Contain | OverscrollBehavior::None => {
                assert!((scene.scroll_offset(outer).1 - 100.0).abs() < 0.1);
            }
        }
    }

    // Horizontal carousel with `overscroll-behavior: contain` never blocks vertical outer feed.
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (v_feed, h_carousel) = {
        let mut tx = store.tx();
        let v_feed = tx.create();
        let h_carousel = tx.create();
        let wide_child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(v_feed)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(v_feed).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(h_carousel)
            .width(Length::points(200.0))
            .height(Length::points(600.0))
            .flex_shrink(0.0);
        tx.edit::<Scroll>(h_carousel)
            .axes(ScrollAxes::Horizontal)
            .overscroll_behavior_x(OverscrollBehavior::Contain)
            .overscroll_behavior_y(OverscrollBehavior::Contain);
        tx.edit::<Layout>(wide_child)
            .width(Length::points(800.0))
            .height(Length::points(600.0))
            .flex_shrink(0.0);
        tx.set_children(h_carousel, &[wide_child]);
        tx.set_children(v_feed, &[h_carousel]);
        tx.set_children(NodeId::ROOT, &[v_feed]);
        tx.commit_into(&mut changes);
        (v_feed, h_carousel)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.apply_scroll_chain(&store, h_carousel, 0.0, 60.0, ScrollInputKind::Instant);
    assert!((scene.scroll_offset(v_feed).1 - 60.0).abs() < 0.1);
}

#[test]
fn custom_scroll_physics_engine_contract_hooks_work_on_laid_out_scene() {
    struct LinearStepEngine {
        active_node: Option<(NodeId, f32, f32)>,
    }

    impl ScrollPhysicsEngine for LinearStepEngine {
        fn on_scroll_delta(
            &mut self,
            ctx: &ScrollContainerCtx<'_>,
            dx: f32,
            dy: f32,
            kind: ScrollInputKind,
            out: &mut ScrollDeltaResult,
        ) {
            InstantScrollPhysics.on_scroll_delta(ctx, dx, dy, kind, out);
            if matches!(kind, ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Moved, .. })
                && out.clamped_changed
            {
                self.active_node = Some((ctx.node, out.next_offset.1, ctx.max_offset.1));
            }
        }

        fn on_gesture_end(
            &mut self,
            _store: &NodeStore,
            _bounds: &dyn ScrollBoundsLookup,
            _scroll: &mut ScrollOffsets,
            _now_ms: ScrollTimestampMs,
            end: ScrollGestureEnd,
            _out_visual: &mut Vec<NodeId>,
            _out_clamped: &mut Vec<NodeId>,
        ) {
            if end.cancelled {
                self.active_node = None;
            }
        }

        fn step(
            &mut self,
            _store: &NodeStore,
            _bounds: &dyn ScrollBoundsLookup,
            scroll: &mut ScrollOffsets,
            dt_s: f32,
            out_visual: &mut Vec<NodeId>,
            out_clamped: &mut Vec<NodeId>,
        ) -> bool {
            let Some((id, mut y, max_y)) = self.active_node else {
                return false;
            };
            y = (y + 100.0 * dt_s).min(max_y);
            scroll.set_raw(id, 0.0, y);
            out_visual.push(id);
            out_clamped.push(id);
            if y >= max_y - 0.1 {
                self.active_node = None;
                false
            } else {
                self.active_node = Some((id, y, max_y));
                true
            }
        }

        fn has_active(&self) -> bool {
            self.active_node.is_some()
        }

        fn px_per_line(&self) -> f32 {
            64.0
        }

        fn cancel_node(&mut self, node: NodeId) {
            if self.active_node.is_some_and(|(id, _, _)| id == node) {
                self.active_node = None;
            }
        }

        fn clear(&mut self) {
            self.active_node = None;
        }
    }

    let (store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 400.0);
    scene.set_scroll_physics(Box::new(LinearStepEngine { active_node: None }));
    assert_eq!(scene.scroll_px_per_line(), 64.0);

    let out = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        20.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 16,
        },
    );
    assert!(out.active_physics);
    let (active, vis) = scene.step_scroll_physics(&store, 0.5);
    assert!(active && vis);
    assert!((scene.scroll_offset(sc).1 - 70.0).abs() < 1e-2);
    assert!(scene.last_physics_clamped_changed().contains(&sc));

    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 10.0);
    assert!(!scene.has_active_scroll_physics());
}

#[test]
fn layer1_scroll_anchoring_pins_visible_item_and_gates_clip_and_hidden_subtrees() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (banner, scroller, wrapper, mut items) = {
        let mut tx = store.tx();
        let banner = tx.create();
        let sc = tx.create();
        let wrap = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(banner)
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(wrap)
            .width(Length::points(300.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let mut items = Vec::new();
        for _ in 0..20 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(wrap, &items);
        tx.set_children(sc, &[wrap]);
        tx.set_children(NodeId::ROOT, &[banner, sc]);
        tx.commit_into(&mut changes);
        (banner, sc, wrap, items)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 600.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 250.0);
    let _ = scene.reconcile_scroll_offsets(&store);

    let anchor_item = items[5];
    let screen_y_before = scene.layout_of(anchor_item).unwrap().y
        - scene.layout_of(scroller).unwrap().y
        - scene.scroll_offset(scroller).1;

    // 1. Prepend 180px above visible viewport -> scroll_y shifts 250 -> 430.
    {
        let mut tx = store.tx();
        let mut prepended = Vec::new();
        for h in [35.0f32, 65.0, 80.0] {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(h))
                .flex_shrink(0.0);
            prepended.push(n);
        }
        prepended.extend_from_slice(&items);
        items = prepended;
        tx.set_children(wrapper, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    let screen_y_after = scene.layout_of(anchor_item).unwrap().y
        - scene.layout_of(scroller).unwrap().y
        - scene.scroll_offset(scroller).1;
    assert!((screen_y_after - screen_y_before).abs() <= 1.0);
    assert!((scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0);

    // 2. Growing banner above scroller shifts container itself -> delta == 0.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(banner).height(Length::points(120.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0);

    // 3. `OverflowAnchor::None` disables compensation cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller)
            .overflow_anchor(OverflowAnchor::None);
        let extra = tx.create();
        tx.edit::<Layout>(extra)
            .width(Length::points(300.0))
            .height(Length::points(90.0))
            .flex_shrink(0.0);
        items.insert(0, extra);
        tx.set_children(wrapper, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0);
}

#[test]
fn scroll_anchor_gates_unscrolled_axis_stops_at_clip_boxes_and_skips_hidden_subtrees() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, clip_box, clipped_inner, mid_wrap, item_a, item_b) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        let clip_box = tx.create();
        let clipped_inner = tx.create();
        let mid_wrap = tx.create();
        let item_a = tx.create();
        let item_b = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(scroller)
            .width(Length::points(240.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Both);
        tx.edit::<Layout>(clip_box)
            .width(Length::points(600.0))
            .height(Length::points(260.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(clip_box).overflow_y(Overflow::Hidden);
        tx.edit::<Layout>(clipped_inner)
            .width(Length::points(600.0))
            .height(Length::points(40.0))
            .margin_top(Length::points(120.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(mid_wrap)
            .width(Length::points(600.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(item_a)
            .width(Length::points(600.0))
            .height(Length::points(160.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(item_b)
            .width(Length::points(600.0))
            .height(Length::points(600.0))
            .flex_shrink(0.0);
        tx.set_children(clip_box, &[clipped_inner]);
        tx.set_children(mid_wrap, &[item_a]);
        tx.set_children(scroller, &[clip_box, mid_wrap, item_b]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, clip_box, clipped_inner, mid_wrap, item_a, item_b)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);

    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 100.0);
    {
        let mut tx = store.tx();
        let top_spacer = tx.create();
        tx.edit::<Layout>(top_spacer)
            .width(Length::points(600.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(clip_box).margin_left(Length::points(50.0));
        tx.edit::<Layout>(clipped_inner).margin_top(Length::points(180.0));
        tx.set_children(scroller, &[top_spacer, clip_box, mid_wrap, item_b]);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    let (sx, sy) = scene.scroll_offset(scroller);
    assert!(sx.abs() < 0.5);
    assert!((sy - 160.0).abs() <= 1.0);

    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 330.0);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(mid_wrap).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(scroller).1 - 170.0).abs() <= 1.0);

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(mid_wrap).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 330.0);
    scene.capture_scroll_anchors(&store);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(mid_wrap).display(Display::None);
        tx.commit_into(&mut changes);
    }
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(scroller).1 - 330.0).abs() <= 1.0);
    let _ = item_a;
}

/// Overlay scrollbar thumb geometry and thumb-drag mapping shared by self-drawing backends (Skia,
/// Windows D2D via `nv_scrollbar_*`).
mod scrollbar_thumbs {
    use nativeview_engine::LayoutRect;
    use nativeview_layout::{for_each_scrollbar_thumb_geom, scrollbar_thumb_drag_offset};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
        LayoutRect { x, y, width, height }
    }

    fn thumbs(r: LayoutRect, scroll: (f32, f32), content: (f32, f32)) -> Vec<(LayoutRect, f32)> {
        let mut out = Vec::new();
        for_each_scrollbar_thumb_geom(r, scroll, content, (0.0, 0.0), |t, rad| out.push((t, rad)));
        out
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn no_overflow_has_no_thumb_and_drag_keeps_offset() {
        let r = rect(0.0, 0.0, 100.0, 200.0);
        assert!(thumbs(r, (0.0, 0.0), (100.0, 200.0)).is_empty());
        assert!(thumbs(r, (0.0, 0.0), (100.4, 200.4)).is_empty()); // sub-half-pixel overflow
        assert_eq!(scrollbar_thumb_drag_offset(r, (100.0, 200.0), true, 0.0, 50.0), 0.0);
        assert_eq!(scrollbar_thumb_drag_offset(r, (100.0, 200.0), false, 0.0, 50.0), 0.0);
    }

    #[test]
    fn vertical_thumb_tracks_offset_and_drag_inverts_it() {
        let r = rect(0.0, 0.0, 100.0, 200.0);
        let content = (100.0, 800.0);
        // track = 200 - 2 * 3 = 194, thumb = 194 * 200 / 800 = 48.5, travel = 145.5, max = 600.
        let top = thumbs(r, (0.0, 0.0), content);
        assert_eq!(top.len(), 1);
        let (t, rad) = top[0];
        assert!(close(t.x, 91.0) && close(t.y, 3.0) && close(t.width, 6.0) && close(t.height, 48.5));
        assert!(close(rad, 3.0));
        let (end, _) = thumbs(r, (0.0, 600.0), content)[0];
        assert!(close(end.y, 3.0 + 194.0 - 48.5));
        // Dragging the thumb by its travel spans the whole range; halfway lands mid-range.
        assert!(close(scrollbar_thumb_drag_offset(r, content, true, 0.0, 145.5), 600.0));
        assert!(close(scrollbar_thumb_drag_offset(r, content, true, 0.0, 72.75), 300.0));
        assert!(close(scrollbar_thumb_drag_offset(r, content, true, 300.0, -72.75), 0.0));
        // Clamped at both ends; the horizontal axis does not overflow.
        assert_eq!(scrollbar_thumb_drag_offset(r, content, true, 100.0, -1_000.0), 0.0);
        assert_eq!(scrollbar_thumb_drag_offset(r, content, true, 100.0, 1_000.0), 600.0);
        assert_eq!(scrollbar_thumb_drag_offset(r, content, false, 0.0, 40.0), 0.0);
        // The thumb position at the dragged offset moved by exactly the pointer delta.
        let dragged = scrollbar_thumb_drag_offset(r, content, true, 0.0, 30.0);
        let (moved, _) = thumbs(r, (0.0, dragged), content)[0];
        assert!(close(moved.y - top[0].0.y, 30.0));
    }

    #[test]
    fn both_axes_reserve_the_corner_and_map_independently() {
        let r = rect(10.0, 20.0, 100.0, 100.0);
        let content = (400.0, 400.0);
        // track = 100 - 6 - 9 (corner) = 85, thumb = max(85 / 4, 20) = 21.25, travel = 63.75.
        let both = thumbs(r, (0.0, 0.0), content);
        assert_eq!(both.len(), 2);
        let (v, _) = both[0];
        let (h, _) = both[1];
        assert!(close(v.x, 101.0) && close(v.y, 23.0) && close(v.height, 21.25));
        assert!(close(h.y, 111.0) && close(h.x, 13.0) && close(h.width, 21.25));
        assert!(close(scrollbar_thumb_drag_offset(r, content, true, 0.0, 63.75), 300.0));
        assert!(close(scrollbar_thumb_drag_offset(r, content, false, 0.0, 63.75), 300.0));
    }

    #[test]
    fn min_thumb_length_and_non_finite_input() {
        let r = rect(0.0, 0.0, 100.0, 200.0);
        let content = (100.0, 10_000.0);
        let (t, _) = thumbs(r, (0.0, 0.0), content)[0];
        assert!(close(t.height, 20.0));
        // travel = 194 - 20 = 174 maps onto 9800.
        assert!(close(scrollbar_thumb_drag_offset(r, content, true, 0.0, 87.0), 4_900.0));
        assert_eq!(scrollbar_thumb_drag_offset(r, content, true, 12.0, f32::NAN), 12.0);
        assert!(scrollbar_thumb_drag_offset(r, content, true, f32::NAN, 1.0).is_nan());
    }
}

/// Requests `y` for `sc` as its next request, held or not.
pub(super) fn request(store: &mut NodeStore, sc: NodeId, seq: u32, y: f32, held: bool) -> ChangeSet {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Scroll>(sc)
        .requested_scroll_y(Some(y))
        .requested_scroll_seq(seq)
        .requested_scroll_held_seq(if held { seq } else { 0 });
    tx.commit_into(&mut changes);
    changes
}

pub(super) fn resize_content(store: &mut NodeStore, sc: NodeId, height: f32) -> ChangeSet {
    let mut changes = ChangeSet::default();
    let child = store.children(sc)[0];
    let mut tx = store.tx();
    tx.edit::<Layout>(child).height(Length::points(height));
    tx.commit_into(&mut changes);
    changes
}

#[test]
fn a_held_request_follows_growing_content_until_it_is_reached() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 300.0);
    let changes = request(&mut store, sc, 1, 700.0, true);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_offset(sc).1, 100.0);
    for (content, offset) in [(500.0, 300.0), (220.0, 20.0), (600.0, 400.0), (2000.0, 700.0)] {
        let changes = resize_content(&mut store, sc, content);
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.scroll_offset(sc).1, offset, "content {content}");
    }
    // Reached once, it is an offset like any other.
    let changes = resize_content(&mut store, sc, 400.0);
    scene.commit_frame(&store, &changes);
    let changes = resize_content(&mut store, sc, 2000.0);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_offset(sc).1, 200.0);
}

/// The app does not want to go there any more. The container stays, also if its content comes with the same frame.
#[test]
fn a_held_request_that_is_let_go_stays_where_it_is() {
    for is_same_frame in [false, true] {
        let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 300.0);
        let changes = request(&mut store, sc, 1, 700.0, true);
        scene.commit_frame(&store, &changes);
        let mut changes = ChangeSet::default();
        let child = store.children(sc)[0];
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc).requested_scroll_held_seq(0);
        if is_same_frame {
            tx.edit::<Layout>(child).height(Length::points(2000.0));
        }
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        let changes = resize_content(&mut store, sc, 2000.0);
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.scroll_offset(sc).1, 100.0, "{is_same_frame}");
    }
}

#[test]
fn a_request_that_is_not_held_is_applied_once() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 300.0);
    let changes = request(&mut store, sc, 1, 700.0, false);
    scene.commit_frame(&store, &changes);
    let changes = resize_content(&mut store, sc, 2000.0);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_offset(sc).1, 100.0);
}

#[test]
fn the_user_and_a_newer_request_end_a_held_one() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 400.0);
    let changes = request(&mut store, sc, 1, 700.0, true);
    scene.commit_frame(&store, &changes);
    let _ = scene.apply_scroll_chain(&store, sc, 0.0, -50.0, ScrollInputKind::DiscreteLines);
    let changes = resize_content(&mut store, sc, 2000.0);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_offset(sc).1, 150.0);

    let changes = resize_content(&mut store, sc, 400.0);
    scene.commit_frame(&store, &changes);
    let changes = request(&mut store, sc, 2, 700.0, true);
    scene.commit_frame(&store, &changes);
    let changes = request(&mut store, sc, 3, 40.0, false);
    scene.commit_frame(&store, &changes);
    let changes = resize_content(&mut store, sc, 2000.0);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_offset(sc).1, 40.0);
}

#[test]
fn responsive_scroll_snap_container_axis_strictness_and_padding_follow_cascade() {
    use nativeview_layout::ScrollAxis;
    use nativeview_store::RowPatch;
    use nativeview_tables::StylePatchExt;
    use nativeview_tables::container::ContainerQuery;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{
        ContainerType, Responsive, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStrictness,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (wrapper, sc) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(200.0));
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .container_type(ContainerType::InlineSize);
        // No base `Scroll` row: overflow: scroll via `Visual`, with snap axis, strictness, and
        // scroll-padding driven purely by `@media` / `@container` rules!
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Responsive>(sc).style_rules(Some(&StyleRules::new(vec![
            // Wide viewport (>= 500px): Y proximity snap with 20px top scroll-padding.
            StyleRule::media(
                MediaQuery::min_width(500),
                RowPatch::new()
                    .scroll_snap_axis(ScrollSnapAxis::Y)
                    .scroll_snap_strictness(ScrollSnapStrictness::Proximity)
                    .scroll_padding_top(20.0),
            ),
            // Narrow container (<= 350px): upgrades to Mandatory snap with 0px top padding.
            StyleRule::container(
                ContainerQuery::max_width(350),
                RowPatch::new()
                    .scroll_snap_axis(ScrollSnapAxis::Y)
                    .scroll_snap_strictness(ScrollSnapStrictness::Mandatory)
                    .scroll_padding_top(0.0),
            ),
        ])));
        let mut items = Vec::new();
        for _ in 0..4 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(400.0))
                .height(Length::points(200.0))
                .flex_shrink(0.0);
            tx.edit::<Responsive>(item).style_rules(Some(&StyleRules::new(vec![
                StyleRule::media(
                    MediaQuery::min_width(300),
                    RowPatch::new().scroll_snap_align(ScrollSnapAlign::Start),
                ),
            ])));
            items.push(item);
        }
        tx.set_children(sc, &items);
        tx.set_children(wrapper, &[sc]);
        tx.set_children(NodeId::ROOT, &[wrapper]);
        tx.commit_into(&mut changes);
        (wrapper, sc)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    // 1. Viewport 400px (< 500) and container 400px (> 350): neither rule matches -> no snap.
    scene.set_viewport(Viewport { width: 400.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.resolve_scroll_snap(&store, sc, ScrollAxis::Y, 100.0, 100.0, 0.0), None);
    assert_eq!(scene.active_scroll_snap_index(&store, sc), None);

    // 2. Viewport 600px (>= 500): @media Y + Proximity + 20px top padding applies even with no base Scroll row.
    //    At projected = 100px, nearest snap target is 180px (200 - 20), dist = 80px > proximity threshold (60px) -> None;
    //    at projected = 160px, dist = 20px <= 60px -> snaps to 180px (item 1).
    scene.set_viewport(Viewport { width: 600.0, height: 200.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(scene.resolve_scroll_snap(&store, sc, ScrollAxis::Y, 100.0, 100.0, 0.0), None);
    let prox = scene
        .resolve_scroll_snap(&store, sc, ScrollAxis::Y, 160.0, 160.0, 0.0)
        .expect("proximity snap within threshold under @media");
    assert!((prox.offset - 180.0).abs() < 0.5, "expected 200 - 20 padding = 180, got {}", prox.offset);
    assert_eq!(prox.item_index.raw(), 1);
    assert_eq!(scene.active_scroll_snap_index(&store, sc), Some(0));

    // 3. Shrink container to 320px (<= 350): @container upgrades to Mandatory + 0px padding.
    //    Midpoint projected = 110px (beyond proximity threshold) MUST now snap to 200px (item 1)!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(wrapper).width(Length::points(320.0));
        tx.edit::<Layout>(sc).width(Length::points(320.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let mand = scene
        .resolve_scroll_snap(&store, sc, ScrollAxis::Y, 110.0, 110.0, 0.0)
        .expect("mandatory snap under @container must capture midpoint offset");
    assert!((mand.offset - 200.0).abs() < 0.5, "expected 200px under 0px padding, got {}", mand.offset);
    assert_eq!(mand.item_index.raw(), 1);
}
