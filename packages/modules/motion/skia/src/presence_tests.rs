//! Presence exits on `MotionDriver`: the exit animates to its pose under the exit spec, holds it
//! once settled and reports the token, returns with spring velocity when the token is cleared, and
//! settles at once under reduced motion.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_backend_skia::SkiaFrameHook;
use nativeview_motion::{
    is_exit_pending, on_exit_settled, update_presence_motion, EnterExitPreset, ExitToken, FadeOut,
    SpringSpec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Visual};

use crate::engine_parity_tests::{driver_values, targets};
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
