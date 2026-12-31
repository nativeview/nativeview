//! WAAPI presence planning: enter / exit / return segments, spring keyframe stops, velocity kept
//! across an interrupted spring exit, reduced motion, keyframe exits, and the `@starting-style`
//! hand-off.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion::engine::{ChannelMask, ChannelValues};
use nativeview_motion::{
    on_exit_settled, update_presence_motion, write_starting_pose, EasingCurve, EnterExitPreset,
    ExitToken, FadeIn, FadeOut, MotionPose, PresenceMotion, SlideInUp, SpringSpec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::Visual;

use crate::presence::{
    plan_presence, PresenceAction, PresenceFill, PresenceInputs, PresenceRecord, SAFETY_MARGIN_MS,
};
use crate::MotionWebSystem;

fn split(p: impl Into<EnterExitPreset>) -> (MotionPose, nativeview_motion::TransitionSpec) {
    let p = p.into();
    (p.as_pose().expect("pose"), p.spec)
}

fn inputs(presence: PresenceMotion) -> PresenceInputs {
    PresenceInputs {
        presence,
        starting_pose: None,
        authored: ChannelValues::default(),
        elapsed_ms: None,
        carry_elapsed_ms: None,
        keyframes_ms: 0.0,
        reduced: false,
    }
}

fn animate(action: Option<PresenceAction>) -> (crate::PresenceSegment, PresenceFill, Option<ExitToken>) {
    match action {
        Some(PresenceAction::Animate { segment, fill, settle, .. }) => (segment, fill, settle),
        other => panic!("expected an animation, got {other:?}"),
    }
}

fn animate_with_carry(
    action: Option<PresenceAction>,
) -> (crate::PresenceSegment, PresenceFill, Option<ExitToken>, Option<(crate::PresenceSegment, f64)>) {
    match action {
        Some(PresenceAction::Animate { segment, fill, settle, carry }) => (segment, fill, settle, carry),
        other => panic!("expected an animation, got {other:?}"),
    }
}

#[test]
fn first_sight_enters_from_the_starting_pose() {
    let (pose, spec) = split(SlideInUp::by(20.0).opacity(0.0));
    let mut inp = inputs(PresenceMotion { enter: Some(spec), ..PresenceMotion::default() });
    inp.starting_pose = Some(pose);
    let (action, record) = plan_presence(None, &inp);
    let (seg, fill, settle) = animate(action);
    assert_eq!((fill, settle), (PresenceFill::Backwards, None));
    assert_eq!((seg.from.opacity, seg.from.transform.translate_y), (0.0, 20.0));
    assert_eq!(seg.to, ChannelValues::default());
    let (frames, easing) = seg.keyframes();
    assert_eq!(easing, "ease-out");
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].props, vec![("opacity", "0".to_owned()), ("transform", "translate(0,20px) scale(1,1) rotate(0deg)".to_owned())]);
    assert_eq!(frames[1].props[0], ("opacity", "1".to_owned()));
    // A later commit of the same node never replays the entry.
    assert_eq!(plan_presence(Some(record), &inp).0, None);
}

#[test]
fn spring_exit_samples_waapi_stops_and_settles_its_token() {
    let (pose, spec) = split(FadeOut::new().spring(SpringSpec::bouncy()));
    let token = ExitToken::next();
    let inp = inputs(PresenceMotion { exit: Some((pose, spec)), exiting: Some(token), ..PresenceMotion::default() });
    let (seg, fill, settle) = animate(plan_presence(Some(PresenceRecord::default()), &inp).0);
    assert_eq!((fill, settle), (PresenceFill::Forwards, Some(token)));
    assert_eq!(seg.mask, ChannelMask::of(nativeview_motion::engine::Channel::Opacity));
    let (frames, easing) = seg.keyframes();
    assert_eq!(easing, "linear");
    assert!(frames.len() >= 24, "spring sampled into stops: {}", frames.len());
    assert!(frames.windows(2).all(|w| w[0].offset <= w[1].offset));
    assert_eq!(frames.last().map(|f| f.offset), Some(1.0));
    assert_eq!(frames.last().map(|f| f.props.clone()), Some(vec![("opacity", "0".to_owned())]));
    let (op_stops, op_easing) = seg.opacity_stops();
    assert_eq!(op_easing, "linear");
    assert_eq!(op_stops.len(), frames.len());
    assert_eq!(op_stops.last().map(|&(_, o)| o), Some(0.0));
    assert!(seg.duration_ms() > 100.0);
}

