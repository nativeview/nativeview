//! Whose contact steers a drag, and what becomes of the motion a contact interrupted: a handle
//! inside its own target, second fingers, contacts that never move, and contacts that overlap.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::InteractionEvent::{PointerCancel as Cancel, PointerDown as Down, PointerMove as Move, PointerUp as Up};
use nativeview_abi::NvGesturePhase as P;
use nativeview_motion::value::{with_repeat, with_spring, with_timing, MotionValue, Repeat};
use nativeview_motion::{
    DragAxis, DragConfig, DragController, DragControls, DragState, EasingCurve, MotionPreference, MotionValues,
    NodeMotionExt, SpringSpec, Timeline,
};
use nativeview_reactive::Signal;
use nativeview_view::{Node, Show};

use super::fixture::{boxed, card_with, Fx};
use super::{pan, settle};

type Log = Rc<RefCell<Vec<String>>>;

/// Drags x between two detents.
fn detents() -> DragConfig {
    DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0).snap_points_x([0.0, 300.0])
}

fn logging(controller: DragController, log: &Log) -> DragController {
    let (start, end) = (Rc::clone(log), Rc::clone(log));
    controller.on_start(move |_| start.borrow_mut().push("start".into())).on_end(move |s: &DragState| {
        let how = if s.cancelled { "cancelled" } else { "end" };
        end.borrow_mut().push(format!("{how} {} -> {}", s.x.round(), s.target_x));
    })
}

#[track_caller]
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-3, "{a} != {b}");
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    /// In the top 60 dp of the target.
    Inside,
    /// Right below the target.
    Beside,
}

impl Handle {
    const ALL: [Self; 2] = [Self::Inside, Self::Beside];

    /// Where a finger goes down on it.
    fn y(self) -> f32 {
        if self == Self::Inside { 30.0 } else { 230.0 }
    }
}

/// On the target, outside either handle.
const BODY: f32 = 120.0;

/// A target 200 dp high with a drag handle.
struct Rig {
    fx: Fx,
    values: MotionValues,
    x: MotionValue<f32>,
    log: Log,
    target_shown: Signal<bool>,
    handle_shown: Signal<bool>,
}

fn rig(handle: Handle, listener: bool) -> Rig {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let log = Log::default();
    let shown = Rc::new(Cell::new(None));
    let (l, sh) = (Rc::clone(&log), Rc::clone(&shown));
    let fx = Fx::new(move || {
        let (target_shown, handle_shown) = (Signal::new(true), Signal::new(true));
        sh.set(Some((target_shown, handle_shown)));
        let controls = DragControls::for_axis(DragAxis::X);
        let steer = controls.clone();
        let top = if handle == Handle::Inside { 0.0 } else { 200.0 };
        let grip = move || {
            let steer = steer.clone();
            Show::new(handle_shown, move || {
                Node::new().with(boxed([0.0, top, 600.0, 60.0])).drag_handle(steer.clone())
            })
        };
        let inner = grip.clone();
        let target = Show::new(target_shown, move || {
            let controller = logging(DragController::new(detents().drag_listener(listener), x, y), &l);
            let node = Node::new()
                .with(boxed([0.0, 0.0, 600.0, 200.0]))
                .drag_controller_with_controls(controller, controls.clone());
            if handle == Handle::Inside { node.child(inner()) } else { node }
        });
        let root = Node::new().child(target);
        if handle == Handle::Beside { root.child(grip()) } else { root }
    });
    let (target_shown, handle_shown) = shown.get().expect("mounted");
    Rig { fx, values, x, log, target_shown, handle_shown }
}

impl Rig {
    /// Finger 1 goes down on `y` and drags right by 200 dp in 8 moves.
    fn drag_200(&mut self, y: f32) {
        self.fx.touch(Down, 0, 20.0, y);
        for i in 1..=8u16 {
            self.fx.touch(Move, u64::from(i) * 16, 20.0 + 25.0 * f32::from(i), y);
            close(self.x.get(), 25.0 * f32::from(i));
        }
    }

    fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    fn hide(&mut self, shown: Signal<bool>) {
        self.fx.surface.in_root_scope(|| shown.set(false));
        self.fx.reconcile();
    }
}

