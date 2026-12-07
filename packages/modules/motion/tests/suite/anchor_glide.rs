//! End-to-end Slice 2 tests for interruptible `anchor-fill` geometry glide/morph
//! (`matchedGeometryEffect` / `layoutId` / "move the cheese") through `SurfaceRuntime` +
//! `NvSceneView::rects` with zero per-frame layout, velocity-preserving spring interruption,
//! `prefers-reduced-motion`, descendant translation, and `CountingAlloc` zero-alloc proof.

use super::common::{make_runtime, scene_moved_indices, scene_rect, submit_delta};
use nativeview_abi::{FlexDirection, NvLayoutRect};
use nativeview_motion::{
    DeclarativeMotionTickHook, EasingCurve, Motion, SpringSpec, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, Display, Layout, Position, Responsive,
};
use nativeview_test_support::count_allocs;
use nv_runtime::{TickDemand, TickPriority};

fn assert_rect_near(actual: NvLayoutRect, expected: NvLayoutRect, eps: f32, label: &str) {
    assert!(
        (actual.x - expected.x).abs() <= eps
            && (actual.y - expected.y).abs() <= eps
            && (actual.width - expected.width).abs() <= eps
            && (actual.height - expected.height).abs() <= eps,
        "{label}: expected {expected:?}, got {actual:?} (eps={eps})"
    );
}

#[test]
fn tab_pill_anchor_fill_retarget_glides_with_zero_relayout_and_translates_children() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (tab0, tab1, pill, badge) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        let badge = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, t1]);
        tx.set_children(pill, &[badge]);

        tx.edit::<Layout>(bar)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(t0)
            .width(Length::points(80.0))
            .height(Length::points(36.0));
        tx.edit::<Responsive>(t0).anchor_name("tab-0");

        tx.edit::<Layout>(t1)
            .width(Length::points(140.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("tab-1");

        tx.edit::<Layout>(pill)
            .position(Position::Absolute)
            .padding_left(Length::points(6.0))
            .padding_top(Length::points(4.0));
        tx.edit::<Responsive>(pill)
            .anchor_target("tab-0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Width, 200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Height, 200).easing(EasingCurve::Linear),
        ])));

        tx.edit::<Layout>(badge)
            .width(Length::points(12.0))
            .height(Length::points(12.0));

        tx.commit_into(&mut changes);
        (t0, t1, pill, badge)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Frame 1 (initial mount): idle, pill seeded directly at tab-0 with no fly-in from (0,0,0,0).
    let o0 = rt.tick_ex(1.0 / 60.0, 0).expect("tick 0");
    assert_eq!(o0.demand, TickDemand::Idle);
    assert!(!o0.changed);
    let (r0, r1, rel_x, rel_y) = {
        let g = rt.acquire_scene().expect("acquire 0");
        let v = g.view();
        let rt0 = scene_rect(v, tab0).unwrap();
        let rt1 = scene_rect(v, tab1).unwrap();
        let rp = scene_rect(v, pill).unwrap();
        let rb = scene_rect(v, badge).unwrap();
        assert_rect_near(rp, rt0, 1e-3, "initial pill matches tab0");
        (rt0, rt1, rb.x - rp.x, rb.y - rp.y)
    };
    assert!((rel_x - 6.0).abs() < 1e-3 && (rel_y - 4.0).abs() < 1e-3);

    // Frame 2: retarget pill from tab-0 to tab-1.
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("tab-1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Commit frame must hold starting rect `r0` (NO 1-frame flash!) AND badge stays pinned inside.
    {
        let g = rt.acquire_scene().expect("acquire commit");
        let v = g.view();
        let rp = scene_rect(v, pill).unwrap();
        let rb = scene_rect(v, badge).unwrap();
        assert_rect_near(rp, r0, 1e-3, "commit frame holds starting rect");
        assert!((rb.x - rp.x - rel_x).abs() < 1e-3, "child x tracks pill on commit");
        assert!((rb.y - rp.y - rel_y).abs() < 1e-3, "child y tracks pill on commit");
    }

    // Halfway tick (100ms of 200ms linear = exact 50% midpoint for x, y, width, height).
    let o_mid = rt.tick_ex(0.1, 100).expect("mid tick");
    assert!(o_mid.changed);
    assert_eq!(o_mid.demand, TickDemand::NextFrame);
    {
        let g = rt.acquire_scene().expect("acquire mid");
        let v = g.view();
        let rp = scene_rect(v, pill).unwrap();
        let rb = scene_rect(v, badge).unwrap();
        let expected_mid = NvLayoutRect {
            x: 0.5 * (r0.x + r1.x),
            y: 0.5 * (r0.y + r1.y),
            width: 0.5 * (r0.width + r1.width),
            height: 0.5 * (r0.height + r1.height),
        };
        assert_rect_near(rp, expected_mid, 1e-2, "50% linear midpoint");
        assert!(
            (rb.x - rp.x - rel_x).abs() < 1e-2 && (rb.y - rp.y - rel_y).abs() < 1e-2,
            "child translates in lockstep with gliding pill: pill={rp:?}, badge={rb:?}"
        );
        assert!(
            scene_moved_indices(v).contains(&(pill.index() as u32)),
            "gliding pill must appear in moved_indices"
        );
    }

    // Final tick (100ms): settles cleanly to exact `r1` and returns Idle.
    let o_end = rt.tick_ex(0.1, 200).expect("end tick");
    assert!(o_end.changed);
    assert_eq!(o_end.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire end");
        let v = g.view();
        let rp = scene_rect(v, pill).unwrap();
        let rb = scene_rect(v, badge).unwrap();
        assert_rect_near(rp, r1, 1e-3, "settled pill matches tab1");
        assert!((rb.x - rp.x - rel_x).abs() < 1e-3);
        assert!((rb.y - rp.y - rel_y).abs() < 1e-3);
        assert!(
            scene_moved_indices(v).contains(&(pill.index() as u32)),
            "settle frame must emit final moved_indices entry"
        );
    }

    // Subsequent idle tick produces zero work.
    let o_idle = rt.tick_ex(1.0 / 60.0, 216).expect("idle tick");
    assert!(!o_idle.changed);
    assert_eq!(o_idle.demand, TickDemand::Idle);
}