#[test]
fn return_mid_spring_exit_keeps_velocity() {
    let (pose, spec) = split(FadeOut::new().spring(SpringSpec::gentle()));
    let token = ExitToken::next();
    let exiting = PresenceMotion { exit: Some((pose, spec)), exiting: Some(token), ..PresenceMotion::default() };
    let (_, record) = plan_presence(Some(PresenceRecord::default()), &inputs(exiting));
    let exit = record.segment.expect("exit segment");
    let elapsed = 120.0;
    let (progress, rate) = exit.progress_at(elapsed);
    assert!(progress > 0.0 && rate > 0.0, "mid-exit: {progress} {rate}");
    let mut back = inputs(PresenceMotion { exiting: None, ..exiting });
    back.elapsed_ms = Some(elapsed);
    let (seg, fill, settle) = animate(plan_presence(Some(record), &back).0);
    assert_eq!((fill, settle), (PresenceFill::Backwards, None));
    assert!((seg.from.opacity - exit.values_at(elapsed).opacity).abs() < 1e-6, "starts where the exit is");
    assert_eq!(seg.to, ChannelValues::default());
    assert!((seg.velocity + rate / progress).abs() < 1e-4, "velocity {} vs {}", seg.velocity, -rate / progress);
    // The fade keeps going for a moment before returning (momentum, not a reflection).
    assert!(seg.values_at(16.0).opacity < seg.from.opacity);
}

#[test]
fn timed_return_starts_at_the_exit_progress() {
    let (pose, spec) = split(FadeOut::new().duration_ms(200).easing(EasingCurve::Linear));
    let token = ExitToken::next();
    let exiting = PresenceMotion {
        exit: Some((pose, spec)),
        exiting: Some(token),
        enter: Some(FadeIn::new().into_spec()),
        ..PresenceMotion::default()
    };
    let (_, record) = plan_presence(Some(PresenceRecord::default()), &inputs(exiting));
    let mut back = inputs(PresenceMotion { exiting: None, ..exiting });
    back.elapsed_ms = Some(50.0);
    let (seg, _, _) = animate(plan_presence(Some(record), &back).0);
    assert!((seg.from.opacity - 0.75).abs() < 1e-5);
    assert_eq!(seg.spec.duration_ms.0, 220, "returns with the enter spec");
    assert_eq!(seg.velocity, 0.0);
}

#[test]
fn reduced_motion_plays_zero_length_segments() {
    let (pose, spec) = split(FadeOut::new().duration_ms(300).delay_ms(100));
    let mut inp = inputs(PresenceMotion { exit: Some((pose, spec)), exiting: Some(ExitToken::next()), ..PresenceMotion::default() });
    inp.reduced = true;
    let (seg, _, _) = animate(plan_presence(None, &inp).0);
    assert_eq!((seg.duration_ms(), seg.delay_ms()), (0.0, 0.0));
    let keep = FadeOut::new().reduced_motion_instant(false);
    let (pose, spec) = split(keep);
    inp.presence.exit = Some((pose, spec));
    inp.presence.exiting = Some(ExitToken::next());
    let (seg, _, _) = animate(plan_presence(None, &inp).0);
    assert_eq!(seg.duration_ms(), 180.0, "opted-out exits still animate");
}

#[test]
fn keyframe_exit_waits_for_css_animations() {
    let token = ExitToken::next();
    let mut inp = inputs(PresenceMotion { exiting: Some(token), ..PresenceMotion::default() });
    inp.keyframes_ms = 400.0;
    match plan_presence(None, &inp).0 {
        Some(PresenceAction::AwaitKeyframes { token: t, timeout_ms }) => {
            assert_eq!((t, timeout_ms), (token, 400.0 + SAFETY_MARGIN_MS));
        }
        other => panic!("expected AwaitKeyframes, got {other:?}"),
    }
}

