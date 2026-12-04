//! Unit & property tests for Tier-1 scroll physics, `Scroll::axes` enforcement, `Shift+Wheel`,
//! `overscroll-behavior` 3x3 chaining matrix, macOS no-double-momentum rule, `reduced_motion`,
//! and Layer-1 CSS scroll anchoring (`overflow-anchor: auto | none`).

use nativeview_engine::Viewport;
use nativeview_layout::{
    AxisPhase, LaidOutScene, MAX_ACTIVE_SCROLL_ENTRIES, ScrollInputKind, ScrollPhysicsProfile,
    ScrollTouchPhase, TaffyStoreLayout, normalize_shift_wheel, rubber_band_forward,
    rubber_band_inverse,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, Overflow, OverflowAnchor, OverscrollBehavior, Scroll,
    ScrollAxes, Visual, register_core_tables,
};

fn make_single_scroller(
    axes: ScrollAxes,
    vp_w: f32,
    vp_h: f32,
    content_w: f32,
    content_h: f32,
) -> (NodeStore, LaidOutScene, NodeId) {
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
fn scroll_axes_enforced_across_clamp_delta_and_reconcile() {
    // Vertical pins x == 0.
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 100.0, 100.0, 500.0, 500.0);
    assert_eq!(scene.set_scroll_offset_clamped(&store, sc, 80.0, 120.0), (0.0, 120.0, true));
    assert_eq!(scene.apply_scroll_delta(&store, sc, 40.0, 30.0), (0.0, 150.0, true));

    // Horizontal pins y == 0.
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

    // None pins both x == 0 and y == 0.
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
fn shift_wheel_normalization_matrix_and_zero_macos_double_swap() {
    // Standard Windows/Linux Shift+VerticalWheel -> horizontal.
    assert_eq!(normalize_shift_wheel(0.0, 40.0, true), (40.0, 0.0));
    assert_eq!(normalize_shift_wheel(0.0, -48.0, true), (-48.0, 0.0));
    // macOS AppKit pre-swapped Shift+Wheel already has dx != 0, dy == 0 -> NO double-swap!
    assert_eq!(normalize_shift_wheel(40.0, 0.0, true), (40.0, 0.0));
    // 2-axis trackpad with Shift held (both dx and dy non-zero) -> preserved.
    assert_eq!(normalize_shift_wheel(12.0, 30.0, true), (12.0, 30.0));
    // Unshifted vertical wheel -> untouched (even over horizontal carousel).
    assert_eq!(normalize_shift_wheel(0.0, 40.0, false), (0.0, 40.0));
    // Non-finite inputs sanitized to 0.
    assert_eq!(normalize_shift_wheel(f32::NAN, 40.0, true), (40.0, 0.0));
    assert_eq!(normalize_shift_wheel(0.0, f32::INFINITY, true), (0.0, 0.0));
}

#[test]
fn rubber_band_forward_inverse_roundtrip_and_asymptote_monotonicity() {
    let vp = 400.0;
    let mut prev = 0.0f32;
    for raw_i in 1..=200 {
        let raw = raw_i as f32 * 5.0;
        let vis = rubber_band_forward(raw, vp);
        assert!(vis > prev, "rubber_band_forward must be strictly increasing");
        assert!(vis < vp, "rubber_band_forward must stay strictly below viewport asymptote");
        let recovered = rubber_band_inverse(vis, vp);
        assert!(
            (recovered - raw).abs() < 1e-2,
            "inverse({vis}) = {recovered}, expected {raw}"
        );
        assert_eq!(rubber_band_forward(-raw, vp), -vis);
        prev = vis;
    }
}

#[test]
fn physics_monotonic_deceleration_non_overshoot_spring_and_exact_finite_settle() {
    let profiles = [
        ScrollPhysicsProfile::Apple,
        ScrollPhysicsProfile::Android,
        ScrollPhysicsProfile::Windows,
        ScrollPhysicsProfile::Linux,
    ];
    for profile in profiles {
        let (store, mut scene, sc) =
            make_single_scroller(ScrollAxes::Vertical, 200.0, 300.0, 200.0, 20_000.0);
        scene.set_scroll_physics_profile(profile);
        scene.set_scroll_synthetic_momentum(true);

        // 1. Free-flight momentum velocity magnitude is strictly non-increasing and settles < 3.0s.
        let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 4000.0);
        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            10.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 100,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            40.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 116,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 120,
            },
        );
        assert!(scene.has_active_scroll_physics());
        let mut prev_abs_v = f32::INFINITY;
        let mut elapsed = 0.0f32;
        while scene.has_active_scroll_physics() && elapsed < 4.0 {
            let cur_v = scene
                .scroll_physics()
                .entry(sc)
                .map_or(0.0, |e| e.y.vel.abs());
            assert!(
                cur_v <= prev_abs_v + 1e-2,
                "{profile:?}: velocity increased from {prev_abs_v} to {cur_v} at t={elapsed}"
            );
            prev_abs_v = cur_v;
            let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
            elapsed += 1.0 / 120.0;
        }
        assert!(
            !scene.has_active_scroll_physics() && scene.scroll_physics().active_count() == 0,
            "{profile:?}: momentum failed to settle (elapsed={elapsed})"
        );

        // 2. Critically-damped rubber-band return spring: zero overshoot across 0, settles < 2.5s.
        let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 0.0);
        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            -120.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 500,
            },
        );
        let e0 = scene.scroll_overscroll(sc).1;
        assert!(e0 < -10.0, "expected negative top stretch, got {e0}");
        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 510,
            },
        );
        let mut spring_t = 0.0f32;
        while scene.has_active_scroll_physics() && spring_t < 2.5 {
            let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
            spring_t += 1.0 / 120.0;
            let e = scene.scroll_overscroll(sc).1;
            assert!(
                e * e0 >= -1e-4,
                "{profile:?}: critically-damped spring overshot 0 (e0={e0}, e={e})"
            );
        }
        assert!(!scene.has_active_scroll_physics());
        assert_eq!(scene.scroll_overscroll(sc), (0.0, 0.0));
        assert!(spring_t < 2.5, "{profile:?}: spring took {spring_t}s >= 2.5s");
    }
}

