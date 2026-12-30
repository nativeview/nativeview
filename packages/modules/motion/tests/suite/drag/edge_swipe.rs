//! `EdgeSwipeScrubController`: edge-swipe events → `ProjectionCommand`s, commit thresholds, and
//! a round trip through a live `ProjectionEngine` shared-element flight.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::{Key64, NodeId, NvGesturePhase as P};
use nativeview_engine::LayoutRect;
use nativeview_gestures::{CustomEvent, CustomGesturePayload, EdgeSwipeRecognizer, ScreenEdge};
use nativeview_motion::projection::{
    authored_transform, ProjectionCommand, ProjectionHandle, ProjectionLayout,
};
use nativeview_motion::{
    write_layout_projection, EdgeSwipeScrubConfig, EdgeSwipeScrubController, LayoutAnimMode, LayoutProjection,
    Motion, ProjectionEngine, SharedElementConfig,
};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::register_core_tables;
use nativeview_tables::transform::Transform2D;

use super::common;

const KEY: Key64 = Key64::of("photo");

fn event(phase: P, at: [f32; 2], edge: ScreenEdge, inward: f32, velocity: f32) -> CustomEvent {
    let mut payload = CustomGesturePayload::from_f32([0.0, inward, velocity]);
    payload.0[0] = edge.bits() as u32;
    CustomEvent { common: common(phase, at[0], at[1], 0), payload }
}

fn run(c: &mut EdgeSwipeScrubController, evs: &[CustomEvent]) -> Vec<ProjectionCommand> {
    let mut out = Vec::new();
    for ev in evs {
        c.handle_event(ev, |cmd| out.push(cmd));
    }
    out
}

fn scrub(progress: f32, drag_offset: (f32, f32)) -> ProjectionCommand {
    ProjectionCommand::Scrub { layout_id: KEY, progress, drag_offset }
}

fn release(progress_per_s: f32, commit: bool) -> ProjectionCommand {
    ProjectionCommand::ReleaseProgress { layout_id: KEY, progress_per_s, commit }
}

#[test]
fn left_and_right_edges_scrub_progress_and_the_cross_axis_offset() {
    let config = EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT | ScreenEdge::RIGHT).travel_dp(200.0);
    let rec = config.recognizer_config();
    assert_eq!(rec.kind_id, EdgeSwipeRecognizer::KIND);
    assert_eq!(rec, EdgeSwipeRecognizer::config(ScreenEdge::LEFT | ScreenEdge::RIGHT, 0.0, 0.0));

    let mut c = EdgeSwipeScrubController::new(config);
    let left = run(&mut c, &[
        event(P::Began, [4.0, 300.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [24.0, 302.0], ScreenEdge::LEFT, 20.0, 300.0),
        event(P::Update, [104.0, 330.0], ScreenEdge::LEFT, 100.0, 500.0),
        event(P::Update, [504.0, 290.0], ScreenEdge::LEFT, 500.0, 500.0),
        event(P::End, [504.0, 290.0], ScreenEdge::LEFT, 500.0, 50.0),
    ]);
    assert_eq!(left, [scrub(0.1, (0.0, 2.0)), scrub(0.5, (0.0, 30.0)), scrub(1.0, (0.0, -10.0)), release(0.25, true)]);
    assert_eq!(c.progress(), 1.0);
    assert!(!c.is_active());

    let right = run(&mut c, &[
        event(P::Began, [796.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [736.0, 95.0], ScreenEdge::RIGHT, 60.0, 0.0),
        event(P::End, [736.0, 95.0], ScreenEdge::RIGHT, 60.0, -100.0),
    ]);
    assert_eq!(right, [scrub(0.3, (0.0, -5.0)), release(-0.5, false)], "short and slow: back to the source");

    let top = run(&mut EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(KEY, ScreenEdge::TOP)), &[
        event(P::Began, [200.0, 2.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [212.0, 32.0], ScreenEdge::TOP, 30.0, 0.0),
    ]);
    assert_eq!(top, [scrub(0.1, (12.0, 0.0))], "a top-edge swipe follows the finger horizontally");
}

#[test]
fn commit_follows_progress_and_velocity_thresholds() {
    let c = EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT);
    assert!(c.commits(0.45, 0.0), "at the progress threshold");
    assert!(!c.commits(0.44, 599.0));
    assert!(c.commits(0.05, 600.0), "a fast inward fling commits early");
    assert!(!c.commits(0.9, -600.0), "flung back out as fast: cancels");
    assert!(c.commits(0.9, -599.0));
    let strict = c.commit_progress(0.8).commit_velocity(2_000.0);
    assert!(!strict.commits(0.7, 1_999.0) && strict.commits(0.8, 0.0) && strict.commits(0.0, 2_000.0));
    // NaN thresholds fall back to the defaults; negative ones count as 0.
    let nan = c.commit_progress(f32::NAN).commit_velocity(f32::NAN);
    assert_eq!([0.3, 0.45, 0.9].map(|p| nan.commits(p, 0.0)), [false, true, true]);
    assert!(nan.commits(0.0, 600.0) && !nan.commits(0.9, -600.0));
    let negative = c.commit_progress(-1.0).commit_velocity(-50.0);
    assert!(negative.commits(0.0, 0.0), "progress 0 reaches a 0 threshold");
    assert!(!negative.commits(0.9, -1.0), "any outward motion cancels at a 0 velocity threshold");
}