#[test]
fn ssr_commit_settles_exits_and_skips_starting_style_for_presence_entries() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (pose, spec) = split(FadeIn::new());
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, Some(pose));
        update_presence_motion(&mut tx, n, |p| p.enter = Some(spec));
        tx.commit_into(&mut changes);
        n
    };
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(!ssr.style_css.contains("@starting-style"), "the WAAPI entry replaces @starting-style: {}", ssr.style_css);

    let token = ExitToken::next();
    let settled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&settled);
    on_exit_settled(token, move || flag.store(true, Ordering::SeqCst));
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (pose, spec) = split(FadeOut::new());
    update_presence_motion(&mut tx, node, |p| {
        p.exit = Some((pose, spec));
        p.exiting = Some(token);
    });
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("commit");
    assert!(settled.load(Ordering::SeqCst), "without a DOM the exit is over at once");
}

trait IntoSpec {
    fn into_spec(self) -> nativeview_motion::TransitionSpec;
}

impl IntoSpec for FadeIn {
    fn into_spec(self) -> nativeview_motion::TransitionSpec {
        EnterExitPreset::from(self).spec
    }
}

#[test]
fn return_velocity_scales_to_the_return_span_when_the_authored_value_moved() {
    let (pose, spec) = split(FadeOut::new().spring(SpringSpec::gentle()));
    let exiting = PresenceMotion { exit: Some((pose, spec)), exiting: Some(ExitToken::next()), ..PresenceMotion::default() };
    let (_, record) = plan_presence(Some(PresenceRecord::default()), &inputs(exiting));
    let exit = record.segment.expect("exit segment");
    let elapsed = 120.0;
    let (_, rate) = exit.progress_at(elapsed);
    let cur = exit.values_at(elapsed).opacity;
    let mut back = inputs(PresenceMotion { exiting: None, ..exiting });
    back.elapsed_ms = Some(elapsed);
    back.authored.opacity = 0.9;
    let (seg, _, _) = animate(plan_presence(Some(record), &back).0);
    let expected = rate * (exit.to.opacity - exit.from.opacity) / (0.9 - cur);
    assert!((seg.velocity - expected).abs() < 1e-4, "velocity {} vs {expected}", seg.velocity);
    // The presented value keeps its velocity across the reversal.
    let value_velocity = seg.velocity * (seg.to.opacity - seg.from.opacity);
    assert!((value_velocity - rate * (exit.to.opacity - exit.from.opacity)).abs() < 1e-4);
}

#[test]
fn return_from_a_settled_position_has_no_velocity() {
    let (pose, spec) = split(FadeOut::new().spring(SpringSpec::gentle()));
    let exiting = PresenceMotion { exit: Some((pose, spec)), exiting: Some(ExitToken::next()), ..PresenceMotion::default() };
    let (_, record) = plan_presence(Some(PresenceRecord::default()), &inputs(exiting));
    let mut back = inputs(PresenceMotion { exiting: None, ..exiting });
    back.elapsed_ms = Some(0.0);
    let (seg, _, _) = animate(plan_presence(Some(record), &back).0);
    assert_eq!(seg.velocity, 0.0, "no span to scale into (from == to)");
    assert!(seg.velocity.is_finite());
}

#[test]
fn exit_interrupting_a_spring_entry_keeps_its_velocity() {
    let (enter_pose, enter_spec) = split(FadeIn::new().spring(SpringSpec::gentle()));
    let (exit_pose, exit_spec) = split(FadeOut::new().spring(SpringSpec::gentle()));
    let entering = PresenceMotion {
        enter: Some(enter_spec),
        exit: Some((exit_pose, exit_spec)),
        exiting: None,
        pop_pinned: false,
    };
    let mut first = inputs(entering);
    first.starting_pose = Some(enter_pose);
    let (_, record) = plan_presence(None, &first);
    let enter = record.segment.expect("entry segment");
    let elapsed = 80.0;
    let (_, rate) = enter.progress_at(elapsed);
    let cur = enter.values_at(elapsed).opacity;
    assert!(rate > 0.0 && cur > 0.0 && cur < 1.0, "mid-entry: {cur} {rate}");
    let mut out = inputs(PresenceMotion { exiting: Some(ExitToken::next()), ..entering });
    out.elapsed_ms = Some(elapsed);
    let (seg, fill, _) = animate(plan_presence(Some(record), &out).0);
    assert_eq!(fill, PresenceFill::Forwards);
    assert!((seg.from.opacity - cur).abs() < 1e-6);
    let expected = rate * (enter.to.opacity - enter.from.opacity) / (0.0 - cur);
    assert!(seg.velocity < 0.0, "still rising when the exit starts");
    assert!((seg.velocity - expected).abs() < 1e-4, "velocity {} vs {expected}", seg.velocity);
}

