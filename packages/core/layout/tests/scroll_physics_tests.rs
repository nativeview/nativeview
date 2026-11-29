//! Unit & property tests for Tier-1 scroll physics, `Scroll::axes` enforcement, `Shift+Wheel`,
//! `overscroll-behavior` 3x3 chaining matrix, macOS no-double-momentum rule, `reduced_motion`,
//! and Layer-1 CSS scroll anchoring (`overflow-anchor: auto | none`).

use nve_engine::Viewport;
use nve_layout::{
    AxisPhase, LaidOutScene, ScrollInputKind, ScrollPhysicsProfile, ScrollTouchPhase,
    TaffyStoreLayout, normalize_shift_wheel, rubber_band_forward, rubber_band_inverse,
};
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::tables::{
    FlexDirection, Layout, OverflowAnchor, OverscrollBehavior, Scroll, ScrollAxes,
    register_core_tables,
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
    scene.commit(&store, &changes);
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
    scene.commit(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert_eq!(scene.scroll_offset(sc), (90.0, 0.0));

    // None pins both x == 0 and y == 0.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc).axes(ScrollAxes::None);
        tx.commit_into(&mut changes);
    }
    scene.commit(&store, &changes);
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
            scene.commit(&store, &changes);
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
    scene.commit(&store, &changes);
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
    scene.commit(&store, &changes);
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
    scene.commit(&store, &changes);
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
    scene.commit(&store, &changes);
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
    scene.commit(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!(
        (scene.scroll_offset(scroller).1 - 430.0).abs() <= 1.0,
        "OverflowAnchor::None must leave scroll_offset untouched"
    );
}