#[test]
fn overscroll_behavior_3x3_matrix_and_per_axis_isolation() {
    let behaviors = [
        OverscrollBehavior::Auto,
        OverscrollBehavior::Contain,
        OverscrollBehavior::None,
    ];
    for inner_ob in behaviors {
        for outer_ob in behaviors {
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
                    .bounce(true)
                    .overscroll_behavior_y(outer_ob);
                tx.edit::<Layout>(inner)
                    .width(Length::points(200.0))
                    .height(Length::points(500.0))
                    .flex_shrink(0.0)
                    .flex_direction(FlexDirection::Column);
                tx.edit::<Scroll>(inner)
                    .axes(ScrollAxes::Vertical)
                    .bounce(true)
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
            scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
            scene.commit_frame(&store, &changes);
            // Outer has room to scroll up (y = 100); inner is pinned at top (y = 0).
            let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 100.0);
            let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 0.0);

            let _ = scene.apply_scroll_chain(
                &store,
                inner,
                0.0,
                -50.0,
                ScrollInputKind::SmoothPixels {
                    phase: ScrollTouchPhase::Started,
                    timestamp_ms: 10,
                },
            );
            match inner_ob {
                OverscrollBehavior::Auto => {
                    // Chains cleanly into outer!
                    assert!((scene.scroll_offset(outer).1 - 50.0).abs() < 0.1);
                    assert_eq!(scene.scroll_overscroll(inner).1, 0.0);
                }
                OverscrollBehavior::Contain => {
                    // Blocks outer chaining AND rubber-bands locally on inner.
                    assert!((scene.scroll_offset(outer).1 - 100.0).abs() < 0.1);
                    assert!(scene.scroll_overscroll(inner).1 < -5.0);
                }
                OverscrollBehavior::None => {
                    // Blocks outer chaining AND suppresses local rubber-band stretch.
                    assert!((scene.scroll_offset(outer).1 - 100.0).abs() < 0.1);
                    assert_eq!(scene.scroll_overscroll(inner).1, 0.0);
                }
            }
        }
    }

    // Per-axis isolation: horizontal carousel (`ScrollAxes::Horizontal`, `overscroll-behavior: contain`)
    // inside a vertical feed must NOT block vertical scrolling on the outer feed!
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
fn macos_no_double_momentum_and_reduced_motion_snap() {
    let (store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 2000.0);
    // Explicitly test the macOS AppKit mode (`synthetic_momentum == false`).
    scene.set_scroll_synthetic_momentum(false);
    #[cfg(target_os = "macos")]
    assert!(!scene.scroll_physics().synthetic_momentum());

    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 200.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        50.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 100,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        60.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 116,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 120,
        },
    );
    // Mid-list release with `synthetic_momentum == false` must NOT spawn synthetic Momentum.
    assert!(!scene.has_active_scroll_physics());

    // Reduced motion: `DiscreteLines` applies immediately with 0 SmoothWheel frames.
    scene.set_scroll_reduced_motion(false);
    let _ = scene.apply_scroll_chain(&store, sc, 0.0, 40.0, ScrollInputKind::DiscreteLines);
    assert!(scene.has_active_scroll_physics());
    assert_eq!(
        scene.scroll_physics().entry(sc).map(|e| e.y.phase),
        Some(AxisPhase::SmoothWheel)
    );
    // Enabling reduced motion mid-SmoothWheel snaps immediately to target!
    assert!(scene.set_scroll_reduced_motion(true));
    assert!(!scene.has_active_scroll_physics());
    assert!((scene.scroll_offset(sc).1 - 350.0).abs() < 0.1);
}