#[test]
fn presence_blur_enter_and_exit_emit_interpolated_waapi_filter_keyframes() {
    use nativeview_motion::engine::Channel;
    use nativeview_tables::filter::{Filter, FilterList};

    // Timed enter: blur(4px) -> blur(0) (padded from none) + opacity 0 -> 1.
    let (enter_pose, enter_spec) = split(FadeIn::new().blur(4.0).duration_ms(200).easing(EasingCurve::Linear));
    let mut inp = inputs(PresenceMotion { enter: Some(enter_spec), ..PresenceMotion::default() });
    inp.starting_pose = Some(enter_pose);
    let (seg, fill, settle) = animate(plan_presence(None, &inp).0);
    assert_eq!((fill, settle), (PresenceFill::Backwards, None));
    assert!(seg.mask.contains(Channel::Filter) && seg.mask.contains(Channel::Opacity));
    let (frames, easing) = seg.keyframes();
    assert_eq!(easing, "linear");
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].props, vec![("opacity", "0".to_owned()), ("filter", "blur(4px)".to_owned())]);
    assert_eq!(frames[1].props, vec![("opacity", "1".to_owned()), ("filter", "blur(0)".to_owned())]);
    assert_eq!(seg.values_at(100.0).filter, FilterList::from_slice(&[Filter::Blur(2.0)]));

    // Timed exit: none -> blur(4px) holds blur(4px) with fill: forwards.
    let (exit_pose, exit_spec) = split(FadeOut::new().blur(4.0).duration_ms(160).easing(EasingCurve::EaseIn));
    let token = ExitToken::next();
    let exit_inp = inputs(PresenceMotion { exit: Some((exit_pose, exit_spec)), exiting: Some(token), ..PresenceMotion::default() });
    let (seg, fill, settle) = animate(plan_presence(Some(PresenceRecord::default()), &exit_inp).0);
    assert_eq!((fill, settle), (PresenceFill::Forwards, Some(token)));
    let (frames, easing) = seg.keyframes();
    assert_eq!(easing, "ease-in");
    assert_eq!(frames[0].props, vec![("opacity", "1".to_owned()), ("filter", "blur(0)".to_owned())]);
    assert_eq!(frames[1].props, vec![("opacity", "0".to_owned()), ("filter", "blur(4px)".to_owned())]);

    // Spring blur-only exit sampled into WAAPI stops and interrupted mid-flight keeps blur velocity.
    let (blur_pose, blur_spec) = split(EnterExitPreset::from(MotionPose::new().blur(6.0)).spring(SpringSpec::gentle()));
    let exiting = PresenceMotion { exit: Some((blur_pose, blur_spec)), exiting: Some(ExitToken::next()), ..PresenceMotion::default() };
    let (_, record) = plan_presence(Some(PresenceRecord::default()), &inputs(exiting));
    let exit = record.segment.expect("blur spring exit");
    let (frames, easing) = exit.keyframes();
    assert_eq!(easing, "linear");
    assert!(frames.len() >= 24);
    assert_eq!(frames.first().unwrap().props, vec![("filter", "blur(0)".to_owned())]);
    assert_eq!(frames.last().unwrap().props, vec![("filter", "blur(6px)".to_owned())]);
    let elapsed = 120.0;
    let (progress, rate) = exit.progress_at(elapsed);
    let mut back = inputs(PresenceMotion { exiting: None, ..exiting });
    back.elapsed_ms = Some(elapsed);
    let (ret, fill, _) = animate(plan_presence(Some(record), &back).0);
    assert_eq!(fill, PresenceFill::Backwards);
    assert!((ret.velocity + rate / progress).abs() < 1e-4, "blur spring velocity preserved: {}", ret.velocity);
    // Reduced motion zeroes blur presence animation when reduced_motion_instant is true.
    let mut rm_inp = exit_inp;
    rm_inp.reduced = true;
    let (rm_seg, _, _) = animate(plan_presence(None, &rm_inp).0);
    assert_eq!((rm_seg.duration_ms(), rm_seg.delay_ms()), (0.0, 0.0));
}