#[test]
fn a_new_contact_releases_a_stuck_swipe_and_active_without_began_starts_in_place() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (a, r) = (Rc::clone(&log), Rc::clone(&log));
    let mut c = EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT))
        .on_activate(move || a.borrow_mut().push("activate".to_string()))
        .on_release(move |commit| r.borrow_mut().push(format!("release {commit}")));
    // A host that never sends `Began`: the drift is measured from the first `Active`.
    let first = run(&mut c, &[
        event(P::Active, [40.0, 200.0], ScreenEdge::LEFT, 30.0, 0.0),
        event(P::Update, [100.0, 230.0], ScreenEdge::LEFT, 90.0, 0.0),
    ]);
    assert_eq!(first, [scrub(0.1, (0.0, 0.0)), scrub(0.3, (0.0, 30.0))]);
    // Its end is lost; the next contact's `Began` releases it before starting over.
    let second = run(&mut c, &[
        event(P::Began, [2.0, 50.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [32.0, 60.0], ScreenEdge::LEFT, 30.0, 0.0),
        event(P::End, [32.0, 60.0], ScreenEdge::LEFT, 30.0, 0.0),
    ]);
    assert_eq!(second, [release(0.0, false), scrub(0.1, (0.0, 10.0)), release(0.0, false)]);
    assert_eq!(*log.borrow(), ["activate", "release false", "activate", "release false"]);
    // After a release, `Active` without `Began` seeds a fresh start again.
    let third = run(&mut c, &[event(P::Active, [300.0, 400.0], ScreenEdge::LEFT, 30.0, 0.0)]);
    assert_eq!(third, [scrub(0.1, (0.0, 0.0))]);
}

#[test]
fn cancel_and_failure_release_toward_the_source_once() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (a, r) = (Rc::clone(&log), Rc::clone(&log));
    let mut c = EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT))
        .on_activate(move || a.borrow_mut().push("activate".to_string()))
        .on_release(move |commit| r.borrow_mut().push(format!("release {commit}")));
    // A swipe that fails before activating emits nothing.
    let none = run(&mut c, &[event(P::Began, [3.0, 10.0], ScreenEdge::empty(), 0.0, 0.0), event(P::Failed, [3.0, 10.0], ScreenEdge::empty(), 0.0, 0.0)]);
    assert!(none.is_empty() && log.borrow().is_empty());
    let cmds = run(&mut c, &[
        event(P::Began, [3.0, 10.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [33.0, 10.0], ScreenEdge::LEFT, f32::NAN, f32::INFINITY),
        event(P::Cancelled, [33.0, 10.0], ScreenEdge::LEFT, 30.0, 900.0),
        event(P::Cancelled, [33.0, 10.0], ScreenEdge::LEFT, 30.0, 900.0),
    ]);
    assert_eq!(cmds, [scrub(0.0, (0.0, 0.0)), release(0.0, false)], "non-finite payloads scrub to 0");
    let mut after = Vec::new();
    c.cancel(|cmd| after.push(cmd));
    assert!(after.is_empty(), "nothing left to cancel");
    assert_eq!(*log.borrow(), ["activate", "release false"]);

    // The handle variant queues the commands for a renderer-owned engine.
    let mut f = Flight::new();
    let handle = ProjectionHandle::default();
    c.handle_event_with_handle(&event(P::Began, [3.0, 10.0], ScreenEdge::empty(), 0.0, 0.0), &handle);
    assert!(!handle.has_pending());
    c.handle_event_with_handle(&event(P::Active, [63.0, 10.0], ScreenEdge::LEFT, 60.0, 0.0), &handle);
    assert!(handle.has_pending() && handle.apply_to(&mut f.eng), "the queued scrub reaches the flight");
    assert_eq!(f.eng.flight_of(f.target).map(|fl| fl.velocity()), Some([0.0; 4]));
}

