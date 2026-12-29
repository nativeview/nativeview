//! `use_frame_loop` through `ReactiveSurface`: steps get the time that passed, at rest no frame is
//! asked for, and a suspended or removed view does not step.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::Signal;
use nativeview_view::{use_frame_loop, FrameLoop, Node, ReactiveSurface, Show};

struct Run {
    surface: ReactiveSurface,
    shown: Signal<bool>,
    handle: FrameLoop,
    /// The seconds each step got.
    steps: Rc<RefCell<Vec<f32>>>,
    frame: u64,
    now_ms: u64,
}

/// Mounts a view whose loop goes on while `goes_on(step number, handle)`.
fn run(start_on_mount: bool, goes_on: impl Fn(usize, &FrameLoop) -> bool + 'static) -> Run {
    let steps: Rc<RefCell<Vec<f32>>> = Rc::default();
    type OutSlot = Rc<RefCell<Option<(Signal<bool>, FrameLoop)>>>;
    let out: OutSlot = Rc::default();
    let goes_on = Rc::new(goes_on);
    let (log, cap) = (Rc::clone(&steps), Rc::clone(&out));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let shown = Signal::new(true);
        let (log, cap, goes_on) = (Rc::clone(&log), Rc::clone(&cap), Rc::clone(&goes_on));
        Show::new(shown, move || {
            let this: Rc<RefCell<Option<FrameLoop>>> = Rc::default();
            let (log, goes_on, own) = (Rc::clone(&log), Rc::clone(&goes_on), Rc::clone(&this));
            let handle = use_frame_loop(move |dt| {
                log.borrow_mut().push(dt);
                let handle = own.borrow().clone().expect("set below");
                goes_on(log.borrow().len(), &handle)
            });
            *this.borrow_mut() = Some(handle.clone());
            if start_on_mount {
                handle.start();
            }
            *cap.borrow_mut() = Some((shown, handle));
            Node::new()
        })
    });
    let _ = surface.reconcile(FrameId(1));
    let (shown, handle) = out.borrow().clone().expect("mounted");
    Run { surface, shown, handle, steps, frame: 1, now_ms: 1_000 }
}

impl Run {
    fn start(&mut self) -> bool {
        let handle = self.handle.clone();
        self.surface.in_root_scope(|| handle.start())
    }

    fn frame(&mut self, ms: u64) {
        self.now_ms += ms;
        self.surface.tick(self.now_ms);
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
    }

    fn show(&mut self, on: bool) {
        let shown = self.shown;
        self.surface.in_root_scope(|| shown.set(on));
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
    }

    fn demand(&self) -> TickDemand {
        self.surface.tick_demand(self.now_ms)
    }

    fn steps(&self) -> Vec<f32> {
        self.steps.borrow().clone()
    }
}

#[test]
fn a_step_gets_the_seconds_since_the_last_one() {
    let mut run = run(false, |n, _| n < 4);
    run.frame(16);
    assert!(run.steps().is_empty(), "nothing runs before the start");
    assert_eq!(run.demand(), TickDemand::Idle);

    assert!(run.start());
    assert_eq!(run.demand(), TickDemand::NextFrame);
    for ms in [16, 8, 5_000, 16, 16] {
        run.frame(ms);
    }
    assert_eq!(run.steps(), [0.0, 0.008, 0.1, 0.016], "a stall is cut, and `false` ends the loop");
    assert_eq!(run.demand(), TickDemand::Idle);
    assert!(!run.handle.is_running());
}

#[test]
fn starting_again_keeps_the_clock_and_a_stop_resets_it() {
    let mut run = run(false, |_, _| true);
    run.start();
    run.frame(10);
    run.start();
    run.start();
    run.frame(10);
    assert_eq!(run.steps(), [0.0, 0.01], "one step a frame, however often it was started");
    run.handle.stop();
    assert_eq!(run.demand(), TickDemand::Idle);
    run.start();
    run.frame(50);
    assert_eq!(run.steps(), [0.0, 0.01, 0.0]);
    run.handle.stop();
    run.frame(50);
    run.frame(50);
    assert_eq!(run.steps().len(), 3, "a stopped loop does not step");
    run.start();
    run.frame(50);
    assert_eq!(run.steps().last(), Some(&0.0), "nor count the time it stood still");
}

#[test]
fn a_step_can_start_its_own_loop_again() {
    let mut run = run(false, |n, handle| {
        if n == 1 {
            handle.start();
        }
        false
    });
    run.start();
    for _ in 0..4 {
        run.frame(16);
    }
    assert_eq!(run.steps(), [0.0, 0.016]);
}

#[test]
fn a_loop_started_while_building_the_view_begins_with_the_mount() {
    let mut run = run(true, |n, _| n < 2);
    assert_eq!(run.demand(), TickDemand::NextFrame);
    run.frame(16);
    run.frame(16);
    assert_eq!(run.steps(), [0.0, 0.016]);
}

#[test]
fn a_removed_view_does_not_step() {
    let mut run = run(true, |_, _| true);
    run.frame(16);
    run.show(false);
    assert_eq!(run.demand(), TickDemand::Idle);
    run.frame(16);
    assert_eq!(run.steps().len(), 1);
}

#[test]
fn a_step_can_remove_its_own_view() {
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let own = Rc::clone(&shown);
    let mut run = run(true, move |_, _| {
        own.get().expect("set below").set(false);
        true
    });
    shown.set(Some(run.shown));
    run.frame(16);
    run.frame(16);
    assert_eq!(run.steps().len(), 1);
    assert_eq!(run.demand(), TickDemand::Idle);
}