#[test]
fn layer1_scroll_anchoring_pins_visible_item_under_prepend_and_respects_none_and_container_shift() {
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
    // Scroll down to y = 250 (item[5] is right at the top of the viewport!).
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 250.0);
    let _ = scene.reconcile_scroll_offsets(&store);

    let anchor_item = items[5];
    let screen_y_before =
        scene.layout_of(anchor_item).unwrap().y - scene.layout_of(scroller).unwrap().y - scene.scroll_offset(scroller).1;

    // 1. Prepend 3 items of heights (35, 65, 80) = 180 px inside `wrapper`!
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
    let screen_y_after =
        scene.layout_of(anchor_item).unwrap().y - scene.layout_of(scroller).unwrap().y - scene.scroll_offset(scroller).1;
    assert!(
        (screen_y_after - screen_y_before).abs() <= 1.0,
        "Layer-1 anchor drifted: before={screen_y_before}, after={screen_y_after}, scroll={:?}",
        scene.scroll_offset(scroller)
    );
    assert!((scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0);

    // 2. Growing the banner above `scroller` shifts `scroller` itself — container-relative delta == 0!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(banner).height(Length::points(120.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!(
        (scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0,
        "shifting the container itself must NOT change scroll_offset"
    );

    // 3. `OverflowAnchor::None` disables Layer-1 compensation cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).overflow_anchor(OverflowAnchor::None);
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
    assert!(
        (scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0,
        "OverflowAnchor::None must leave scroll_offset untouched"
    );
}

#[test]
fn diagonal_2d_drag_preserves_both_x_and_y_fling_velocity() {
    let (store, mut scene, sc) = make_single_scroller(ScrollAxes::Both, 200.0, 200.0, 2000.0, 2000.0);
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.set_scroll_synthetic_momentum(true);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        8.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        28.0,
        36.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        28.0,
        36.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 42,
        },
    );
    let (before_x, before_y) = scene.scroll_offset(sc);
    let out = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 46,
        },
    );
    assert!(out.active_physics);
    for _ in 0..30 {
        let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    }
    let (after_x, after_y) = scene.scroll_offset(sc);
    assert!(
        after_x > before_x + 150.0,
        "expected X fling momentum from diagonal drag: before={before_x} after={after_x}"
    );
    assert!(
        after_y > before_y + 200.0,
        "expected Y fling momentum from diagonal drag: before={before_y} after={after_y}"
    );
}