struct FakeLayout<'a> {
    store: &'a NodeStore,
    rects: &'a HashMap<NodeId, LayoutRect>,
}

impl ProjectionLayout for FakeLayout<'_> {
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.store.is_live(id).then(|| self.rects.get(&id).copied()).flatten()
    }
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        authored_transform(self.store, id)
    }
}

struct Flight {
    store: NodeStore,
    eng: ProjectionEngine,
    rects: HashMap<NodeId, LayoutRect>,
    target: NodeId,
}

impl Flight {
    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        let detached = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        self.eng.on_commit(&self.store, &changes.created, &changes.touched, &changes.removed, detached);
        out
    }

    fn layout(&mut self) {
        self.eng.on_layout(&FakeLayout { store: &self.store, rects: &self.rects }, false);
    }

    /// A shared element flying from a thumbnail to a full-width hero.
    fn new() -> Self {
        register_core_tables();
        let _ = Motion::slot();
        let mut f = Self { store: NodeStore::new(), eng: ProjectionEngine::new(), rects: HashMap::new(), target: NodeId::NULL };
        let shared = Some(LayoutProjection {
            layout_id: KEY,
            shared: SharedElementConfig::new(),
            ..LayoutProjection::new(LayoutAnimMode::None)
        });
        let a = f.commit(|tx| {
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            write_layout_projection(tx, n, shared);
            n
        });
        f.rects.insert(a, LayoutRect { x: 16.0, y: 40.0, width: 80.0, height: 80.0 });
        f.layout();
        let b = f.commit(|tx| {
            tx.set_children(NodeId::ROOT, &[]);
            tx.remove(a);
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            write_layout_projection(tx, n, shared);
            n
        });
        f.rects.insert(b, LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 260.0 });
        f.layout();
        f.target = b;
        assert!(f.eng.flight_of(b).is_some(), "the shared element flies");
        f
    }

    fn settle(&mut self) {
        let settled = (0..4_000).any(|_| {
            let idle = !self.eng.needs_tick();
            if !idle {
                self.eng.tick(1.0 / 120.0);
            }
            idle
        });
        assert!(settled, "the engine never settled");
    }
}

#[test]
fn scrub_and_release_round_trip_through_the_projection_engine() {
    for (end_inward, end_velocity, commit) in [(200.0, 100.0, true), (40.0, 50.0, false), (40.0, 900.0, true)] {
        let mut f = Flight::new();
        let mut c = EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT));
        let cmds = run(&mut c, &[
            event(P::Began, [2.0, 300.0], ScreenEdge::empty(), 0.0, 0.0),
            event(P::Active, [32.0, 300.0], ScreenEdge::LEFT, 30.0, 0.0),
            event(P::Update, [end_inward + 2.0, 320.0], ScreenEdge::LEFT, end_inward, end_velocity),
            event(P::End, [end_inward + 2.0, 320.0], ScreenEdge::LEFT, end_inward, end_velocity),
        ]);
        let (scrubs, rest) = cmds.split_at(cmds.len() - 1);
        for &cmd in scrubs {
            assert!(f.eng.apply(cmd), "the flight accepts {cmd:?}");
        }
        assert_eq!(f.eng.flight_of(f.target).map(|fl| fl.velocity()), Some([0.0; 4]), "scrubbed flights hold still");
        assert_eq!(rest, [release(end_velocity / 300.0, commit)]);
        assert!(f.eng.apply(rest[0]));
        f.settle();
        let pose = f.eng.pose(f.target).is_some();
        assert_eq!(pose, !commit, "commit lands on the laid-out box; a cancel holds at the source");
    }
}