#[test]
fn opacity_exit_layers_over_interrupted_slide_entry_without_clobbering_timing() {
    use nativeview_motion::engine::Channel;
    let (pose, enter) = split(SlideInUp::by(36.0).duration_ms(400));
    let mut inp = inputs(PresenceMotion { enter: Some(enter), ..Default::default() });
    inp.starting_pose = Some(pose);
    let (_, prev) = plan_presence(None, &inp);
    inp.elapsed_ms = Some(50.0);
    inp.presence.exit = Some(split(FadeOut::new().spring(SpringSpec::gentle())));
    inp.presence.exiting = Some(ExitToken::next());
    let (exit, fill, settle, carry) = animate_with_carry(plan_presence(Some(prev), &inp).0);
    assert_eq!(fill, PresenceFill::Forwards);
    assert!(settle.is_some());
    // Primary exit animates ONLY opacity with FadeOut's spec and zero polluted slide velocity.
    assert_eq!(exit.mask, ChannelMask::of(Channel::Opacity));
    assert_eq!(exit.from.opacity, 1.0);
    assert_eq!(exit.to.opacity, 0.0);
    assert_eq!(exit.velocity, 0.0, "disjoint transform entry must not inject velocity into opacity spring");
    // Carry track preserves the in-flight transform entry at its exact elapsed time & timing.
    let (carry_seg, seek_ms) = carry.expect("disjoint in-flight entry preserved on carry track");
    assert_eq!(seek_ms, 50.0);
    assert_eq!(carry_seg.mask, ChannelMask::of(Channel::Transform));
    assert_eq!(carry_seg.spec.duration_ms.0, 400);
    assert_eq!(carry_seg.from.transform.translate_y, 36.0);
    assert_eq!(carry_seg.to.transform.translate_y, 0.0);
}