#[test]
fn grid_to_list_anchor_fill_morph_glides_untouched_cards_and_allocates_zero() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (container, cell0, cell1, card0, card1) = {
        let mut tx = src.tx();
        let cont = tx.create();
        let c0 = tx.create();
        let c1 = tx.create();
        let card0 = tx.create();
        let card1 = tx.create();
        tx.set_children(NodeId::ROOT, &[cont, card0, card1]);
        tx.set_children(cont, &[c0, c1]);

        // Grid mode: side-by-side 100x120 cells.
        tx.edit::<Layout>(cont)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(12.0))
            .row_gap(Length::points(8.0))
            .width(Length::points(360.0))
            .height(Length::points(260.0));
        for (cell, name) in [(c0, "cell-0"), (c1, "cell-1")] {
            tx.edit::<Layout>(cell)
                .width(Length::points(100.0))
                .height(Length::points(120.0));
            tx.edit::<Responsive>(cell).anchor_name(name);
        }

        // Content cards pinned via `anchor-fill` to placeholder cells.
        let geom = Transitions::geometry_spring(SpringSpec::snappy());
        for (card, target) in [(card0, "cell-0"), (card1, "cell-1")] {
            tx.edit::<Layout>(card).position(Position::Absolute);
            tx.edit::<Responsive>(card)
                .anchor_target(target)
                .anchor_placement(AnchorPlacement::Inset)
                .anchor_size_match(AnchorSizeMatch::Both);
            tx.edit::<Motion>(card).transitions(Some(&geom));
        }
        tx.commit_into(&mut changes);
        (cont, c0, c1, card0, card1)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    let (grid0, grid1) = {
        let g = rt.acquire_scene().expect("grid");
        (
            scene_rect(g.view(), card0).unwrap(),
            scene_rect(g.view(), card1).unwrap(),
        )
    };
    assert_rect_near(
        grid0,
        NvLayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 120.0 },
        1e-3,
        "grid card0",
    );
    assert_rect_near(
        grid1,
        NvLayoutRect { x: 112.0, y: 0.0, width: 100.0, height: 120.0 },
        1e-3,
        "grid card1",
    );

    // Switch container from Grid (Row 100x120) to List (Column 300x50).
    // IMPORTANT: `card0` and `card1` are NEVER touched in this transaction!
    {
        let mut tx = src.tx();
        tx.edit::<Layout>(container).flex_direction(FlexDirection::Column);
        for cell in [cell0, cell1] {
            tx.edit::<Layout>(cell)
                .width(Length::points(300.0))
                .height(Length::points(50.0));
        }
        tx.commit_into(&mut changes);
    }
    assert!(!changes.touched.contains(&card0));
    assert!(!changes.touched.contains(&card1));
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Commit frame holds Grid rects (no flash!), even though cells already snapped to List layout.
    {
        let g = rt.acquire_scene().expect("commit hold");
        assert_rect_near(scene_rect(g.view(), card0).unwrap(), grid0, 1e-3, "card0 holds grid");
        assert_rect_near(scene_rect(g.view(), card1).unwrap(), grid1, 1e-3, "card1 holds grid");
    }

    // Warm 2 frames so shadow rect scratch buffers reach steady capacity, then prove 0 allocs!
    assert_eq!(rt.tick_ex(1.0 / 60.0, 16).unwrap().demand, TickDemand::NextFrame);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 32).unwrap().demand, TickDemand::NextFrame);
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let (mid_moved, steady_allocs) = count_allocs(|| {
        let mut moved = false;
        for i in 1u64..=20 {
            let o = rt.tick_ex(1.0 / 60.0, 32 + i * 16).expect("steady tick");
            let g = rt.acquire_scene().expect("acquire");
            let r = scene_rect(g.view(), card1).unwrap();
            if r.x < 110.0 && r.y > 2.0 && r.width > 120.0 && r.height < 115.0 {
                moved = true;
            }
            if o.demand == TickDemand::Idle {
                break;
            }
        }
        moved
    });
    assert!(mid_moved, "cards must glide & morph smoothly from Grid to List");
    assert_eq!(
        steady_allocs, 0,
        "steady-state anchor-fill glide ticks must perform 0 heap allocations"
    );

    // Finish settling and verify exact List cell geometry.
    let mut settled = false;
    for i in 1u64..=240 {
        let o = rt.tick_ex(1.0 / 60.0, 400 + i * 16).expect("settle");
        if o.demand == TickDemand::Idle {
            settled = true;
            break;
        }
    }
    assert!(settled, "spring layout morph must settle to Idle");
    {
        let g = rt.acquire_scene().expect("list settled");
        let v = g.view();
        assert_rect_near(
            scene_rect(v, card0).unwrap(),
            scene_rect(v, cell0).unwrap(),
            1e-3,
            "card0 settled to list cell0",
        );
        assert_rect_near(
            scene_rect(v, card1).unwrap(),
            scene_rect(v, cell1).unwrap(),
            1e-3,
            "card1 settled to list cell1",
        );
    }
}

