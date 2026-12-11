//! Presence exits on `MotionDriver`: the exit animates to its pose under the exit spec, holds it
//! once settled and reports the token, returns with spring velocity when the token is cleared, and
//! settles at once under reduced motion.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_compositor::CompositorFrameHook;
use nativeview_motion::{
    is_exit_pending, on_exit_settled, update_presence_motion, write_animations, write_starting_pose,
    write_transitions, AnimationSpec, Animations, EnterExitPreset, ExitToken, FadeOut,
    KeyframeStep, Motion, SlideInUp, SpringSpec, TransitionSpec,
};
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Visual};

use crate::engine_parity_tests::{driver_values, targets};
use crate::tests::build_redefine_resource_frame;
use crate::MotionDriver;

const DT: f32 = 1.0 / 60.0;

fn setup(exit: impl Into<EnterExitPreset>) -> (NodeStore, NodeId, MotionDriver) {
    let exit = exit.into();
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Visual>(node).opacity(1.0);
    let (pose, spec) = (exit.as_pose().expect("pose preset"), exit.spec);
    update_presence_motion(&mut tx, node, |p| p.exit = Some((pose, spec)));
    tx.commit_into(&mut changes);
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    (store, node, driver)
}

fn set_exiting(store: &mut NodeStore, driver: &mut MotionDriver, node: NodeId, token: Option<ExitToken>) {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    update_presence_motion(&mut tx, node, |p| p.exiting = token);
    tx.commit_into(&mut changes);
    driver.after_commit(store, &changes, &targets(store));
}

fn listen(token: ExitToken) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    on_exit_settled(token, move || flag.store(true, Ordering::SeqCst));
    done
}

fn opacity(driver: &MotionDriver, store: &NodeStore, node: NodeId) -> f32 {
    driver_values(driver, store, node).opacity
}

#[test]
fn exit_animates_holds_and_reports() {
    let (mut store, node, mut driver) = setup(FadeOut::new().duration_ms(100));
    let token = ExitToken::next();
    let done = listen(token);
    set_exiting(&mut store, &mut driver, node, Some(token));
    let mut prev = opacity(&driver, &store, node);
    assert!((prev - 1.0).abs() < 1e-6, "exit starts from the painted value");
    for _ in 0..3 {
        assert!(driver.advance(DT));
        let cur = opacity(&driver, &store, node);
        assert!(cur < prev, "fading out: {prev} -> {cur}");
        prev = cur;
    }
    assert!(!done.load(Ordering::SeqCst));
    for _ in 0..10 {
        driver.advance(DT);
    }
    assert!(done.load(Ordering::SeqCst), "settled exit reported");
    assert!(!driver.needs_next_frame());
    assert_eq!(opacity(&driver, &store, node), 0.0, "exit pose held until removal");
}

#[test]
fn clearing_the_token_returns_with_spring_velocity() {
    let (mut store, node, mut driver) = setup(FadeOut::new().spring(SpringSpec::gentle()));
    let token = ExitToken::next();
    let done = listen(token);
    set_exiting(&mut store, &mut driver, node, Some(token));
    for _ in 0..6 {
        driver.advance(DT);
    }
    let before = opacity(&driver, &store, node);
    nativeview_motion::forget_exit(token);
    set_exiting(&mut store, &mut driver, node, None);
    assert!((opacity(&driver, &store, node) - before).abs() < 1e-5, "no jump at the reversal");
    driver.advance(DT);
    assert!(opacity(&driver, &store, node) < before, "the fade's velocity carries into the return");
    for _ in 0..240 {
        driver.advance(DT);
    }
    assert!((opacity(&driver, &store, node) - 1.0).abs() < 1e-3, "back on the authored opacity");
    assert!(!done.load(Ordering::SeqCst) && !is_exit_pending(token));
}

#[test]
fn reduced_motion_exit_settles_on_commit() {
    let (mut store, node, mut driver) = setup(FadeOut::new().duration_ms(300));
    driver.set_reduce_animations(true);
    let token = ExitToken::next();
    let done = listen(token);
    set_exiting(&mut store, &mut driver, node, Some(token));
    assert!(done.load(Ordering::SeqCst));
    assert_eq!(opacity(&driver, &store, node), 0.0);
}

#[test]
fn authored_changes_mid_exit_keep_the_exit_pose() {
    let (mut store, node, mut driver) = setup(FadeOut::new().duration_ms(100));
    set_exiting(&mut store, &mut driver, node, Some(ExitToken::next()));
    for _ in 0..12 {
        driver.advance(DT);
    }
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Visual>(node).opacity(0.7);
    tx.commit_into(&mut changes);
    driver.after_commit(&store, &changes, &targets(&store));
    assert_eq!(opacity(&driver, &store, node), 0.0, "an exiting node keeps its exit pose");
}