#[test]
fn rubber_band_cancelled_on_touch_started_and_unwind_never_teleports() {
    let (store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 200.0, 300.0, 200.0, 1200.0);
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.set_scroll_synthetic_momentum(true);

    // Pull past top edge and release into RubberBand.
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -120.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 20,
        },
    );
    let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    let caught_ov = scene.scroll_overscroll(sc).1;
    assert!(caught_ov < -5.0, "expected active rubber band, got {caught_ov}");

    // Finger touchdown must catch/freeze active RubberBand instead of letting spring keep moving.
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 40,
        },
    );
    let _ = scene.step_scroll_physics(&store, 0.25);
    assert!(
        (scene.scroll_overscroll(sc).1 - caught_ov).abs() < 1e-3,
        "active RubberBand must freeze on TouchPhase::Started: caught={caught_ov} now={}",
        scene.scroll_overscroll(sc).1
    );

    // Release again into RubberBand, then partially unwind with Instant input and step: must
    // return monotonically from unwound position and NEVER teleport back to pre-unwind stretch.
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 50,
        },
    );
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    let before_unwind = scene.scroll_overscroll(sc).1;
    let _ = scene.apply_scroll_chain(&store, sc, 0.0, 40.0, ScrollInputKind::Instant);
    let after_unwind = scene.scroll_overscroll(sc).1;
    assert!(
        after_unwind > before_unwind + 5.0 && after_unwind < -1.0,
        "expected partial unwind: before={before_unwind} after={after_unwind}"
    );
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    let after_step = scene.scroll_overscroll(sc).1;
    assert!(
        after_step >= after_unwind - 1e-3 && after_step <= 0.0,
        "RubberBand must not teleport backward after unwind: after_unwind={after_unwind} after_step={after_step}"
    );

    // Full unwind to exactly 0.0 must stay at 0.0 after subsequent ticks.
    let _ = scene.apply_scroll_chain(&store, sc, 0.0, 500.0, ScrollInputKind::Instant);
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
    let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
}

#[test]
fn programmatic_set_scroll_offset_and_explicit_seek_cancel_physics_and_clear_overscroll() {
    let (mut store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 200.0, 300.0, 200.0, 1400.0);
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.set_scroll_synthetic_momentum(true);

    // 1. Start momentum, then call set_scroll_offset_clamped -> physics must cancel cleanly.
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        40.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 30,
        },
    );
    assert!(scene.has_active_scroll_physics());
    let (_, cy, changed) = scene.set_scroll_offset_clamped(&store, sc, 0.0, 220.0);
    assert!(changed && (cy - 220.0).abs() < 1e-3);
    assert!(!scene.has_active_scroll_physics());
    let _ = scene.step_scroll_physics(&store, 0.1);
    assert!((scene.scroll_offset(sc).1 - 220.0).abs() < 1e-3);

    // 2. Stretch past top edge (clamped y == 0.0), then explicit_seek to 0.0 -> must clear
    //    overscroll AND report `sc` in `reconcile_scroll_offsets` changed list!
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -80.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 50,
        },
    );
    assert!(scene.scroll_overscroll(sc).1 < -5.0);
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .requested_scroll_y(Some(0.0))
            .requested_scroll_seq(1);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        scene.last_reconciled_scroll_nodes().contains(&sc),
        "explicit seek to already-clamped edge while overscrolled must report changed"
    );
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
    assert!(!scene.has_active_scroll_physics());
}

#[test]
fn momentum_boundary_chaining_never_double_steps_ancestor_in_same_frame() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, inner) = {
        let mut tx = store.tx();
        let outer = tx.create();
        let inner = tx.create();
        let leaf = tx.create();
        let tail = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(outer)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(outer)
            .axes(ScrollAxes::Vertical)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(inner)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(inner)
            .axes(ScrollAxes::Vertical)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(leaf)
            .width(Length::points(300.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(tail)
            .width(Length::points(300.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.set_children(inner, &[leaf]);
        tx.set_children(outer, &[inner, tail]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, inner)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 400.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 22.0);

    // Fling `inner` upward at ~1250 px/s (`-20px` in 16ms) from `y=22` -> `y=2`, then release.
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -20.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 28,
        },
    );

    // One 16.67ms frame at ~1250 px/s can cover at most `1250 * 0.01667 ≈ 20.8px` total across
    // inner (2px) + outer (<19px). Double-stepping outer would jump ~38px in one frame!
    let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    let outer_delta = 400.0 - scene.scroll_offset(outer).1;
    assert_eq!(scene.scroll_offset(inner).1, 0.0);
    assert!(
        outer_delta > 1.0 && outer_delta < 21.0,
        "expected single-stepped ancestor transfer in (1..21) px, got {outer_delta}"
    );
}

#[test]
fn slow_drag_into_rubber_band_never_launches_outward_on_release() {
    let (store, mut scene, sc) =
        make_single_scroller(ScrollAxes::Vertical, 200.0, 300.0, 200.0, 1200.0);
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.set_scroll_synthetic_momentum(true);
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 80.0);

    // Fast flick up to boundary (`-80px` in 16ms = -5000 px/s), then tiny slow drag past edge.
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -80.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -4.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 42,
        },
    );
    let peak_at_release = scene.scroll_overscroll(sc).1.abs();
    assert!(peak_at_release > 0.5);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 44,
        },
    );
    for _ in 0..60 {
        let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
        let cur = scene.scroll_overscroll(sc).1.abs();
        assert!(
            cur <= peak_at_release + 1e-3,
            "manual rubber-band release launched outward: release={peak_at_release} cur={cur}"
        );
    }
}

