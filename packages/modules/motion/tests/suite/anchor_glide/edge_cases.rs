//! Adversarial edge-case tests for Slice 2 `anchor-fill` geometry glide/morph:
//! hidden ancestors / closed keep-alive overlays (#2), mid-flight hit-test / pointer norms /
//! focus traversal (#3), independent per-axis retargeting without restarting unchanged axes (#4),
//! C-ABI short-vtable OOB guard & NaN/Inf rect rejection (#5), scroll-only synchronous shift (#7),
//! `RectShadow` fixed/anchored/hidden descendant edge cases (#8), clean-commit fresh `now_ms` (#10),
//! and `exit_hold` never suppressing `settled_rect` (#15).

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::common::{assert_rect_near, make_runtime, scene_moved_indices, scene_rect, submit_delta};
use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FlexDirection, FrameId, InteractionEvent, NvBufferSlice,
    NvEmitPublishOverrideFn, NvEmitSettledOverrideFn, NvLayoutRect, NvPublishOverride,
    NvRuntimeConfig, NvRuntimeStatus, NvSceneView, NvTickHookVtable, SurfaceId, TimestampUs,
    ValidatedEvents, NV_OVERRIDE_RECT, NV_POINTER_TYPE_MOUSE, NV_RUNTIME_ABI_VERSION,
    NV_TICK_DEMAND_IDLE,
};
use nativeview_engine::{FrameTickHook, TickDemand, TickPriority};
use nativeview_layout::{FocusMove, FocusTraverseFlags};
use nativeview_motion::{
    DeclarativeMotionTickHook, EasingCurve, Motion, MotionPose, SpringSpec, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, Display, Interaction, Layout, Overlay, OverlayFlags,
    OverlayLayer, Position, Responsive, Scroll, ScrollAxes, Visual,
};
use nv_runtime::{AppFrame, RuntimeApp};

#[test]
fn hidden_ancestor_closed_overlay_and_display_contents_never_seed_zero_or_fly_in() {
    let mut rt = make_runtime();
    let _ = rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new())).expect("add hook");
    let (mut src, mut changes, mut enc, mut buf) = (NodeStore::new(), ChangeSet::default(), WireEncoder::default(), Vec::new());

    let (hidden_anc, anc_target, anc_pill, ov, ov_target, ov_pill, contents_pill) = {
        let mut tx = src.tx();
        let (hidden_anc, anc_target, anc_pill) = (tx.create(), tx.create(), tx.create());
        let (ov, ov_target, ov_pill, contents_pill) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[hidden_anc, ov, contents_pill]);
        tx.set_children(hidden_anc, &[anc_target, anc_pill]);
        tx.set_children(ov, &[ov_target, ov_pill]);

        let geom = Transitions::geometry(200);
        tx.edit::<Layout>(hidden_anc)
            .display(Display::None)
            .padding_left(Length::points(40.0))
            .width(Length::points(200.0))
            .height(Length::points(60.0));
        tx.edit::<Layout>(anc_target).width(Length::points(90.0)).height(Length::points(32.0));
        tx.edit::<Responsive>(anc_target).anchor_name("anc-t");
        tx.edit::<Layout>(anc_pill).position(Position::Absolute);
        tx.edit::<Responsive>(anc_pill)
            .anchor_target("anc-t")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(anc_pill).transitions(Some(&geom));

        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::empty()); // closed keep-alive overlay!
        tx.edit::<Layout>(ov)
            .padding_left(Length::points(25.0))
            .width(Length::points(180.0))
            .height(Length::points(50.0));
        tx.edit::<Layout>(ov_target).width(Length::points(70.0)).height(Length::points(28.0));
        tx.edit::<Responsive>(ov_target).anchor_name("ov-t");
        tx.edit::<Layout>(ov_pill).position(Position::Absolute);
        tx.edit::<Responsive>(ov_pill)
            .anchor_target("ov-t")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(ov_pill).transitions(Some(&geom));

        tx.edit::<Layout>(contents_pill).display(Display::Contents);
        tx.edit::<Responsive>(contents_pill)
            .anchor_target("anc-t")
            .anchor_placement(AnchorPlacement::Inset);
        tx.edit::<Motion>(contents_pill).transitions(Some(&geom));

        tx.commit_into(&mut changes);
        (hidden_anc, anc_target, anc_pill, ov, ov_target, ov_pill, contents_pill)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 0).unwrap().demand, TickDemand::Idle);

    // Reveal the hidden ancestor AND open the keep-alive overlay: neither pill may animate from (0,0,0,0)!
    {
        let mut tx = src.tx();
        tx.edit::<Layout>(hidden_anc).display(Display::Flex);
        tx.edit::<Overlay>(ov).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let o = rt.tick_ex(1.0 / 60.0, 16).expect("reveal tick");
    assert_eq!(
        o.demand,
        TickDemand::Idle,
        "first visible frame after Display::None ancestor / closed Overlay reveal must seed without flying in"
    );
    let g = rt.acquire_scene().expect("acquire");
    let v = g.view();
    let r_anc_t = scene_rect(v, anc_target).unwrap();
    let r_ov_t = scene_rect(v, ov_target).unwrap();
    assert!(r_anc_t.x >= 40.0 && r_anc_t.width >= 90.0);
    assert!(r_ov_t.width >= 70.0);
    assert_rect_near(scene_rect(v, anc_pill).unwrap(), r_anc_t, 1e-3, "anc_pill seeded cleanly");
    assert_rect_near(scene_rect(v, ov_pill).unwrap(), r_ov_t, 1e-3, "ov_pill seeded cleanly");
    let _ = contents_pill;
}

