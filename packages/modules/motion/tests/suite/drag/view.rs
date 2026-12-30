//! `PanEvent` dispatch and the `.drag(..)` modifier on a `ReactiveSurface` whose scene runs the
//! gesture engine (`install_gestures`), driven by raw touch samples like a host.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::InteractionEvent::{PointerDown as Down, PointerMove as Move, PointerUp as Up};
use nativeview_abi::NvGesturePhase as P;
use nativeview_gestures::ScreenEdge;
use nativeview_motion::projection::ProjectionCommand;
use nativeview_motion::value::MotionChannel;
use nativeview_motion::{
    DragAxis, DragConfig, DragController, EdgeSwipeScrubConfig, EdgeSwipeScrubController, Key64, MotionValues,
    NodeMotionExt,
};
use nativeview_reactive::{dispose_scope, ScopeId};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use super::fixture::{bound, card, card_with, Fx};
use super::{pan, settle};

#[test]
fn pan_events_dispatch_like_direct_calls() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let mut d = DragController::new(DragConfig::new().bounds_x(0.0, 300.0).snap_points_x([0.0, 300.0]), x, y);
    d.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    assert!(d.is_dragging());
    d.handle_pan(&pan(P::Active, [12.0, 4.0], [0.0; 2]));
    d.handle_pan(&pan(P::Update, [190.0, -30.0], [0.0; 2]));
    assert_eq!((x.get(), y.get()), (190.0, -30.0));
    d.handle_pan(&pan(P::End, [190.0, -30.0], [400.0, 0.0]));
    assert!(!d.is_dragging());
    assert_eq!(x.velocity(), 400.0);
    settle(values);
    assert_eq!(x.get(), 300.0);

    // A pan the system takes away settles without momentum.
    d.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    d.handle_pan(&pan(P::Active, [-12.0, 0.0], [0.0; 2]));
    d.handle_pan(&pan(P::Update, [-120.0, 0.0], [0.0; 2]));
    d.handle_pan(&pan(P::Cancelled, [-120.0, 0.0], [5_000.0, 0.0]));
    assert!(!d.is_dragging());
    settle(values);
    assert_eq!(x.get(), 300.0, "back to the nearest detent, ignoring the velocity");

    // `Failed` is how a recognizer that never moved ends (`Began -> Failed`), so it never ends a
    // drag: another recognizer that lost to the dragging one reports it.
    d.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    d.handle_pan(&pan(P::Failed, [0.0; 2], [0.0; 2]));
    assert!(!d.is_dragging() && !x.is_animating());
    d.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    d.handle_pan(&pan(P::Active, [-12.0, 0.0], [0.0; 2]));
    d.handle_pan(&pan(P::Failed, [0.0; 2], [0.0; 2]));
    d.handle_pan(&pan(P::Update, [-120.0, 0.0], [0.0; 2]));
    assert_eq!((d.is_dragging(), x.get()), (true, 180.0));
    d.handle_pan(&pan(P::End, [0.0; 2], [0.0; 2]));
    settle(values);
    // `Active` without `Began` (a host that skips it) still starts from the current value.
    d.handle_pan(&pan(P::Active, [-10.0, 0.0], [0.0; 2]));
    assert_eq!(x.get(), 290.0);
}

#[test]
fn pan_recognizer_follows_the_drag_axis() {
    let axes = |axis| DragConfig::new().axis(axis).pan_config().axes();
    assert_eq!(axes(DragAxis::X), (true, false));
    assert_eq!(axes(DragAxis::Y), (false, true));
    assert_eq!(axes(DragAxis::Both), (true, true));
}

#[test]
fn drag_modifier_moves_bound_values_from_touches_and_settles_on_release() {
    let mut c = card(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0).snap_points_x([0.0, 300.0]));
    let store = c.fx.surface.store();
    let parent = store.parent(c.node).expect("mounted");
    assert_eq!(store.children(parent), [c.node], "every modifier lands on the node itself: no wrapper");
    let mut channels: Vec<_> = bound(c.values, c.node).into_iter().map(|(ch, _)| ch).collect();
    channels.sort_by_key(|ch| *ch as u8);
    assert_eq!(channels, [MotionChannel::Opacity, MotionChannel::TranslateX], "only the dragged axis binds");

    c.fx.touch(Down, 0, 50.0, 50.0);
    let t = c.fx.drag(0, [50.0, 50.0], [190.0, 70.0], 7);
    let (x, y) = (c.x.get(), c.y.get());
    assert!((x - 140.0).abs() < 1e-3, "x follows the finger: {x}");
    assert_eq!(y, 0.0, "y is not dragged");
    c.fx.touch(Up, t + 16, 190.0, 70.0);
    assert!(c.x.is_animating(), "the release settles");
    settle(c.values);
    assert_eq!(c.x.get(), 300.0, "flung toward the far detent");

    // Dragging back past the lower bound rubber-bands, and the release springs back (touches
    // inside both the laid-out box and the translated one).
    c.fx.touch(Down, 1_000, 450.0, 100.0);
    let t = c.fx.drag(1_000, [450.0, 100.0], [50.0, 100.0], 10);
    let x = c.x.get();
    assert!(x < 0.0 && x > -100.0, "resisted overscroll: {x}");
    c.fx.touch(Up, t + 200, 50.0, 100.0);
    settle(c.values);
    assert_eq!(c.x.get(), 0.0);
}