/// A handle inside a target that also listens gives one finger two pans. The one that loses
/// reports `Failed`, which is not the end of the one that won.
#[test]
fn a_handle_moves_its_target_with_the_finger_wherever_it_sits() {
    for handle in Handle::ALL {
        for listener in [true, false] {
            let mut r = rig(handle, listener);
            r.drag_200(handle.y());
            assert_eq!(r.log(), ["start"], "{handle:?}, listener {listener}");
            r.fx.touch(Up, 300, 220.0, handle.y());
            settle(r.values);
            assert_eq!(r.x.get(), 300.0, "{handle:?}, listener {listener}");
            assert_eq!(r.log(), ["start", "end 200 -> 300"], "{handle:?}, listener {listener}");
        }
    }
}

#[test]
fn the_target_itself_still_drags_next_to_a_handle() {
    for handle in Handle::ALL {
        let mut r = rig(handle, true);
        r.drag_200(BODY);
        r.fx.touch(Up, 300, 220.0, BODY);
        settle(r.values);
        assert_eq!((r.x.get(), r.log()), (300.0, vec!["start".into(), "end 200 -> 300".into()]), "{handle:?}");
    }
}

#[test]
fn a_second_finger_neither_ends_nor_moves_the_drag_of_the_first() {
    for handle in Handle::ALL {
        let mut r = rig(handle, true);
        r.drag_200(handle.y());
        // It taps the target.
        r.fx.finger(2, Down, 140, 400.0, BODY);
        r.fx.finger(2, Up, 150, 400.0, BODY);
        r.fx.touch(Move, 160, 245.0, handle.y());
        close(r.x.get(), 225.0);
        // It drags the target.
        r.fx.finger(2, Down, 170, 400.0, BODY);
        for i in 1..=4u16 {
            r.fx.finger(2, Move, 170 + u64::from(i) * 16, 400.0 - 40.0 * f32::from(i), BODY);
            close(r.x.get(), 225.0);
        }
        // It lifts, which does not let go of what the first finger holds.
        r.fx.finger(2, Up, 250, 240.0, BODY);
        assert!(!r.x.is_animating(), "{handle:?}");
        r.fx.touch(Move, 260, 255.0, handle.y());
        close(r.x.get(), 235.0);
        assert_eq!(r.log(), ["start"], "{handle:?}");
        r.fx.touch(Up, 500, 255.0, handle.y());
        settle(r.values);
        assert_eq!((r.x.get(), r.log().len()), (300.0, 2), "{handle:?}");
    }
}

#[test]
fn a_second_finger_left_over_after_the_drag_does_not_move_the_settling_value() {
    let mut r = rig(Handle::Beside, true);
    r.drag_200(Handle::Beside.y());
    r.fx.finger(2, Down, 140, 400.0, BODY);
    r.fx.finger(2, Move, 150, 360.0, BODY);
    r.fx.touch(Up, 400, 220.0, Handle::Beside.y());
    assert!(r.x.is_animating());
    r.fx.finger(2, Move, 410, 300.0, BODY);
    r.fx.finger(2, Up, 420, 300.0, BODY);
    assert!(r.x.is_animating(), "the settle goes on");
    settle(r.values);
    assert_eq!((r.x.get(), r.log().len()), (300.0, 2));
}

#[test]
fn a_handle_that_unmounts_ends_only_its_own_drag() {
    for handle in Handle::ALL {
        let mut r = rig(handle, true);
        r.drag_200(BODY);
        r.hide(r.handle_shown);
        r.fx.touch(Move, 160, 230.0, BODY);
        close(r.x.get(), 210.0);
        assert_eq!(r.log(), ["start"], "{handle:?}: the target's own drag goes on");

        let mut r = rig(handle, true);
        r.drag_200(handle.y());
        r.hide(r.handle_shown);
        settle(r.values);
        assert_eq!((r.x.get(), r.log()), (300.0, vec!["start".into(), "cancelled 200 -> 300".into()]), "{handle:?}");
    }
}

#[test]
fn unmounting_the_target_settles_a_drag_its_handle_steers() {
    for listener in [true, false] {
        let mut r = rig(Handle::Beside, listener);
        r.drag_200(Handle::Beside.y());
        r.hide(r.target_shown);
        r.fx.touch(Move, 160, 300.0, Handle::Beside.y());
        settle(r.values);
        assert_eq!(r.x.get(), 300.0, "listener {listener}: never left between two detents");
        assert_eq!(r.log(), ["start", "cancelled 200 -> 300"], "listener {listener}");
    }
}

