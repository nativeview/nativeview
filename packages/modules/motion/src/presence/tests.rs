//! `PresenceMotion` encoding, the settle registry, and preset construction.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nativeview_tables::transform::Transform2D;

use super::*;
use crate::{AnimationSpec, EasingCurve, IterationCount, KeyframeStep, MotionPose, SpringSpec, TransitionSpec};

fn words(p: &PresenceMotion) -> Vec<u32> {
    let mut out = Vec::new();
    assert!(p.write_words(&mut out));
    out
}

#[test]
fn presence_motion_round_trips_every_field() {
    let token = ExitToken::next();
    let full = PresenceMotion {
        enter: Some(TransitionSpec::all(240).delay_ms(30)),
        exit: Some((
            MotionPose::new().opacity(0.0).transform(Transform2D::scale(0.9)).blur(3.5),
            TransitionSpec::spring(crate::TransitionProperty::All, SpringSpec::snappy()),
        )),
        exiting: Some(token),
    };
    let w = words(&full);
    assert!(PresenceMotion::validate(&w));
    let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_ne_bytes()).collect();
    assert_eq!(PresenceMotion::decode_bytes(&bytes), Some(full));
    for partial in [
        PresenceMotion { enter: full.enter, ..PresenceMotion::default() },
        PresenceMotion { exit: full.exit, ..PresenceMotion::default() },
        PresenceMotion { exiting: Some(token), ..PresenceMotion::default() },
    ] {
        let bytes: Vec<u8> = words(&partial).iter().flat_map(|x| x.to_ne_bytes()).collect();
        assert_eq!(PresenceMotion::decode_bytes(&bytes), Some(partial));
    }
}

#[test]
fn presence_motion_rejects_malformed_words() {
    let w = words(&PresenceMotion { exiting: Some(ExitToken::next()), ..PresenceMotion::default() });
    let mut no_token = w.clone();
    no_token[1] = 0;
    no_token[2] = 0;
    assert!(!PresenceMotion::validate(&no_token), "exiting flag without a token");
    let mut stray_spec = w.clone();
    stray_spec[4] = 1;
    assert!(!PresenceMotion::validate(&stray_spec), "spec words without their flag");
    let mut stray_pose = w.clone();
    let pose_at = w.len() - crate::pose::POSE_WORDS;
    stray_pose[pose_at] = 1;
    assert!(!PresenceMotion::validate(&stray_pose), "exit pose words without HAS_EXIT");
    stray_pose[pose_at] = 0;
    stray_pose[pose_at + 4] = 1.0f32.to_bits();
    assert!(!PresenceMotion::validate(&stray_pose), "unmasked exit pose values without HAS_EXIT");
    let mut unknown_flag = w.clone();
    unknown_flag[0] |= 1 << 7;
    assert!(!PresenceMotion::validate(&unknown_flag));
    assert!(!PresenceMotion::validate(&w[..w.len() - 1]));
    assert!(!PresenceMotion::default().write_words(&mut Vec::new()), "an empty resource is never stored");
}

#[test]
fn update_presence_motion_merges_and_detaches_when_empty() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    update_presence_motion(&mut tx, node, |p| p.enter = Some(TransitionSpec::all(100)));
    update_presence_motion(&mut tx, node, |p| p.exiting = Some(ExitToken::next()));
    tx.commit_into(&mut ChangeSet::default());
    let p = read_presence_motion(&store, node).expect("presence");
    assert!(p.enter.is_some() && p.exiting.is_some());
    let mut tx = store.tx();
    write_presence_motion(&mut tx, node, PresenceMotion::default());
    tx.commit_into(&mut ChangeSet::default());
    assert!(!store.has::<crate::Motion>(node), "empty motion row detached");
}