#[test]
fn mid_flight_hit_test_pointer_norms_and_focus_traversal_follow_gliding_rect() {
    struct GlideClickApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
        retarget_to_t1: Arc<std::sync::atomic::AtomicBool>,
        pill: NodeId,
        hits: Arc<Mutex<Vec<(NodeId, f32, f32)>>>,
    }
    impl RuntimeApp for GlideClickApp {
        fn poll_async_work(&mut self) -> bool {
            self.retarget_to_t1.load(Ordering::Acquire)
        }
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if self.retarget_to_t1.swap(false, Ordering::AcqRel) {
                let mut tx = self.store.tx();
                tx.edit::<Responsive>(self.pill).anchor_target("t1");
                tx.commit_into(&mut self.changes);
                self.dirty = true;
            }
            if !self.dirty { return AppFrame::Clean; }
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if matches!(ev.interaction(), Some(InteractionEvent::PointerDown | InteractionEvent::Press))
                    && ev.node() == self.pill
                {
                    let nx = ev.target_norm_x().unwrap_or(f32::NAN);
                    let ny = ev.target_norm_y().unwrap_or(f32::NAN);
                    self.hits.lock().unwrap().push((ev.node(), nx, ny));
                }
            }
            false
        }
        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (t0, t1, pill, other_focus) = {
        let mut tx = store.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let spacer = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        let other = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, other, pill]);
        tx.set_children(bar, &[t0, spacer, t1]);

        tx.edit::<Layout>(bar).flex_direction(FlexDirection::Row).width(Length::points(360.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(60.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(spacer).width(Length::points(140.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t1).width(Length::points(60.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");
        tx.edit::<Layout>(other).position(Position::Absolute).inset_left(Length::points(10.0)).inset_top(Length::points(120.0)).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Interaction>(other).focusable(true);

        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("t0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Interaction>(pill)
            .focusable(true)
            .listeners(EventSet::EMPTY.with(InteractionEvent::PointerDown).with(InteractionEvent::Press));
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        (t0, t1, pill, other)
    };
    let _ = (t0, t1);

    let hits = Arc::new(Mutex::new(Vec::new()));
    let retarget_to_t1 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");
    rt.attach_app(Box::new(GlideClickApp {
        store,
        changes,
        dirty: true,
        retarget_to_t1: Arc::clone(&retarget_to_t1),
        pill,
        hits: Arc::clone(&hits),
    }))
    .expect("attach");
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("initial tick");

    // Retarget pill from t0 (x=0..60) to t1 (x=200..260).
    retarget_to_t1.store(true, Ordering::Release);
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("commit tick");
    // Step 100ms (50% linear midpoint -> pill is at x=100..160, y=0..40!).
    let mid = rt.tick_ex(0.1, 116).expect("mid tick");
    assert_eq!(mid.demand, TickDemand::NextFrame);

    // Hit-test MUST hit pill at midpoint (130, 20) and MISS both origin (30, 20) and destination (230, 20)!
    assert_eq!(rt.hit_test(130.0, 20.0).unwrap(), Some(pill));
    assert_eq!(rt.hit_test(30.0, 20.0).unwrap(), None);
    assert_eq!(rt.hit_test(230.0, 20.0).unwrap(), None);

    // Dispatch raw click at (115, 10) -> local norm inside [100..160, 0..40] = (0.25, 0.25)!
    let mut batch = EventBatchBuf::new();
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1000), event: InteractionEvent::PointerDown, x: 115.0, y: 10.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(2000), event: InteractionEvent::PointerUp, x: 115.0, y: 10.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(batch.as_validated()).expect("dispatch");
    let recorded = hits.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2, "mid-flight click on gliding pill must deliver PointerDown + Press");
    assert_eq!(recorded[0].0, pill);
    assert!(
        (recorded[0].1 - 0.25).abs() < 0.02 && (recorded[0].2 - 0.25).abs() < 0.02,
        "PointerDown TARGET_LOCAL_NORM must be computed against gliding rect (expected ~0.25, 0.25), got {:?}",
        recorded[0]
    );
    assert_eq!(recorded[1].0, pill);

    // Focus traversal works cleanly while rect overrides are active.
    let foc = rt.traverse_focus(Some(other_focus), FocusMove::Next, FocusTraverseFlags::NONE).expect("focus");
    assert_eq!(foc.target, Some(pill));
}

#[test]
fn changing_one_rect_axis_mid_flight_does_not_restart_unchanged_animating_axes() {
    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (t1, pill) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let spacer = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, spacer, t1]);
        tx.edit::<Layout>(bar).flex_direction(FlexDirection::Row).width(Length::points(360.0)).height(Length::points(80.0));
        tx.edit::<Layout>(t0).width(Length::points(60.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(spacer).width(Length::points(140.0)).height(Length::points(10.0));
        tx.edit::<Layout>(t1).width(Length::points(60.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");
        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("t0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Height, 200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        (t1, pill)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Start gliding x from 0 -> 200 (200ms linear).
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("t1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    // Advance 100ms -> x is at 100.0 (50% done, 100ms remaining).
    let _ = rt.tick_ex(0.1, 100).unwrap();
    {
        let g = rt.acquire_scene().unwrap();
        assert!((scene_rect(g.view(), pill).unwrap().x - 100.0).abs() < 1e-2);
    }

    // Now change ONLY t1's height (40 -> 80); x target stays 200.0!
    {
        let mut tx = src.tx();
        tx.edit::<Layout>(t1).height(Length::points(80.0));
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Advance 100ms -> x MUST finish on schedule at 200.0 (NOT 150.0 from a restarted 200ms timer!),
    // while height is at its 50% midpoint (60.0)!
    let o = rt.tick_ex(0.1, 200).unwrap();
    assert_eq!(o.demand, TickDemand::NextFrame);
    {
        let g = rt.acquire_scene().unwrap();
        let rp = scene_rect(g.view(), pill).unwrap();
        assert!((rp.x - 200.0).abs() < 1e-2, "unchanged x axis must finish on schedule at 200, got {rp:?}");
        assert!((rp.height - 60.0).abs() < 1e-2, "newly changed height axis must be at 50% (60), got {rp:?}");
    }
}

#[test]
fn scroll_only_anchor_update_shifts_synchronously_without_spring_rubber_banding() {
    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (scroller, anchor_b, pill) = {
        let mut tx = src.tx();
        let sc = tx.create();
        let a = tx.create();
        let b = tx.create();
        let tail = tx.create();
        let pill = tx.create();
        tx.set_children(NodeId::ROOT, &[sc, pill]);
        tx.set_children(sc, &[a, b, tail]);
        tx.edit::<Layout>(sc)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(a).width(Length::points(120.0)).height(Length::points(40.0)).flex_shrink(0.0);
        tx.edit::<Responsive>(a).anchor_name("sa");
        tx.edit::<Layout>(b).width(Length::points(120.0)).height(Length::points(40.0)).flex_shrink(0.0);
        tx.edit::<Responsive>(b).anchor_name("sb");
        tx.edit::<Layout>(tail).width(Length::points(120.0)).height(Length::points(400.0)).flex_shrink(0.0);

        tx.edit::<Layout>(pill).position(Position::Fixed);
        tx.edit::<Responsive>(pill)
            .anchor_target("sa")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill)
            .transitions(Some(&Transitions::geometry_spring(SpringSpec::snappy())));
        tx.commit_into(&mut changes);
        (sc, b, pill)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 0).unwrap().demand, TickDemand::Idle);
    let y0 = scene_rect(rt.acquire_scene().unwrap().view(), pill).unwrap().y;

    // 1. Scroll container by +30px while pill is idle -> shifts synchronously, demand stays Idle!
    let _ = rt.scroll_by(scroller, 0.0, 30.0).expect("scroll");
    let o_scroll = rt.tick_ex(1.0 / 60.0, 16).expect("scroll tick");
    assert!(o_scroll.changed);
    assert_eq!(
        o_scroll.demand,
        TickDemand::Idle,
        "scroll-only anchor update must NOT launch a spring transition"
    );
    let y_scrolled = scene_rect(rt.acquire_scene().unwrap().view(), pill).unwrap().y;
    assert!((y_scrolled - (y0 - 30.0)).abs() < 1e-2, "expected y={}, got {y_scrolled}", y0 - 30.0);

    // 2. Start gliding sa -> sb, step mid-flight, then scroll +10px -> shifts in-flight y by -10px synchronously!
    let _ = anchor_b;
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("sb");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 32).unwrap().demand, TickDemand::NextFrame);
    let y_mid_before = scene_rect(rt.acquire_scene().unwrap().view(), pill).unwrap().y;
    let _ = rt.scroll_by(scroller, 0.0, 10.0).expect("mid-flight scroll");
    let _ = rt.tick_ex(0.0, 32).expect("zero-dt scroll shift tick");
    let y_mid_after = scene_rect(rt.acquire_scene().unwrap().view(), pill).unwrap().y;
    assert!(
        (y_mid_after - (y_mid_before - 10.0)).abs() < 1e-2,
        "mid-flight scroll must shift active animation frame synchronously: before={y_mid_before} after={y_mid_after}"
    );
}

#[test]
fn rect_shadow_skips_fixed_anchored_and_hidden_descendants_and_marks_stationary_children_moved() {
    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (pill, normal_child, fixed_child, anchored_child, hidden_child) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let ext = tx.create();
        let pill = tx.create();
        let normal = tx.create();
        let fixed = tx.create();
        let anch = tx.create();
        let hidden = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, ext, pill]);
        tx.set_children(bar, &[t0, t1]);
        tx.set_children(pill, &[normal, fixed, anch, hidden]);

        tx.edit::<Layout>(bar).flex_direction(FlexDirection::Row).width(Length::points(300.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(t1).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");
        tx.edit::<Layout>(ext).position(Position::Absolute).inset_left(Length::points(220.0)).inset_top(Length::points(120.0)).width(Length::points(30.0)).height(Length::points(20.0));
        tx.edit::<Responsive>(ext).anchor_name("ext");

        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill).anchor_target("t0").anchor_placement(AnchorPlacement::Inset).anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([TransitionSpec::inset(200).easing(EasingCurve::Linear)])));

        tx.edit::<Layout>(normal).width(Length::points(16.0)).height(Length::points(16.0));
        tx.edit::<Layout>(fixed).position(Position::Fixed).inset_left(Length::points(12.0)).inset_top(Length::points(90.0)).width(Length::points(20.0)).height(Length::points(20.0));
        tx.edit::<Layout>(anch).position(Position::Absolute);
        tx.edit::<Responsive>(anch).anchor_target("ext").anchor_placement(AnchorPlacement::Inset).anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Layout>(hidden).display(Display::None).width(Length::points(10.0)).height(Length::points(10.0));
        tx.commit_into(&mut changes);
        (pill, normal, fixed, anch, hidden)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let (fixed_base, anch_base) = {
        let g = rt.acquire_scene().unwrap();
        (scene_rect(g.view(), fixed_child).unwrap(), scene_rect(g.view(), anchored_child).unwrap())
    };

    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("t1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Mid-flight at 50% (pill x = 40.0): normal moves to 40, fixed & anchored stay stationary and appear in moved_indices!
    let _ = rt.tick_ex(0.1, 100).unwrap();
    {
        let g = rt.acquire_scene().unwrap();
        let v = g.view();
        let moved = scene_moved_indices(v);
        assert!((scene_rect(v, normal_child).unwrap().x - 40.0).abs() < 1e-2);
        assert_rect_near(scene_rect(v, fixed_child).unwrap(), fixed_base, 1e-3, "fixed child stays stationary");
        assert_rect_near(scene_rect(v, anchored_child).unwrap(), anch_base, 1e-3, "anchored child stays stationary");
        assert!(moved.contains(&(fixed_child.index() as u32)), "skipped fixed child must be marked moved");
        assert!(moved.contains(&(anchored_child.index() as u32)), "skipped anchored child must be marked moved");
        assert!(!moved.contains(&(hidden_child.index() as u32)), "hidden child must not be marked moved");
    }

    // Settle frame: skipped stationary children must be marked moved once more so parent-relative hosts restore them!
    assert_eq!(rt.tick_ex(0.1, 200).unwrap().demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().unwrap();
        let moved = scene_moved_indices(g.view());
        assert!(moved.contains(&(fixed_child.index() as u32)), "settle frame must mark fixed child moved");
        assert!(moved.contains(&(anchored_child.index() as u32)), "settle frame must mark anchored child moved");
    }
}

#[test]
fn c_abi_rejects_short_vtable_and_non_finite_rect_override() {
    let ptr = nv_runtime::nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
    let cfg = NvRuntimeConfig { surface_id: 1, width: 400.0, height: 300.0, scale_factor: 1.0, flags: 0, _reserved: 0 };
    // SAFETY: `ptr` is the static C-ABI runtime interface returned for the current ABI version.
    let (api, handle) = unsafe { (&*ptr, ((*ptr).create)(&raw const cfg)) };
    assert!(!handle.is_null());

    // 1. Short 4-byte struct carrying mismatched struct_size must be rejected BEFORE full vtable read!
    #[repr(C, align(8))]
    struct ShortVtable { struct_size: u32 }
    let short = ShortVtable { struct_size: 4 };
    let mut out_id = 0u64;
    // SAFETY: `short` is 8-byte aligned and readable for `size_of::<u32>()`; runtime checks `struct_size` first.
    let rc_short = unsafe {
        (api.add_tick_hook)(handle, (&raw const short).cast::<NvTickHookVtable>(), core::ptr::null_mut(), &raw mut out_id)
    };
    assert_eq!(rc_short, NvRuntimeStatus::InvalidArg.as_i32());

    // 2. Non-finite rect override emitted across C-ABI must be discarded cleanly!
    unsafe extern "C" fn dummy_tick(_: *mut core::ffi::c_void, _: f32, _: u64, _: *mut u32) -> u32 { NV_TICK_DEMAND_IDLE }
    unsafe extern "C" fn always_has(_: *mut core::ffi::c_void) -> u32 { 1 }
    unsafe extern "C" fn emit_nan(
        ctx: *mut core::ffi::c_void,
        sink: *mut core::ffi::c_void,
        emit_ov: NvEmitPublishOverrideFn,
        _: nativeview_abi::NvEmitResourceOverrideFn,
        _: NvEmitSettledOverrideFn,
    ) {
        // SAFETY: `ctx` points to live `Box<NodeId>` outliving the runtime; `emit_ov` accepts valid `NvPublishOverride`.
        unsafe {
            let node = *(ctx.cast::<NodeId>());
            let ov = NvPublishOverride {
                node_id: node, mask: NV_OVERRIDE_RECT, rect_x: f32::NAN, rect_y: f32::INFINITY,
                rect_width: -50.0, rect_height: f32::NEG_INFINITY, ..NvPublishOverride::default()
            };
            emit_ov(sink, &raw const ov);
        }
    }
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(50.0)).height(Length::points(25.0));
        tx.commit_into(&mut changes);
        n
    };
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    enc.encode(&src, &changes, &mut buf);
    let mut boxed_node = Box::new(node);
    let vtable = NvTickHookVtable {
        struct_size: core::mem::size_of::<NvTickHookVtable>() as u32,
        priority: 10, demand: None, on_commit: None, tick: Some(dummy_tick), set_reduced_motion: None,
        has_publish_overrides: Some(always_has), take_publish_dirty: None, collect_publish_overrides: Some(emit_nan),
        on_scene_reset: None, destroy: None, on_layout: None, on_scroll: None, bind_waker: None,
        set_compositor_anim_caps: None, collect_compositor_animations: None, on_clock: None,
    };
    let mut view = NvSceneView::default();
    // SAFETY: `handle`, `vtable`, `boxed_node`, `buf`, and `view` are valid for the duration of this FFI sequence.
    let r = unsafe {
        assert_eq!((api.add_tick_hook)(handle, &raw const vtable, (&raw mut *boxed_node).cast(), &raw mut out_id), NvRuntimeStatus::Ok.as_i32());
        assert_eq!((api.submit_nv02)(handle, NvBufferSlice::from_slice(&buf)), NvRuntimeStatus::Ok.as_i32());
        assert_eq!((api.scene_acquire)(handle, &raw mut view), NvRuntimeStatus::Ok.as_i32());
        let r = scene_rect(&view, node).unwrap();
        assert_eq!((api.scene_release)(handle), NvRuntimeStatus::Ok.as_i32());
        (api.destroy)(handle);
        r
    };
    assert!(r.x.is_finite() && r.y.is_finite() && (r.width - 50.0).abs() < 1e-3 && (r.height - 25.0).abs() < 1e-3);
}