#[test]
fn partial_overlap_exit_hands_off_shared_channel_and_layers_disjoint_channel() {
    use nativeview_motion::engine::Channel;
    let (pose, enter) = split(SlideInUp::by(24.0).opacity(0.0).spring(SpringSpec::gentle()));
    let mut inp = inputs(PresenceMotion { enter: Some(enter), ..Default::default() });
    inp.starting_pose = Some(pose);
    let (_, prev) = plan_presence(None, &inp);
    let enter_seg = prev.segment.expect("entry segment");
    let elapsed = 80.0;
    let (_, rate) = enter_seg.progress_at(elapsed);
    let cur_op = enter_seg.values_at(elapsed).opacity;
    inp.elapsed_ms = Some(elapsed);
    inp.presence.exit = Some(split(FadeOut::new().spring(SpringSpec::gentle())));
    inp.presence.exiting = Some(ExitToken::next());
    let (action, rec_exit) = plan_presence(Some(prev), &inp);
    let (exit, _, _, carry) = animate_with_carry(action);
    // Shared opacity hands off smoothly with exact carried velocity; transform stays on carry.
    assert_eq!(exit.mask, ChannelMask::of(Channel::Opacity));
    assert!((exit.from.opacity - cur_op).abs() < 1e-6);
    let expected_vel = rate * (enter_seg.to.opacity - enter_seg.from.opacity) / (0.0 - cur_op);
    assert!((exit.velocity - expected_vel).abs() < 1e-4);
    let (carry_seg, seek_ms) = carry.expect("transform continues on carry track");
    assert_eq!(carry_seg.mask, ChannelMask::of(Channel::Transform));
    assert_eq!(seek_ms, elapsed);

    // Returning mid-exit preserves the still-running carry track alongside the return track.
    let mut ret_inp = inputs(PresenceMotion { exiting: None, ..inp.presence });
    ret_inp.elapsed_ms = Some(40.0);
    ret_inp.carry_elapsed_ms = Some(120.0);
    let (ret_action, rec_ret) = plan_presence(Some(rec_exit), &ret_inp);
    let (ret_seg, ret_fill, _, ret_carry) = animate_with_carry(ret_action);
    assert_eq!(ret_fill, PresenceFill::Backwards);
    assert_eq!(ret_seg.mask, ChannelMask::of(Channel::Opacity));
    let (ret_c, ret_c_t) = ret_carry.expect("carry stays alive during return");
    assert_eq!(ret_c.mask, ChannelMask::of(Channel::Transform));
    assert_eq!(ret_c_t, 120.0);

    // Dynamic `.exiting_with` changing channels (BorderRadius) while both return (Opacity) and
    // carry (Transform) are in flight keeps Opacity on carry AND folds Transform into the new
    // exit segment instead of dropping older carry via `.or_else`.
    use nativeview_motion::{TransitionProperty, TransitionSpec};
    let rad_pose = MotionPose::new().border_radius(16.0);
    let rad_spec = TransitionSpec::new(TransitionProperty::BorderRadius, 150).easing(EasingCurve::Linear);
    let mut dyn_inp = inputs(PresenceMotion {
        enter: Some(enter),
        exit: Some((rad_pose, rad_spec)),
        exiting: Some(ExitToken::next()),
        ..PresenceMotion::default()
    });
    dyn_inp.elapsed_ms = Some(30.0);
    dyn_inp.carry_elapsed_ms = Some(140.0);
    let (dyn_action, rec_dyn) = plan_presence(Some(rec_ret), &dyn_inp);
    let (dyn_seg, _, _, dyn_carry) = animate_with_carry(dyn_action);
    assert!(dyn_seg.mask.contains(Channel::BorderRadius));
    assert!(dyn_seg.mask.contains(Channel::Transform), "older carry channel must be folded, not dropped");
    let (dc, _) = dyn_carry.expect("return opacity stays on carry");
    assert_eq!(dc.mask, ChannelMask::of(Channel::Opacity));

    // AwaitKeyframes clears any stale `record.carry`.
    let mut kf_inp = inputs(PresenceMotion {
        exiting: Some(ExitToken::next()),
        exit: None,
        ..PresenceMotion::default()
    });
    kf_inp.keyframes_ms = 200.0;
    let (_, rec_kf) = plan_presence(Some(rec_dyn), &kf_inp);
    assert_eq!(rec_kf.segment, None);
    assert_eq!(rec_kf.carry, None, "AwaitKeyframes must clear stale carry");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_ssr_hydration_skips_presence_entry_but_animates_client_mount() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (pose, spec) = split(FadeIn::new());
    let ssr_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, Some(pose));
        update_presence_motion(&mut tx, n, |p| p.enter = Some(spec));
        tx.commit_into(&mut changes);
        n
    };
    let mut server = WebBackend::new();
    server.register_table_system(MotionWebSystem::new());
    server.commit(&store, &changes).expect("server commit");
    let ssr = server.render_ssr(&store);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    let motion = MotionWebSystem::new();
    let presence = motion.presence_handle();
    client.register_table_system(motion);
    client.commit(&store, &changes).expect("hydrate commit");
    assert_eq!(
        presence.record(ssr_node).and_then(|r| r.segment),
        None,
        "SSR-hydrated node must skip WAAPI .entering(...) animation",
    );

    // Client-mounted addition on the next commit (hydration already finished) animates normally.
    let mut client_changes = ChangeSet::default();
    let client_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[ssr_node, n]);
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, Some(pose));
        update_presence_motion(&mut tx, n, |p| p.enter = Some(spec));
        tx.commit_into(&mut client_changes);
        n
    };
    client.commit(&store, &client_changes).expect("post-hydration commit");
    let seg = presence
        .record(client_node)
        .and_then(|r| r.segment)
        .expect("client-mounted node after hydration must start WAAPI entry");
    assert_eq!(seg.from.opacity, 0.0);
    assert_eq!(seg.to.opacity, 1.0);
}