#[test]
fn exit_reports_when_its_channels_stop_while_the_entry_still_slides() {
    register_core_tables();
    let (enter, exit) = (SlideInUp::new().duration_ms(500), FadeOut::new().duration_ms(100));
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Visual>(node).opacity(1.0);
    write_starting_pose(&mut tx, node, enter.as_pose());
    let exit_pose = exit.as_pose().expect("pose");
    update_presence_motion(&mut tx, node, |p| {
        p.enter = Some(enter.spec);
        p.exit = Some((exit_pose, exit.spec));
    });
    tx.commit_into(&mut changes);
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    driver.advance(DT);
    let token = ExitToken::next();
    let done = listen(token);
    set_exiting(&mut store, &mut driver, node, Some(token));
    let mut last = opacity(&driver, &store, node);
    let mut settled_at = None;
    for frame in 1..=20 {
        driver.advance(DT);
        let cur = opacity(&driver, &store, node);
        assert!(cur <= last + 1e-6, "frame {frame}: opacity rose from {last} to {cur}");
        last = cur;
        if settled_at.is_none() && done.load(Ordering::SeqCst) {
            settled_at = Some(frame);
        }
    }
    assert_eq!(last, 0.0);
    let settled_at = settled_at.expect("exit reported");
    assert!((6..=8).contains(&settled_at), "100 ms exit reported at frame {settled_at}");
    let ty = driver_values(&driver, &store, node).transform.translate_y;
    assert!(ty > 0.0 && driver.needs_next_frame(), "the 500 ms slide still runs ({ty})");
}

#[test]
fn authored_change_on_another_channel_in_the_exit_commit_transitions() {
    let (mut store, node, mut driver) = setup(FadeOut::new().duration_ms(100));
    let mut commit = |edit: &dyn Fn(&mut nativeview_store::Transaction<'_>)| {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        edit(&mut tx);
        tx.commit_into(&mut changes);
        driver.after_commit(&store, &changes, &targets(&store));
    };
    commit(&|tx| {
        tx.edit::<Visual>(node).background(Rgba::rgb(0, 0, 0));
    });
    commit(&|tx| write_transitions(tx, node, &[TransitionSpec::all(200)]));
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Visual>(node).background(Rgba::rgb(200, 0, 0));
    update_presence_motion(&mut tx, node, |p| p.exiting = Some(ExitToken::next()));
    tx.commit_into(&mut changes);
    driver.after_commit(&store, &changes, &targets(&store));
    assert_eq!(driver_values(&driver, &store, node).background.r, 0, "background starts from its painted value");
    for _ in 0..6 {
        driver.advance(DT);
    }
    let r = driver_values(&driver, &store, node).background.r;
    assert!(r > 0 && r < 200, "background transitions ({r})");
}

#[test]
fn keyframe_exit_ended_by_an_in_place_resource_edit_reports_at_once() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let long = Animations::new([AnimationSpec::new("presence-skia-out", 1000, [KeyframeStep::at(1.0).opacity(0.0)])]);
    tx.edit::<Motion>(node).animations_ephemeral(&long);
    tx.commit_into(&mut changes);
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    let token = ExitToken::next();
    let done = listen(token);
    set_exiting(&mut store, &mut driver, node, Some(token));
    driver.advance(DT);
    assert!(!done.load(Ordering::SeqCst), "keyframe exit still playing");
    let rid = store.row::<Motion>(node).animations();
    let frame = build_redefine_resource_frame(rid, &Animations::new([]));
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    WireDecoder::default().apply(&mut tx, &frame).expect("redefine");
    tx.commit_into(&mut changes);
    driver.after_commit(&store, &changes, &targets(&store));
    assert!(done.load(Ordering::SeqCst), "reported in the commit that ended the keyframes");
}

/// Clearing (or replacing) the exiting node's `animations` ends its keyframe exit in that
/// commit, even when the keyframes resource itself stays alive (shared with another node).
#[test]
fn keyframe_exit_ended_by_clearing_its_animations_reports_at_once() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (node, other) = (tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[node, other]);
    let long = [AnimationSpec::new("presence-skia-shared-out", 1000, [KeyframeStep::at(1.0).opacity(0.0)])];
    write_animations(&mut tx, node, &long);
    write_animations(&mut tx, other, &long);
    tx.commit_into(&mut changes);
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    let token = ExitToken::next();
    let done = listen(token);
    set_exiting(&mut store, &mut driver, node, Some(token));
    driver.advance(DT);
    assert!(!done.load(Ordering::SeqCst), "keyframe exit still playing");
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    write_animations(&mut tx, node, &[]);
    tx.commit_into(&mut changes);
    assert!(changes.resources_released.is_empty(), "the keyframes stay alive for the other node");
    driver.after_commit(&store, &changes, &targets(&store));
    assert!(done.load(Ordering::SeqCst), "reported in the commit that cleared the keyframes");
}
