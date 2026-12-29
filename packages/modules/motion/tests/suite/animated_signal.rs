//! `use_animated_signal` through `ReactiveSurface`: it runs on the surface's frame clock, follows
//! a changed animation from where it is, honors reduced motion, and asks for no frame at rest.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{ReducedMotion, TraitStore};
use nativeview_motion::value::{use_animated_signal, with_repeat, with_spring, with_timing, MotionAnimation, Repeat};
use nativeview_motion::{EasingCurve, SpringSpec};
use nativeview_reactive::{create_effect, Signal};
use nativeview_view::{Node, ReactiveSurface, Show, TraitProvider};

struct Run {
    surface: ReactiveSurface,
    target: Signal<f32>,
    shown: Signal<bool>,
    seen: Rc<RefCell<Vec<f32>>>,
    frame: u64,
    now_ms: u64,
    reduced: ReactiveTraitStore,
}

/// Mounts a view animating to `target` (from its first value) and records every value shown.
fn run(reduced: bool, initial: f32, animation: fn(f32) -> MotionAnimation) -> Run {
    type MountedSignals = (Signal<f32>, Signal<bool>);
    let seen: Rc<RefCell<Vec<f32>>> = Rc::default();
    let out: Rc<RefCell<Option<MountedSignals>>> = Rc::default();
    let traits = ReactiveTraitStore::new_root(TraitStore::new());
    traits.set::<ReducedMotion>(reduced);
    let for_root = traits.clone();
    let (log, cap) = (Rc::clone(&seen), Rc::clone(&out));
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (target, shown) = (Signal::new(initial), Signal::new(true));
        *cap.borrow_mut() = Some((target, shown));
        let child = Show::new(shown, move || {
            let value = use_animated_signal(target.peek(), move || animation(target.get()));
            let log = Rc::clone(&log);
            create_effect(move || log.borrow_mut().push(value.get()));
            Node::new()
        });
        TraitProvider::new(for_root, child)
    });
    let mut surface = surface;
    let _ = surface.reconcile(FrameId(1));
    let (target, shown) = out.borrow().expect("mounted");
    Run { surface, target, shown, seen, frame: 1, now_ms: 0, reduced: traits }
}

impl Run {
    fn reconcile(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
    }

    fn set(&mut self, v: f32) {
        let target = self.target;
        self.surface.in_root_scope(|| target.set(v));
        self.reconcile();
    }

    fn frame(&mut self, ms: u64) {
        self.now_ms += ms;
        self.surface.tick(self.now_ms);
        self.reconcile();
    }

    fn demand(&self) -> TickDemand {
        self.surface.tick_demand(self.now_ms)
    }

    fn settle(&mut self) {
        for _ in 0..2_000 {
            if self.demand() == TickDemand::Idle {
                return;
            }
            self.frame(7);
        }
        assert_eq!(self.demand(), TickDemand::Idle, "never settled: {:?}", self.seen.borrow().last());
    }

    fn last(&self) -> f32 {
        *self.seen.borrow().last().expect("a value")
    }
}

fn spring(to: f32) -> MotionAnimation {
    with_spring(to, SpringSpec::snappy())
}

#[test]
fn starting_at_the_target_runs_no_frame() {
    let r = run(false, 5.0, spring);
    assert_eq!(r.demand(), TickDemand::Idle);
    assert_eq!(*r.seen.borrow(), [5.0]);
}

#[test]
fn a_new_target_is_reached_exactly_and_the_clock_stops() {
    let mut r = run(false, 0.0, spring);
    r.set(100.0);
    assert_eq!(r.demand(), TickDemand::NextFrame);
    r.settle();
    assert_eq!(r.last(), 100.0);
    assert!(r.seen.borrow().len() > 5, "{:?}", r.seen.borrow());
    let shown = r.seen.borrow().len();
    r.frame(7);
    assert_eq!(r.seen.borrow().len(), shown, "nothing changes at rest");
}

#[test]
fn a_retarget_continues_from_the_value_in_flight() {
    let mut r = run(false, 0.0, |to| with_timing(to, 200, EasingCurve::Linear));
    r.set(100.0);
    r.frame(8);
    r.frame(50);
    let midway = r.last();
    assert!((midway - 25.0).abs() < 1e-3, "50 ms of the frame clock: {midway}");
    r.set(0.0);
    assert_eq!(r.last(), midway);
    r.settle();
    assert_eq!(r.last(), 0.0);
    assert!(r.seen.borrow().iter().all(|v| (0.0..=100.0).contains(v)));
}

#[test]
fn a_stalled_frame_advances_by_at_most_a_tenth_of_a_second() {
    let mut r = run(false, 0.0, |to| with_timing(to, 1_000, EasingCurve::Linear));
    r.set(100.0);
    r.frame(8);
    r.frame(300);
    assert!((r.last() - 10.0).abs() < 0.01, "{}", r.last());
}

#[test]
fn reduced_motion_shows_the_target_without_a_frame() {
    let mut r = run(true, 0.0, spring);
    r.set(100.0);
    assert_eq!((r.last(), r.demand()), (100.0, TickDemand::Idle));
    assert_eq!(*r.seen.borrow(), [0.0, 100.0]);
}

#[test]
fn an_endless_animation_stops_with_its_scope() {
    let mut r = run(false, 0.0, |_| with_repeat(with_timing(1.0, 50, EasingCurve::Linear), Repeat::Infinite, false));
    for _ in 0..5 {
        r.frame(7);
    }
    assert_eq!(r.demand(), TickDemand::NextFrame);
    let shown = r.shown;
    r.surface.in_root_scope(|| shown.set(false));
    r.reconcile();
    assert_eq!(r.demand(), TickDemand::Idle);
}

fn endless(_: f32) -> MotionAnimation {
    with_repeat(with_timing(1.0, 1_000, EasingCurve::Linear), Repeat::Infinite, false)
}

impl Run {
    fn reduce(&mut self, reduced: bool) {
        let traits = self.reduced.clone();
        self.surface.in_root_scope(|| traits.set::<ReducedMotion>(reduced));
        self.reconcile();
    }
}

#[test]
fn turning_reduced_motion_on_ends_a_running_animation_at_once() {
    let mut r = run(false, 0.0, spring);
    r.set(100.0);
    r.frame(8);
    r.frame(16);
    assert!(r.last() < 100.0);
    r.reduce(true);
    assert_eq!((r.last(), r.demand()), (100.0, TickDemand::Idle));
    r.reduce(false);
    assert_eq!((r.last(), r.demand()), (100.0, TickDemand::Idle), "a finished animation does not replay");
}

#[test]
fn an_endless_animation_stands_still_under_reduced_motion_and_comes_back() {
    let mut r = run(true, 0.0, endless);
    assert_eq!(r.demand(), TickDemand::Idle);
    r.reduce(false);
    assert_eq!(r.demand(), TickDemand::NextFrame);
    r.frame(8);
    r.frame(100);
    assert!((r.last() - 0.1).abs() < 1e-3, "starts over from its beginning: {}", r.last());
    r.reduce(true);
    assert_eq!(r.demand(), TickDemand::Idle);
}