#[test]
fn unmounting_mid_drag_settles_and_removes_the_bindings() {
    let mut c = card(DragConfig::new().axis(DragAxis::Both).bounds_y(0.0, 0.0));
    c.fx.touch(Down, 0, 50.0, 50.0);
    c.fx.drag(0, [50.0, 50.0], [80.0, 140.0], 4);
    assert!(c.y.get() > 0.0, "overscrolled y while dragging");
    c.fx.surface.in_root_scope(|| c.shown.set(false));
    c.fx.reconcile();
    assert!(!c.fx.surface.store().is_live(c.node));
    assert!(c.y.is_animating(), "the interrupted drag settles back into its bounds");
    assert!(bound(c.values, c.node).is_empty(), "no binding outlives the node");
    settle(c.values);
    assert_eq!(c.y.get(), 0.0);
}

/// Callbacks run after the drag's `RefCell` borrow ends: one that synchronously disposes the
/// dragged node's scope (its finalizer cancels the drag) neither panics nor loses that cancel.
#[test]
fn a_drag_callback_that_unmounts_the_node_ends_the_drag_once() {
    for unmount_in in ["on_start", "on_end"] {
        let (starts, moves, ends) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let scope: Rc<Cell<Option<ScopeId>>> = Rc::new(Cell::new(None));
        let unmount = {
            let scope = Rc::clone(&scope);
            move || dispose_scope(scope.get().expect("scope"))
        };
        let (st, mv, en) = (Rc::clone(&starts), Rc::clone(&moves), Rc::clone(&ends));
        let (c, owner) = card_with(move |node, x, y| {
            let (st, mv, en, unmount) = (Rc::clone(&st), Rc::clone(&mv), Rc::clone(&en), unmount.clone());
            let um = unmount.clone();
            node.drag_with(
                DragController::new(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0), x, y)
                    .on_start(move |_| {
                        st.set(st.get() + 1);
                        if unmount_in == "on_start" {
                            unmount();
                        }
                    })
                    .on_move(move |_| mv.set(mv.get() + 1))
                    .on_end(move |_| {
                        en.set(en.get() + 1);
                        if unmount_in == "on_end" {
                            um();
                        }
                    }),
            )
        });
        scope.set(Some(owner));
        let mut fx = c.fx;
        fx.touch(Down, 0, 50.0, 50.0);
        let t = fx.drag(0, [50.0, 50.0], [190.0, 50.0], 4);
        fx.touch(Up, t + 16, 190.0, 50.0);
        assert_eq!((starts.get(), ends.get()), (1, 1), "{unmount_in}: the drag ended exactly once");
        if unmount_in == "on_start" {
            assert_eq!(moves.get(), 0, "no move after the unmount ended the drag");
        }
        assert!(bound(c.values, c.node).is_empty(), "{unmount_in}: bindings left with the node");
        settle(c.values);
    }
}

/// `on_activate` usually navigates; when that unmounts the swiping node, its finalizer releases
/// the flight (once) and the activating event's scrub is not sent after that release.
#[test]
fn an_edge_swipe_whose_on_activate_unmounts_the_node_releases_once() {
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let scope: Rc<Cell<Option<ScopeId>>> = Rc::new(Cell::new(None));
    let (lg, sc) = (Rc::clone(&log), Rc::clone(&scope));
    let (c, owner) = card_with(move |node, _, _| {
        let (on_activate, on_release, sink, sc) = (Rc::clone(&lg), Rc::clone(&lg), Rc::clone(&lg), Rc::clone(&sc));
        let controller = EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(Key64::of("photo"), ScreenEdge::LEFT))
            .on_activate(move || {
                on_activate.borrow_mut().push("activate".into());
                dispose_scope(sc.get().expect("scope"));
            })
            .on_release(move |commit| on_release.borrow_mut().push(format!("on_release {commit}")));
        node.edge_swipe_scrub_with(controller, move |cmd| {
            sink.borrow_mut().push(match cmd {
                ProjectionCommand::Scrub { .. } => "scrub".into(),
                ProjectionCommand::ReleaseProgress { commit, .. } => format!("release {commit}"),
                other => format!("{other:?}"),
            });
        })
    });
    scope.set(Some(owner));
    let mut fx = c.fx;
    fx.touch(Down, 0, 2.0, 100.0);
    let t = fx.drag(0, [2.0, 100.0], [120.0, 100.0], 6);
    fx.touch(Up, t + 16, 120.0, 100.0);
    assert_eq!(*log.borrow(), ["activate", "release false", "on_release false"]);
}