/// How a contact that never dragged ends.
#[derive(Debug, Clone, Copy)]
enum Unmoved {
    Tap,
    /// The system takes the contact, for a scroll say.
    SystemCancel,
    /// Along the axis the drag does not move.
    Sideways,
}

/// The app is told nothing about a contact that never moved, so what it last asked for has to hold:
/// a sheet it is closing must not stop open because a finger brushed it on the way.
#[test]
fn a_contact_that_never_moves_lets_the_settle_it_caught_go_on() {
    for (from, to) in [(0.0, 300.0), (300.0, 0.0)] {
        for ends in [Unmoved::Tap, Unmoved::SystemCancel, Unmoved::Sideways] {
            let mut caught_early = 0;
            for frames in 1..=24 {
                let log = Log::default();
                let l = Rc::clone(&log);
                let (mut c, _) =
                    card_with(move |node, x, y| node.drag_with(logging(DragController::new(detents(), x, y), &l)));
                c.x.set(from);
                c.x.animate(with_spring(to, SpringSpec::snappy()));
                for _ in 0..frames {
                    c.values.tick(1.0 / 60.0);
                }
                let at = c.x.get();
                caught_early += usize::from((at - from).abs() < 150.0);
                c.fx.touch(Down, 0, 400.0, 100.0);
                assert_eq!((c.x.get(), c.x.is_animating()), (at, false), "the finger catches it");
                match ends {
                    Unmoved::Tap => c.fx.touch(Up, 60, 400.0, 100.0),
                    Unmoved::SystemCancel => c.fx.touch(Cancel, 30, 400.0, 100.0),
                    Unmoved::Sideways => {
                        c.fx.touch(Move, 20, 400.0, 115.0);
                        c.fx.touch(Move, 36, 400.0, 160.0);
                        c.fx.touch(Up, 60, 400.0, 160.0);
                    }
                }
                settle(c.values);
                assert_eq!(c.x.get(), to, "{from} -> {to}, {ends:?} after {frames} frames at {at}");
                assert!(log.borrow().is_empty(), "nothing was dragged");
            }
            assert!(caught_early > 0, "no frame was nearer to the detent it came from");
        }
    }
}

fn controller(config: DragConfig) -> (MotionValues, DragController) {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    (values, DragController::new(config, x, y))
}

#[test]
fn a_caught_animation_goes_on_to_where_all_of_it_was_heading() {
    type Start = fn(MotionValue<f32>);
    let cases: [(&str, Start, f32); 3] = [
        ("timing", |x| x.animate(with_timing(300.0, 200, EasingCurve::Linear)), 300.0),
        (
            "timeline",
            |x| {
                let to = |v| with_timing(v, 100, EasingCurve::Linear);
                Timeline::new().to(x, to(40.0)).to(x, to(80.0)).to(x, to(300.0)).play();
            },
            300.0,
        ),
        // There is no end to go on to.
        ("loop", |x| x.animate(with_repeat(with_timing(100.0, 200, EasingCurve::Linear), Repeat::Infinite, true)), 25.0),
    ];
    for (what, start, rest) in cases {
        let (values, mut d) = controller(detents());
        start(d.x());
        values.tick(0.05);
        d.begin();
        d.cancel();
        settle(values);
        assert!((d.x().get() - rest).abs() < 0.5, "{what}: {} != {rest}", d.x().get());
    }
}

/// Tapping a scroll view stops its fling; only an overscrolled one still has to return.
#[test]
fn a_fling_stops_under_a_tap_unless_it_is_past_the_bound() {
    for past_the_bound in [false, true] {
        let (values, mut d) = controller(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0));
        d.update(100.0, 0.0);
        d.release(3_000.0, 0.0);
        while (d.x().get() > 300.0) != past_the_bound || d.x().get() == 100.0 {
            assert!(values.tick(1.0 / 240.0), "the fling overshoots");
        }
        let at = d.x().get();
        d.begin();
        d.release(0.0, 0.0);
        settle(values);
        assert_eq!(d.x().get(), if past_the_bound { 300.0 } else { at });
    }
}