#[test]
fn returning_exit_reverses_only_active_finite_time() {
    use super::return_time;
    assert_eq!(return_time(650.0, 20.0, 200.0, 2.0), Some(420.0));
    assert_eq!(return_time(85.0, 10.0, 120.0, 1.0), Some(85.0));
    assert_eq!(return_time(85.0, -20.0, 100.0, 1.0), Some(80.0));
    for n in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        assert_eq!(return_time(n, 0.0, 80.0, 1.0), None);
        assert_eq!(return_time(50.0, 0.0, n, 1.0), None);
        assert_eq!(return_time(50.0, 0.0, 80.0, n), None);
    }
}

#[test]
fn presence_segment_progress_at_preserves_non_unit_linear_stops_endpoints() {
    use nativeview_motion::{LinearCurve, TransitionProperty, TransitionSpec};

    let curve = EasingCurve::LinearStops(LinearCurve::parse_css("linear(0.2, 0.8)").unwrap());
    let seg = crate::PresenceSegment {
        mask: ChannelMask::of(nativeview_motion::engine::Channel::Opacity),
        from: ChannelValues { opacity: 0.0, ..ChannelValues::default() },
        to: ChannelValues { opacity: 1.0, ..ChannelValues::default() },
        spec: TransitionSpec::new(TransitionProperty::Opacity, 200)
            .delay_ms(50)
            .easing(curve),
        velocity: 0.0,
    };

    // Before delay and at t = 0: must match curve.evaluate(0.0) = 0.2, not hard-coded 0.0.
    assert_eq!(seg.progress_at(0.0), (0.2, 0.0));
    assert_eq!(seg.progress_at(50.0), (0.2, 0.0));
    assert!((seg.values_at(50.0).opacity - 0.2).abs() < 1e-6);

    // Midpoint (t_ms = 100 / 200 = 0.5): 0.5 with slope (0.8 - 0.2) / 0.2s = 3.0 / s.
    let (mid_p, mid_rate) = seg.progress_at(150.0);
    assert!((mid_p - 0.5).abs() < 1e-5, "mid progress {mid_p}");
    assert!((mid_rate - 3.0).abs() < 1e-3, "mid rate {mid_rate}");

    // At and past duration: must match curve.evaluate(1.0) = 0.8, not hard-coded 1.0.
    assert_eq!(seg.progress_at(250.0), (0.8, 0.0));
    assert_eq!(seg.progress_at(500.0), (0.8, 0.0));
    assert!((seg.values_at(250.0).opacity - 0.8).abs() < 1e-6);

    // Standard curves retain exact 0.0 / 1.0 boundary behavior.
    let std_seg = crate::PresenceSegment {
        spec: TransitionSpec::new(TransitionProperty::Opacity, 200)
            .delay_ms(50)
            .easing(EasingCurve::EaseOut),
        ..seg
    };
    assert_eq!(std_seg.progress_at(0.0), (0.0, 0.0));
    assert_eq!(std_seg.progress_at(50.0), (0.0, 0.0));
    assert_eq!(std_seg.progress_at(250.0), (1.0, 0.0));

    // CSS Easing L1 §2.3.1: Step curves with JumpStart / JumpBoth hold 0.0 during pre-active
    // delay (before-flag set: t_ms < 0.0) and jump at active start (t_ms == 0.0).
    use nativeview_motion::StepPosition;
    for (pos, expected_at_zero) in [
        (StepPosition::JumpStart, 0.25_f32),
        (StepPosition::JumpBoth, 0.2_f32),
        (StepPosition::JumpEnd, 0.0_f32),
        (StepPosition::JumpNone, 0.0_f32),
    ] {
        let step_seg = crate::PresenceSegment {
            spec: TransitionSpec::new(TransitionProperty::Opacity, 200)
                .delay_ms(100)
                .easing(EasingCurve::steps(4, pos)),
            ..seg
        };
        assert_eq!(
            step_seg.progress_at(50.0),
            (0.0, 0.0),
            "{pos:?} during pre-active delay (t_ms < 0) must return (0.0, 0.0)"
        );
        let (p0, r0) = step_seg.progress_at(100.0);
        assert!(
            (p0 - expected_at_zero).abs() < 1e-6 && r0 == 0.0,
            "{pos:?} at active start (t_ms == 0): got ({p0}, {r0}), expected ({expected_at_zero}, 0.0)"
        );
        assert_eq!(step_seg.progress_at(300.0), (1.0, 0.0));
    }
}
