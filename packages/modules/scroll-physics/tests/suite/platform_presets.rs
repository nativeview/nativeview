//! Platform-preset parity tests for [`PlatformScrollPhysics`]: rubber-band roundtrip &
//! asymptote monotonicity, all 4 platform presets (`Apple`/`Android`/`Windows`/`Linux`),
//! `overscroll-behavior` 3x3 matrix, macOS no-double-momentum rule, and `reduced_motion` snap.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_scroll_physics::{
    PlatformScrollPhysics, ScrollPhysicsProfile, rubber_band_forward, rubber_band_inverse,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

fn make_single_scroller(
    axes: ScrollAxes,
    vp_w: f32,
    vp_h: f32,
    content_w: f32,
    content_h: f32,
    profile: ScrollPhysicsProfile,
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
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::new(profile)));
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, sc)
}

#[test]
fn rubber_band_forward_inverse_roundtrip_and_asymptote_monotonicity() {
    let vp = 400.0;
    let mut prev = 0.0f32;
    for raw_i in 1..=200 {
        let raw = raw_i as f32 * 5.0;
        let vis = rubber_band_forward(raw, vp);
        assert!(vis > prev, "rubber_band_forward must be strictly increasing");
        assert!(vis < vp, "rubber_band_forward must stay below viewport asymptote");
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
        let (store, mut scene, sc) = make_single_scroller(
            ScrollAxes::Vertical,
            200.0,
            300.0,
            200.0,
            20_000.0,
            profile,
        );
        scene.set_scroll_synthetic_momentum(true);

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
        let mut prev_step_dy = f32::INFINITY;
        let mut prev_y = scene.scroll_offset(sc).1;
        let mut elapsed = 0.0f32;
        while scene.has_active_scroll_physics() && elapsed < 4.0 {
            let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
            let cur_y = scene.scroll_offset(sc).1;
            let step_dy = cur_y - prev_y;
            assert!(
                step_dy >= -1e-3 && step_dy <= prev_step_dy + 1e-2,
                "{profile:?}: non-monotonic deceleration step_dy={step_dy} prev={prev_step_dy}"
            );
            prev_step_dy = step_dy;
            prev_y = cur_y;
            elapsed += 1.0 / 120.0;
        }
        assert!(!scene.has_active_scroll_physics());
        assert!(prev_y > 4200.0);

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
        assert!(e0 < -10.0);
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
            assert!(e * e0 >= -1e-4);
        }
        assert!(!scene.has_active_scroll_physics());
        assert_eq!(scene.scroll_overscroll(sc), (0.0, 0.0));
        assert!(spring_t < 2.5);
    }
}

#[test]
fn overscroll_behavior_3x3_matrix_with_apple_rubber_band() {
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
            scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
            scene.commit_frame(&store, &changes);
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
                    assert!((scene.scroll_offset(outer).1 - 50.0).abs() < 0.1);
                    assert_eq!(scene.scroll_overscroll(inner).1, 0.0);
                }
                OverscrollBehavior::Contain => {
                    assert!((scene.scroll_offset(outer).1 - 100.0).abs() < 0.1);
                    assert!(scene.scroll_overscroll(inner).1 < -5.0);
                }
                OverscrollBehavior::None => {
                    assert!((scene.scroll_offset(outer).1 - 100.0).abs() < 0.1);
                    assert_eq!(scene.scroll_overscroll(inner).1, 0.0);
                }
            }
        }
    }
}

#[test]
fn macos_no_double_momentum_and_reduced_motion_snap() {
    let default_engine = PlatformScrollPhysics::apple();
    #[cfg(target_os = "macos")]
    assert!(!default_engine.synthetic_momentum());
    #[cfg(not(target_os = "macos"))]
    assert!(default_engine.synthetic_momentum());

    let (store, mut scene, sc) = make_single_scroller(
        ScrollAxes::Vertical,
        200.0,
        200.0,
        200.0,
        2000.0,
        ScrollPhysicsProfile::Apple,
    );
    scene.set_scroll_synthetic_momentum(false);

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
    assert!(!scene.has_active_scroll_physics());

    scene.set_scroll_reduced_motion(false);
    let _ = scene.apply_scroll_chain(&store, sc, 0.0, 40.0, ScrollInputKind::DiscreteLines);
    assert!(scene.has_active_scroll_physics());
    assert!(scene.set_scroll_reduced_motion(true));
    assert!(!scene.has_active_scroll_physics());
    assert!((scene.scroll_offset(sc).1 - 350.0).abs() < 0.1);
}