/// `start_progress` runs app code like the other callbacks, so it may unmount the node as well.
/// The swipe is over before it began: nothing activates and nothing scrubs.
#[test]
fn a_start_progress_that_unmounts_the_node_leaves_no_swipe() {
    let log: Rc<RefCell<Vec<&str>>> = Rc::default();
    let scope: Rc<Cell<Option<ScopeId>>> = Rc::new(Cell::new(None));
    let (lg, sc) = (Rc::clone(&log), Rc::clone(&scope));
    let (c, owner) = card_with(move |node, _, _| {
        let (sample, activate, release, sink, sc) =
            (Rc::clone(&lg), Rc::clone(&lg), Rc::clone(&lg), Rc::clone(&lg), Rc::clone(&sc));
        let controller = EdgeSwipeScrubController::new(EdgeSwipeScrubConfig::new(Key64::of("photo"), ScreenEdge::LEFT))
            .start_progress(move || {
                sample.borrow_mut().push("sample");
                dispose_scope(sc.get().expect("scope"));
                0.5
            })
            .on_activate(move || activate.borrow_mut().push("activate"))
            .on_release(move |_| release.borrow_mut().push("release"));
        node.edge_swipe_scrub_with(controller, move |_: ProjectionCommand| sink.borrow_mut().push("command"))
    });
    scope.set(Some(owner));
    let mut fx = c.fx;
    fx.touch(Down, 0, 2.0, 100.0);
    let t = fx.drag(0, [2.0, 100.0], [120.0, 100.0], 6);
    fx.touch(Up, t + 16, 120.0, 100.0);
    assert_eq!(*log.borrow(), ["sample"]);
}

#[test]
fn warm_drag_dispatch_allocates_nothing() {
    assert_counts_only_this_thread();
    let mut c = card(DragConfig::new().bounds_x(0.0, 300.0));
    let cycle = |fx: &mut Fx, t0: u64, measure: bool| {
        let mut allocs = 0;
        let mut step = |fx: &mut Fx, kind, ms, x: f32| {
            fx.resolve(1, kind, ms, x, 100.0);
            if kind == Move && measure {
                allocs += count_allocs(|| fx.dispatch()).1;
            } else {
                fx.dispatch();
            }
        };
        step(fx, Down, t0, 320.0);
        for i in 1..=30u64 {
            step(fx, Move, t0 + i * 8, 320.0 + i as f32 * 4.0);
        }
        step(fx, Up, t0 + 300, 440.0);
        fx.reconcile();
        allocs
    };
    let _ = cycle(&mut c.fx, 0, false);
    settle(c.values);
    assert_eq!(cycle(&mut c.fx, 2_000, true), 0, "pan updates reaching the drag allocate");
    assert!(c.x.get() > 0.0);
}

#[test]
fn release_reports_finger_position_and_cancellation_even_when_snaps_are_instant() {
    for phase in [P::End, P::Cancelled] {
        let values = MotionValues::new();
        values.set_preference(nativeview_motion::MotionPreference::Reduce);
        let last = Rc::new(Cell::new(None));
        let capture = last.clone();
        let mut drag = DragController::new(
            DragConfig::new().axis(DragAxis::X).snap_points_x([-80.0, 0.0]),
            values.create(0.0),
            values.create(0.0),
        ).on_end(move |state| capture.set(Some(*state)));
        drag.handle_pan(&pan(P::Active, [-160.0, 0.0], [0.0; 2]));
        drag.handle_pan(&pan(phase, [-160.0, 0.0], [0.0; 2]));
        let result = last.take().expect("drag ended");
        assert_eq!(result.x, -160.0, "the release must preserve full-swipe distance");
        assert_eq!(result.target_x, -80.0);
        assert_eq!(result.cancelled, phase != P::End);
        assert_eq!(drag.x().get(), -80.0);
    }
}