#[test]
fn settle_calls_the_listener_once_and_forget_drops_it() {
    let calls = Arc::new(AtomicU32::new(0));
    let token = ExitToken::next();
    let c = Arc::clone(&calls);
    on_exit_settled(token, move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    assert!(is_exit_pending(token));
    settle_exit(token);
    settle_exit(token);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let other = ExitToken::next();
    let c = Arc::clone(&calls);
    on_exit_settled(other, move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    forget_exit(other);
    settle_exit(other);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(ExitToken::next() > other, "tokens increase");
}

#[test]
fn exit_tokens_increase_and_are_never_zero() {
    let (a, b) = (ExitToken::next(), ExitToken::next());
    assert_ne!(a.get(), 0);
    assert_eq!(b.get(), a.get() + 1);
    assert_eq!(ExitToken::from_raw(a.get()), Some(a));
    assert_eq!(ExitToken::from_raw(0), None);
}

#[test]
fn slide_presets_move_in_their_named_direction() {
    let t = |p: EnterExitPreset| p.as_pose().and_then(|p| p.transform).map(|t| (t.translate_x, t.translate_y));
    assert_eq!(t(SlideInUp::by(10.0).into()), Some((0.0, 10.0)), "enters moving up: starts below");
    assert_eq!(t(SlideInDown::new().into()), Some((0.0, -DEFAULT_SLIDE_PX)));
    assert_eq!(t(SlideInLeft::by(8.0).into()), Some((8.0, 0.0)));
    assert_eq!(t(SlideInRight::by(8.0).into()), Some((-8.0, 0.0)));
    assert_eq!(t(SlideOutUp::by(5.0).into()), Some((0.0, -5.0)), "exits moving up: ends above");
    assert_eq!(t(SlideOutDown::by(5.0).into()), Some((0.0, 5.0)));
    assert_eq!(t(SlideOutLeft::by(5.0).into()), Some((-5.0, 0.0)));
    assert_eq!(t(SlideOutRight::by(5.0).into()), Some((5.0, 0.0)));
}

#[test]
fn presets_carry_their_pose_and_timing() {
    let fade: EnterExitPreset = FadeIn::new().into();
    assert_eq!(fade.as_pose(), Some(MotionPose::new().opacity(0.0)));
    assert_eq!(fade.spec.duration_ms.0, DEFAULT_ENTER_MS);
    let out: EnterExitPreset = FadeOut::new().into();
    assert_eq!((out.spec.duration_ms.0, out.spec.easing), (DEFAULT_EXIT_MS, EasingCurve::EaseIn));
    let zoom = ZoomOut::new().as_pose_scale();
    assert_eq!(zoom, Some(0.0));
    let scale: EnterExitPreset = ScaleIn::at(0.8).into();
    assert_eq!(scale.as_pose().and_then(|p| p.opacity), Some(0.0));
    assert_eq!(scale.as_pose().and_then(|p| p.transform).map(|t| t.scale_x), Some(0.8));
    let sprung = SlideInUp::new().delay_ms(40).spring(SpringSpec::bouncy()).reduced_motion_instant(false);
    assert_eq!(sprung.spec.easing, EasingCurve::Spring(SpringSpec::bouncy()));
    assert_eq!(sprung.spec.delay_ms.0, 40, "spring keeps the delay");
    assert!(!sprung.spec.reduced_motion_instant);
    assert_eq!(sprung.spec.duration_ms.0, (SpringSpec::bouncy().settle_duration_s() * 1000.0).round() as u32);
    let faded = SlideOutDown::new().opacity(0.0);
    assert_eq!(faded.as_pose().and_then(|p| p.opacity), Some(0.0));
    let blurred = FadeIn::new().blur(3.0);
    assert_eq!(blurred.as_pose(), Some(MotionPose::new().opacity(0.0).blur(3.0)));
    assert!(blurred.spec.reduced_motion_instant);
    let chained = SlideInUp::by(12.0).opacity(0.0).blur(2.5).duration_ms(260);
    assert_eq!(chained.as_pose().and_then(|p| p.blur), Some(2.5));
    assert_eq!(chained.as_pose().and_then(|p| p.opacity), Some(0.0));
    let from_pose = EnterExitPreset::pose(MotionPose::new().opacity(0.0).blur(2.5), 200);
    assert_eq!(from_pose.as_pose(), Some(MotionPose::new().opacity(0.0).blur(2.5)));
}

#[test]
fn keyframe_presets_play_once_with_the_preset_timing() {
    let wiggle = AnimationSpec::new("wiggle", 600, [KeyframeStep::at(0.5).rotate_deg(8.0)]).infinite();
    let preset = EnterExitPreset::keyframes(wiggle)
        .blur(4.0)
        .duration_ms(300)
        .delay_ms(20)
        .easing(EasingCurve::Linear);
    assert_eq!(preset.as_pose(), None);
    let anim = preset.animation().expect("keyframes");
    assert_eq!(anim.iteration_count, IterationCount::Finite(1.0), "infinite exits would never settle");
    assert_eq!((anim.duration_ms.0, anim.delay_ms.0), (300, 20));
    assert_eq!(anim.default_easing, EasingCurve::Linear);
    assert_eq!(anim.fill_mode, crate::AnimationFillMode::Both);
    assert_eq!(FadeIn::new().opacity(0.5).animation(), None);
}

impl ZoomOut {
    fn as_pose_scale(self) -> Option<f32> {
        EnterExitPreset::from(self).as_pose().and_then(|p| p.transform).map(|t| t.scale_x)
    }
}