#[test]
fn a_contact_that_never_moves_leaves_alone_what_it_did_not_catch() {
    // At rest between two detents, because the app wants it there.
    let (values, mut d) = controller(detents());
    d.x().set(120.0);
    d.begin();
    d.cancel();
    assert_eq!((d.x().get(), values.tick(1.0 / 60.0)), (120.0, false));

    // Moved by the app under the resting finger.
    for animated in [true, false] {
        let (values, mut d) = controller(detents());
        d.x().animate(with_spring(300.0, SpringSpec::snappy()));
        values.tick(0.05);
        d.begin();
        if animated {
            d.x().animate(with_spring(0.0, SpringSpec::snappy()));
        } else {
            d.x().set(0.0);
        }
        d.release(0.0, 0.0);
        settle(values);
        assert_eq!(d.x().get(), 0.0, "animated {animated}");
    }
}

/// Puts a second contact on a drag whose first contact never reported its end.
type Overlap = fn(&mut DragController);
const OVERLAPS: [Overlap; 2] = [DragController::begin, |d| d.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]))];

#[test]
fn an_overlapping_contact_holds_the_value_where_the_first_one_left_it() {
    for preference in [MotionPreference::Full, MotionPreference::Reduce] {
        for (i, overlap) in OVERLAPS.into_iter().enumerate() {
            let log = Log::default();
            let (values, d) = controller(detents());
            values.set_preference(preference);
            let mut d = logging(d, &log);
            overlap(&mut d);
            d.update(120.0, 0.0);
            overlap(&mut d);
            assert_eq!(*log.borrow(), ["start", "cancelled 120 -> 0"], "{preference:?}, {i}");
            assert_eq!((d.x().get(), d.x().is_animating()), (120.0, false), "{preference:?}, {i}: no jump, no settle");
            d.update(1.0, 0.0);
            assert_eq!(d.x().get(), 121.0, "{preference:?}, {i}");
            // The contact that is left still settles it.
            overlap(&mut d);
            d.cancel();
            settle(values);
            assert_eq!(d.x().get(), 0.0, "{preference:?}, {i}: not left between two detents");
        }
    }
}

/// `on_end` runs before the new contact takes the value, so what it does to the value counts, and
/// does not go on under the finger.
#[test]
fn an_overlapping_contact_starts_from_what_on_end_made_of_the_value() {
    for (preference, held) in [(MotionPreference::Full, 120.0), (MotionPreference::Reduce, 300.0)] {
        let values = MotionValues::new();
        values.set_preference(preference);
        let (x, y) = (values.create(0.0), values.create(0.0));
        let to_open = DragController::new(detents(), x, y).on_end(move |s| {
            if s.cancelled {
                x.animate(with_spring(300.0, SpringSpec::snappy()));
            }
        });
        let shared = Rc::new(RefCell::new(to_open));
        let controls = DragControls::new();
        controls.attach(&shared);
        controls.start();
        controls.update(120.0, 0.0);
        controls.start();
        for _ in 0..6 {
            values.tick(1.0 / 60.0);
        }
        assert_eq!(x.get(), held, "{preference:?}: held under the finger");
        controls.update(-1.0, 0.0);
        assert_eq!(x.get(), held - 1.0, "{preference:?}");
        controls.start();
        controls.release(0.0, 0.0);
        settle(values);
        assert_eq!(x.get(), 300.0, "{preference:?}: goes where on_end sent it");
    }
}

#[test]
fn on_end_may_refuse_the_contact_that_overlaps() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let controls = DragControls::new();
    let refuse = controls.clone();
    let shared = Rc::new(RefCell::new(DragController::new(detents(), x, y).on_end(move |_| refuse.cancel())));
    controls.attach(&shared);
    controls.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    controls.handle_pan(&pan(P::Active, [120.0, 0.0], [0.0; 2]));
    controls.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    assert!(!controls.is_dragging());
    controls.handle_pan(&pan(P::Active, [90.0, 0.0], [0.0; 2]));
    controls.handle_pan(&pan(P::Update, [100.0, 0.0], [0.0; 2]));
    controls.handle_pan(&pan(P::End, [100.0, 0.0], [900.0, 0.0]));
    settle(values);
    assert_eq!(x.get(), 0.0, "the refused contact moved nothing");
    controls.handle_pan(&pan(P::Began, [0.0; 2], [0.0; 2]));
    controls.handle_pan(&pan(P::Active, [30.0, 0.0], [0.0; 2]));
    assert_eq!(x.get(), 30.0, "the next one does");
}