#[test]
fn anchor_retarget_mid_flight_spring_interruption_preserves_velocity_without_snap() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (tab0, pill) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let spacer = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, spacer, t1]);

        tx.edit::<Layout>(bar)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(380.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(t0)
            .width(Length::points(60.0))
            .height(Length::points(36.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(spacer)
            .width(Length::points(120.0))
            .height(Length::points(10.0));
        tx.edit::<Layout>(t1)
            .width(Length::points(140.0))
            .height(Length::points(36.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");

        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("t0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill)
            .transitions(Some(&Transitions::geometry_spring(SpringSpec::snappy())));
        tx.commit_into(&mut changes);
        (t0, pill)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let r0 = {
        let g = rt.acquire_scene().expect("acquire r0");
        scene_rect(g.view(), tab0).unwrap()
    };

    // Start gliding t0 -> t1 (x: 0 -> 180, width: 60 -> 140).
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("t1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Step 3 frames (~50ms) to build strong positive x & width velocity.
    for i in 1u64..=3 {
        let o = rt.tick_ex(1.0 / 60.0, i * 16).expect("step");
        assert_eq!(o.demand, TickDemand::NextFrame);
    }
    let at_interrupt = {
        let g = rt.acquire_scene().expect("acquire interrupt");
        scene_rect(g.view(), pill).unwrap()
    };
    assert!(
        at_interrupt.x > 15.0 && at_interrupt.x < 170.0,
        "expected mid-flight x, got {at_interrupt:?}"
    );
    assert!(
        at_interrupt.width > 65.0 && at_interrupt.width < 138.0,
        "expected mid-flight width, got {at_interrupt:?}"
    );

    // Interrupt mid-flight and retarget back to t0!
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("t0");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Immediately after retarget: ZERO snap/teleport!
    let after_retarget = {
        let g = rt.acquire_scene().expect("acquire retarget");
        scene_rect(g.view(), pill).unwrap()
    };
    assert_rect_near(after_retarget, at_interrupt, 1e-3, "retarget must not teleport");

    // Over a tiny 2ms step, preserved positive velocity carries BOTH x and width briefly forward
    // past `at_interrupt` before turning smoothly back toward `r0`!
    let o_mom = rt.tick_ex(0.002, 50).expect("momentum");
    assert!(o_mom.changed);
    let after_momentum = {
        let g = rt.acquire_scene().expect("acquire momentum");
        scene_rect(g.view(), pill).unwrap()
    };
    assert!(
        after_momentum.x > at_interrupt.x,
        "preserved +vx must carry x briefly forward: before={} after={}",
        at_interrupt.x,
        after_momentum.x
    );
    assert!(
        after_momentum.width > at_interrupt.width,
        "preserved +vw must carry width briefly forward: before={} after={}",
        at_interrupt.width,
        after_momentum.width
    );

    // Eventually settles cleanly back at `r0` with TickDemand::Idle.
    let mut settled = false;
    for i in 1u64..=300 {
        let o = rt.tick_ex(1.0 / 60.0, 50 + i * 16).expect("settle");
        if o.demand == TickDemand::Idle {
            settled = true;
            break;
        }
    }
    assert!(settled, "interrupted anchor spring must settle");
    let final_r = {
        let g = rt.acquire_scene().expect("acquire final");
        scene_rect(g.view(), pill).unwrap()
    };
    assert_rect_near(final_r, r0, 1e-3, "settled back at tab0");
}

#[test]
fn anchor_glide_reduced_motion_snaps_instantly_and_honors_opt_out() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (tab1, snap_pill, keep_pill) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let p_snap = tx.create();
        let p_keep = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, p_snap, p_keep]);
        tx.set_children(bar, &[t0, t1]);
        tx.edit::<Layout>(bar)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(80.0)).height(Length::points(36.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(t1).width(Length::points(120.0)).height(Length::points(36.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");

        for p in [p_snap, p_keep] {
            tx.edit::<Layout>(p).position(Position::Absolute);
            tx.edit::<Responsive>(p)
                .anchor_target("t0")
                .anchor_placement(AnchorPlacement::Inset)
                .anchor_size_match(AnchorSizeMatch::Both);
        }
        tx.edit::<Motion>(p_snap)
            .transitions(Some(&Transitions::geometry(200)));
        tx.edit::<Motion>(p_keep).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200)
                .easing(EasingCurve::Linear)
                .reduced_motion_instant(false),
            TransitionSpec::new(TransitionProperty::Width, 200)
                .easing(EasingCurve::Linear)
                .reduced_motion_instant(false),
        ])));
        tx.commit_into(&mut changes);
        (t1, p_snap, p_keep)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let r1 = {
        let g = rt.acquire_scene().expect("acquire");
        scene_rect(g.view(), tab1).unwrap()
    };

    // 1. Reduced motion already ON before retarget -> snap_pill snaps immediately while keep_pill glides.
    rt.set_reduced_motion(true).expect("reduced on");
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(snap_pill).anchor_target("t1");
        tx.edit::<Responsive>(keep_pill).anchor_target("t1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    {
        let g = rt.acquire_scene().expect("acquire reduced");
        let v = g.view();
        assert_rect_near(scene_rect(v, snap_pill).unwrap(), r1, 1e-3, "snap_pill snaps immediately");
        assert!(
            scene_rect(v, keep_pill).unwrap().x < 1.0,
            "opt-out pill still starts at t0 under reduced motion"
        );
    }
    // Complete keep_pill (200ms duration; `SurfaceRuntime` clamps `dt_s` to `MAX_DT_S = 0.1`).
    assert_eq!(rt.tick_ex(0.1, 100).expect("half keep").demand, TickDemand::NextFrame);
    let o_done = rt.tick_ex(0.1, 200).expect("finish keep");
    assert_eq!(o_done.demand, TickDemand::Idle);

    // 2. Toggle reduced motion OFF, start gliding back to t0, then toggle ON mid-flight -> instant snap!
    rt.set_reduced_motion(false).expect("reduced off");
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(snap_pill).anchor_target("t0");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(0.05, 300).expect("mid step");
    rt.set_reduced_motion(true).expect("reduced mid-flight");
    let o_snap = rt.tick_ex(0.0, 300).expect("snap tick");
    assert!(o_snap.changed);
    assert_eq!(o_snap.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire snapped");
        assert!(scene_rect(g.view(), snap_pill).unwrap().x.abs() < 1e-3);
    }
}

#[test]
fn anchor_glide_independent_axes_detach_hide_and_late_hook_seed() {
    let mut rt = make_runtime();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (tab1, pill) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, t1]);
        tx.edit::<Layout>(bar)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(t1).width(Length::points(140.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");

        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("t0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        // Only Inset animates; Width & Height must snap immediately!
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        (t1, pill)
    };
    // Submit Frame 1 BEFORE installing the hook (tests late-hook seeding!).
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("late hook install");

    let r1 = {
        let g = rt.acquire_scene().expect("acquire");
        scene_rect(g.view(), tab1).unwrap()
    };

    // Frame 2: retarget to t1 — Inset glides (x starts at 0), while width/height snap to 140x40!
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("t1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    {
        let g = rt.acquire_scene().expect("commit independent");
        let rp = scene_rect(g.view(), pill).unwrap();
        assert!((rp.x - 0.0).abs() < 1e-3, "Inset must glide from seeded 0, got {rp:?}");
        assert!((rp.width - 140.0).abs() < 1e-3, "unanimated width must snap to 140, got {rp:?}");
        assert!((rp.height - 40.0).abs() < 1e-3, "unanimated height must snap to 40, got {rp:?}");
    }

    // Step halfway, then hide (`Display::None`) mid-flight -> cancels rect animation cleanly.
    let _ = rt.tick_ex(0.05, 50).expect("step");
    {
        let mut tx = src.tx();
        tx.edit::<Layout>(pill).display(Display::None);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let o_hidden = rt.tick_ex(1.0 / 60.0, 66).expect("hidden tick");
    assert_eq!(o_hidden.demand, TickDemand::Idle, "hiding must cancel active rect animation");

    // Re-show at t1 -> seeds directly at r1 (no fly-in from 0,0,0,0!).
    {
        let mut tx = src.tx();
        tx.edit::<Layout>(pill).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let o_shown = rt.tick_ex(1.0 / 60.0, 82).expect("shown tick");
    assert_eq!(o_shown.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire shown");
        assert_rect_near(scene_rect(g.view(), pill).unwrap(), r1, 1e-3, "re-shown seeds at r1");
    }

    // Start gliding back to t0, then detach `Responsive` mid-flight -> cancels & settles to canonical rect.
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("t0");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    assert_eq!(rt.tick_ex(0.05, 132).unwrap().demand, TickDemand::NextFrame);
    {
        let mut tx = src.tx();
        tx.detach::<Responsive>(pill);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let o_det = rt.tick_ex(1.0 / 60.0, 148).expect("detached tick");
    assert_eq!(
        o_det.demand,
        TickDemand::Idle,
        "detaching Responsive must cancel active rect animation"
    );
}