#[test]
fn start_progress_and_begin_from_commit_on_cumulative_progress_and_scrub_in_reverse() {
    use std::cell::Cell;

    #[track_caller]
    fn assert_cmds_close(got: &[ProjectionCommand], want: &[ProjectionCommand], msg: &str) {
        assert_eq!(got.len(), want.len(), "{msg}: len {got:?} vs {want:?}");
        for (a, b) in got.iter().zip(want) {
            match (a, b) {
                (
                    ProjectionCommand::Scrub { layout_id: la, progress: pa, drag_offset: oa },
                    ProjectionCommand::Scrub { layout_id: lb, progress: pb, drag_offset: ob },
                ) => {
                    assert_eq!(la, lb, "{msg}");
                    assert!((pa - pb).abs() < 1e-5, "{msg}: {pa} vs {pb}");
                    assert!((oa.0 - ob.0).abs() < 1e-5 && (oa.1 - ob.1).abs() < 1e-5, "{msg}");
                }
                (
                    ProjectionCommand::ReleaseProgress { layout_id: la, progress_per_s: va, commit: ca },
                    ProjectionCommand::ReleaseProgress { layout_id: lb, progress_per_s: vb, commit: cb },
                ) => {
                    assert_eq!((la, ca), (lb, cb), "{msg}: {a:?} vs {b:?}");
                    assert!((va - vb).abs() < 1e-5, "{msg}: {va} vs {vb}");
                }
                _ => assert_eq!(a, b, "{msg}"),
            }
        }
    }

    let cfg = EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT).travel_dp(200.0);
    let live = Rc::new(Cell::new(0.40f32));
    let sample = Rc::clone(&live);
    let mut c = EdgeSwipeScrubController::new(cfg).start_progress(move || sample.get());

    // Trigger 1: catch mid-flight at 0.40, drag inward +0.30 (60 dp < 90 dp commit threshold on
    // its own, but 0.40 + 0.30 = 0.70 >= 0.45!) -> slow release MUST commit.
    let commit_cmds = run(&mut c, &[
        event(P::Began, [4.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [24.0, 100.0], ScreenEdge::LEFT, 20.0, 0.0),
        event(P::Update, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
        event(P::End, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
    ]);
    assert_cmds_close(
        &commit_cmds,
        &[scrub(0.50, (0.0, 0.0)), scrub(0.70, (0.0, 0.0)), release(0.0, true)],
        "cumulative 0.70 progress must commit even though single-touch delta was 0.30",
    );

    // Trigger 2: catch mid-flight at 0.40, activate inward +0.05, then reverse outward past the
    // touch-down point -> progress MUST scrub smoothly below 0.40 all the way down to 0.0!
    live.set(0.40);
    let reverse_cmds = run(&mut c, &[
        event(P::Began, [20.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [30.0, 100.0], ScreenEdge::LEFT, 10.0, 0.0),
        event(P::Update, [-20.0, 100.0], ScreenEdge::LEFT, -40.0, 0.0),
        event(P::Update, [-60.0, 100.0], ScreenEdge::LEFT, -80.0, 0.0),
        event(P::Update, [-100.0, 100.0], ScreenEdge::LEFT, -120.0, 0.0),
        event(P::End, [-60.0, 100.0], ScreenEdge::LEFT, -80.0, 0.0),
    ]);
    assert_cmds_close(
        &reverse_cmds,
        &[
            scrub(0.45, (0.0, 0.0)),
            scrub(0.20, (0.0, 0.0)),
            scrub(0.0, (0.0, 0.0)),
            scrub(0.0, (0.0, 0.0)),
            release(0.0, false),
        ],
        "outward reversal must scrub cleanly from 0.40 down to 0.0 without stalling",
    );

    // Trigger 3: imperative `begin_from` works before Began, resets on release, and clamps inputs.
    let mut imp = EdgeSwipeScrubController::new(cfg);
    imp.begin_from(0.40);
    assert_eq!(imp.progress(), 0.40);
    let cmds = run(&mut imp, &[
        event(P::Began, [4.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
        event(P::End, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
    ]);
    assert_cmds_close(&cmds, &[scrub(0.70, (0.0, 0.0)), release(0.0, true)], "imperative begin_from");
    // Subsequent swipe without `begin_from` starts cleanly from 0.0 again.
    let fresh = run(&mut imp, &[
        event(P::Began, [4.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
        event(P::End, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
    ]);
    assert_cmds_close(&fresh, &[scrub(0.30, (0.0, 0.0)), release(0.0, false)], "base resets on release");

    imp.begin_from(f32::NAN);
    assert_eq!(imp.progress(), 0.0);
    imp.begin_from(2.5);
    assert_eq!(imp.progress(), 1.0);
    imp.begin_from(-0.5);
    assert_eq!(imp.progress(), 0.0);
}

/// `begin_from` is for the next swipe, and a tap on the edge is not one.
#[test]
fn begin_from_outlives_a_tap_but_not_the_swipe_it_was_for() {
    let config = EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT).travel_dp(200.0);
    let tap = [
        event(P::Began, [4.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Failed, [4.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
    ];
    let swipe = [
        event(P::Began, [4.0, 100.0], ScreenEdge::empty(), 0.0, 0.0),
        event(P::Active, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0),
    ];
    let end = [event(P::End, [64.0, 100.0], ScreenEdge::LEFT, 60.0, 0.0)];
    let mut c = EdgeSwipeScrubController::new(config);
    c.begin_from(0.4);
    assert!(run(&mut c, &tap).is_empty() && run(&mut c, &tap).is_empty());
    // A contact whose end was lost is no swipe either.
    assert!(run(&mut c, &tap[..1]).is_empty());
    run(&mut c, &swipe);
    assert!((c.progress() - 0.7).abs() < 1e-5, "0.4 + 0.3, not {}", c.progress());
    assert_eq!(run(&mut c, &end), [release(0.0, true)]);
    run(&mut c, &swipe);
    assert!((c.progress() - 0.3).abs() < 1e-5, "the next swipe starts over, not at {}", c.progress());
}

/// Cancelling ends the swipe, not the contact: what the finger still does must not start it again.
#[test]
fn a_cancelled_swipe_ignores_the_rest_of_its_contact() {
    let activations = Rc::new(std::cell::Cell::new(0));
    let count = Rc::clone(&activations);
    let mut c = EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(KEY, ScreenEdge::LEFT))
        .on_activate(move || count.set(count.get() + 1));
    let began = event(P::Began, [2.0, 50.0], ScreenEdge::empty(), 0.0, 0.0);
    let active = event(P::Active, [32.0, 50.0], ScreenEdge::LEFT, 30.0, 0.0);
    let rest = [
        event(P::Update, [92.0, 50.0], ScreenEdge::LEFT, 90.0, 0.0),
        event(P::End, [92.0, 50.0], ScreenEdge::LEFT, 90.0, 900.0),
    ];
    let mut released = Vec::new();
    run(&mut c, &[began, active]);
    c.cancel(|cmd| released.push(cmd));
    assert_eq!(released, [release(0.0, false)]);
    assert!(run(&mut c, &rest).is_empty() && !c.is_active());
    // Before it activated, too.
    run(&mut c, &[began]);
    c.cancel(|cmd| released.push(cmd));
    assert!(run(&mut c, &[active]).is_empty() && run(&mut c, &rest).is_empty());
    assert_eq!((released.len(), activations.get()), (1, 1));
    // The next contact swipes again.
    assert_eq!(run(&mut c, &[began, active]), [scrub(0.1, (0.0, 0.0))]);
}