#[test]
fn physics_pool_bounds_entries_and_unphased_smooth_pixels_never_leak_dragging() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let count = MAX_ACTIVE_SCROLL_ENTRIES + 8;
    let scrollers = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(3000.0))
            .flex_direction(FlexDirection::Column);
        let mut list = Vec::with_capacity(count);
        for _ in 0..count {
            let sc = tx.create();
            let leaf = tx.create();
            tx.edit::<Layout>(sc)
                .width(Length::points(200.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).bounce(true);
            tx.edit::<Layout>(leaf)
                .width(Length::points(200.0))
                .height(Length::points(500.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[leaf]);
            list.push(sc);
        }
        tx.set_children(NodeId::ROOT, &list);
        tx.commit_into(&mut changes);
        list
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 3000.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.commit_frame(&store, &changes);

    // 1. Unphased `ScrollTouchPhase::None` clamped scroll must leave 0 active entries.
    let out = scene.apply_scroll_chain(
        &store,
        scrollers[0],
        0.0,
        40.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::None,
            timestamp_ms: 10,
        },
    );
    assert!(!out.active_physics);
    assert_eq!(scene.scroll_physics().active_count(), 0);

    // 2. Unphased `ScrollTouchPhase::None` rubber-band stretch must immediately spring back & settle.
    let _ = scene.apply_scroll_chain(
        &store,
        scrollers[1],
        0.0,
        -60.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::None,
            timestamp_ms: 20,
        },
    );
    assert!(scene.has_active_scroll_physics());
    for _ in 0..120 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    assert_eq!(scene.scroll_physics().active_count(), 0);

    // 3. Driving more than MAX_ACTIVE_SCROLL_ENTRIES containers enforces the pool cap.
    for (idx, &sc) in scrollers.iter().enumerate() {
        let _ = scene.apply_scroll_chain(&store, sc, 0.0, 40.0, ScrollInputKind::DiscreteLines);
        assert!(
            scene.scroll_physics().active_count() <= MAX_ACTIVE_SCROLL_ENTRIES,
            "pool exceeded cap at container {idx}: {}",
            scene.scroll_physics().active_count()
        );
    }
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
        // Partially visible `overflow: hidden` box at top: anchor must stop on `clip_box` itself
        // rather than descending into `clipped_inner`.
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

    // 1. ScrollAxes::Both scrolled ONLY vertically (sx == 0, sy == 100): shifting `clip_box` right
    //    by +50px AND down by +60px must keep sx == 0.0 while compensating sy by +60.0!
    //    Shifting `clipped_inner` inside `clip_box` must NOT double-shift `sy` (descent stopped).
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
    assert!(
        sx.abs() < 0.5,
        "unscrolled X axis on ScrollAxes::Both must stay 0.0, got {sx}"
    );
    assert!(
        (sy - 160.0).abs() <= 1.0,
        "scrolled Y axis must compensate +60px on clip_box (not +120px from clipped_inner), got {sy}"
    );

    // 2a. Scroll to `mid_wrap > item_a` (y = 330), then hide `mid_wrap`: `capture_scroll_anchors`
    //     skips hidden `mid_wrap`, anchors on visible sibling `item_b`, and shifts `sy` by -160
    //     so `item_b` stays visually pinned at the exact same viewport offset (480 - 330 == 320 - 170).
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 330.0);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(mid_wrap).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!(
        (scene.scroll_offset(scroller).1 - 170.0).abs() <= 1.0,
        "hiding mid_wrap must anchor on visible sibling item_b (sy=170), got {}",
        scene.scroll_offset(scroller).1
    );

    // 2b. Restore `mid_wrap`, capture `item_a` explicitly while visible, then hide intermediate
    //     ancestor `mid_wrap` before `reconcile_scroll_offsets`: `is_subtree_display_none` must
    //     suppress anchor compensation on `item_a` instead of applying stale collapsed coordinates.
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
    assert!(
        (scene.scroll_offset(scroller).1 - 330.0).abs() <= 1.0,
        "is_subtree_display_none must suppress compensation when intermediate ancestor hides, got {}",
        scene.scroll_offset(scroller).1
    );
    let _ = item_a;
}