#[test]
fn clean_commit_layout_passes_fresh_now_ms_and_exit_hold_preserves_rect_settled() {
    // 1. Clean-commit viewport layout frame passes fresh `now_ms` (not stale 0) to `on_layout`.
    struct DeadlineOnLayoutHook { armed: Arc<std::sync::atomic::AtomicBool> }
    impl FrameTickHook for DeadlineOnLayoutHook {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn on_layout(&mut self, _: &NodeStore, _: &[NvLayoutRect], _: &[u8], _: u32) -> TickDemand {
            if self.armed.swap(false, Ordering::AcqRel) { TickDemand::AfterMs(50) } else { TickDemand::Idle }
        }
        fn tick(&mut self, _: &mut Transaction<'_>, _: f32, _: u64) -> TickDemand { TickDemand::Idle }
    }
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut rt = make_runtime();
    let _ = rt.add_tick_hook(Box::new(DeadlineOnLayoutHook { armed: Arc::clone(&armed) })).unwrap();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(50.0)).height(Length::points(50.0));
        tx.commit_into(&mut changes);
    }
    // Seed initial frame via submit_nv02 (now_ms=0), then trigger clean viewport resize at now_ms=1000.
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    armed.store(true, Ordering::Release);
    let _ = rt.set_viewport(nativeview_engine::Viewport { width: 420.0, height: 300.0, scale_factor: 2.0 }).unwrap();
    let o = rt.tick_ex(0.016, 1000).unwrap();
    assert_eq!(o.demand, TickDemand::AfterMs(50), "on_layout AfterMs(50) must anchor at fresh now_ms=1000");

    // 2. `exit_hold` (opacity) settling on the same tick as a rect animation must still settle rect cleanly!
    let mut rt2 = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt2.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook)).unwrap();
    handle.bind_waker(waker);
    let mut src2 = NodeStore::new();
    let mut enc2 = WireEncoder::default();
    let (tab1, pill) = {
        let mut tx = src2.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, p]);
        tx.set_children(bar, &[t0, t1]);
        tx.edit::<Layout>(bar).flex_direction(FlexDirection::Row).width(Length::points(300.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Responsive>(t0).anchor_name("e0");
        tx.edit::<Layout>(t1).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Responsive>(t1).anchor_name("e1");
        tx.edit::<Layout>(p).position(Position::Absolute);
        tx.edit::<Visual>(p).opacity(1.0);
        tx.edit::<Responsive>(p).anchor_target("e0").anchor_placement(AnchorPlacement::Inset).anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(p).transitions(Some(&Transitions::new([
            TransitionSpec::inset(100).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Opacity, 100).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        (t1, p)
    };
    submit_delta(&src2, &changes, &mut enc2, &mut buf, &mut rt2);
    let r1 = scene_rect(rt2.acquire_scene().unwrap().view(), tab1).unwrap();
    {
        let mut tx = src2.tx();
        tx.edit::<Responsive>(pill).anchor_target("e1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src2, &changes, &mut enc2, &mut buf, &mut rt2);
    handle.trigger_exit(pill, MotionPose::new().opacity(0.0));
    let _ = rt2.tick_ex(0.05, 50).unwrap();
    let _ = rt2.tick_ex(0.1, 150).unwrap();
    let g = rt2.acquire_scene().unwrap();
    let v = g.view();
    assert_rect_near(scene_rect(v, pill).unwrap(), r1, 1e-3, "rect must settle even with opacity exit_hold");
    let idx = pill.index() as u32;
    let dirty = if v.dirty_count == 0 {
        &[][..]
    } else {
        // SAFETY: `v` is borrowed from a held `SceneGuard`, so `dirty_indices..dirty_count` is valid.
        unsafe { core::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }
    };
    assert!(scene_moved_indices(v).contains(&idx) || dirty.contains(&idx), "settled pill must notify host");
    drop(g);
    assert_eq!(rt2.tick_ex(0.016, 166).unwrap().demand, TickDemand::Idle);
}