#[test]
fn cancel_mid_drag_ignores_subsequent_updates_until_fresh_began() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(68.0));
    let starts = Rc::new(Cell::new(0u32));
    let moves = Rc::new(Cell::new(0u32));
    let ends: Rc<RefCell<Vec<nativeview_motion::DragState>>> = Rc::default();
    let (st, mv, en) = (Rc::clone(&starts), Rc::clone(&moves), Rc::clone(&ends));
    let mut drag = DragController::new(
        DragConfig::new()
            .axis(DragAxis::Y)
            .bounds_y(0.0, 152.0)
            .snap_points_y([0.0, 68.0, 152.0]),
        x,
        y,
    )
    .on_start(move |_| st.set(st.get() + 1))
    .on_move(move |_| mv.set(mv.get() + 1))
    .on_end(move |s| en.borrow_mut().push(*s));

    // Start dragging upward, then cancel mid-drag (e.g. Escape / backdrop press).
    drag.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    drag.handle_pan(&pan(P::Active, [0.0, -20.0], [0.0; 2]));
    drag.handle_pan(&pan(P::Update, [0.0, -50.0], [0.0; 2]));
    assert!(drag.is_dragging());
    assert_eq!(y.get(), 18.0);
    assert_eq!((starts.get(), moves.get(), ends.borrow().len()), (1, 2, 0));

    drag.cancel();
    assert!(!drag.is_dragging());
    assert_eq!(ends.borrow().len(), 1);
    assert!(ends.borrow()[0].cancelled);
    // Simulate programmatic settle to Closed (152.0) after cancel.
    y.set(152.0);

    // Trailing Update and End events from the cancelled contact must be ignored: no jump, no
    // resurrected drag, no second on_start / on_end!
    drag.handle_pan(&pan(P::Update, [0.0, -60.0], [0.0; 2]));
    drag.handle_pan(&pan(P::Update, [0.0, -70.0], [0.0; 2]));
    drag.handle_pan(&pan(P::End, [0.0, -70.0], [0.0, -900.0]));
    assert!(!drag.is_dragging());
    assert_eq!(y.get(), 152.0, "cancelled contact must not jump the value back to the pointer");
    assert_eq!((starts.get(), moves.get(), ends.borrow().len()), (1, 2, 1));

    // Stranded Update while idle must not auto-begin.
    drag.handle_pan(&pan(P::Update, [0.0, -40.0], [0.0; 2]));
    assert!(!drag.is_dragging());
    assert_eq!(y.get(), 152.0);

    // Cancelling right after Began (before Active) must also ignore subsequent Active/Update.
    drag.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    drag.cancel();
    drag.handle_pan(&pan(P::Active, [0.0, -40.0], [0.0; 2]));
    drag.handle_pan(&pan(P::Update, [0.0, -50.0], [0.0; 2]));
    drag.handle_pan(&pan(P::End, [0.0, -50.0], [0.0; 2]));
    assert_eq!(y.get(), 152.0);
    assert_eq!((starts.get(), moves.get(), ends.borrow().len()), (1, 2, 1));

    // A fresh Began starts cleanly again.
    drag.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    drag.handle_pan(&pan(P::Active, [0.0, -84.0], [0.0; 2]));
    assert!(drag.is_dragging());
    assert_eq!(y.get(), 68.0);
    drag.handle_pan(&pan(P::End, [0.0, -84.0], [0.0; 2]));
    assert_eq!((starts.get(), ends.borrow().len()), (2, 2));
    assert!(!ends.borrow()[1].cancelled);
}

#[test]
fn overlapping_began_emits_cancelled_on_end_before_starting_new_contact() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let starts = Rc::new(Cell::new(0u32));
    let ends: Rc<RefCell<Vec<nativeview_motion::DragState>>> = Rc::default();
    let (st, en) = (Rc::clone(&starts), Rc::clone(&ends));
    let mut drag = DragController::new(
        DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0),
        x,
        y,
    )
    .on_start(move |_| st.set(st.get() + 1))
    .on_end(move |s| en.borrow_mut().push(*s));

    drag.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    drag.handle_pan(&pan(P::Active, [60.0, 0.0], [0.0; 2]));
    drag.handle_pan(&pan(P::Update, [120.0, 0.0], [0.0; 2]));
    assert_eq!(x.get(), 120.0);
    assert!(ends.borrow().is_empty());

    // Overlapping Began without End must emit on_end(cancelled: true) for contact 1, then catch
    // contact 2 in place without jumping.
    drag.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    assert_eq!(ends.borrow().len(), 1);
    assert!(ends.borrow()[0].cancelled);
    assert_eq!(ends.borrow()[0].x, 120.0);
    assert!(drag.is_dragging());
    assert_eq!(x.get(), 120.0);

    // An overlapping Began while the new contact has not moved must not emit a spurious on_end.
    drag.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    assert_eq!(ends.borrow().len(), 1);

    // Moving and releasing contact 2 runs cleanly.
    drag.handle_pan(&pan(P::Update, [30.0, 0.0], [0.0; 2]));
    assert_eq!(x.get(), 150.0);
    assert_eq!(starts.get(), 2);
    drag.handle_pan(&pan(P::End, [30.0, 0.0], [0.0; 2]));
    assert_eq!(ends.borrow().len(), 2);
    assert!(!ends.borrow()[1].cancelled);
    assert_eq!(ends.borrow()[1].x, 150.0);
}
