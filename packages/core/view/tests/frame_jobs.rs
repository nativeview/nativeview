//! The surface's frame-job queue (`FrameJob`, `create_deferred_effect`): budget, order, deferral,
//! scope lifetime, panics, and steady-state allocations, on a manual work clock.
#![cfg(test)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::ext::frame::{set_work_clock, TickDemand};
use nativeview_reactive::{current_scope_id, set_scope_activity, ScopeActivity, ScopeId, Signal};
use nativeview_tables::tables::register_core_tables;
use nativeview_test_support::text::live_texts;
use nativeview_test_support::count_allocs;
use nativeview_view::{
    create_deferred_effect, register_frame_job, Deferred, ErrorBoundary, FrameJob, FrameJobHandle, FrameRank,
    FrameShare, FrameStep, Match, MountCx, Node, ReactiveSurface, Show, Text,
};

nativeview_test_support::install_counting_allocator!();

thread_local! {
    static NOW_US: Cell<u64> = const { Cell::new(0) };
}

/// Runs `f` with the thread's work clock under test control, starting one frame after the last.
fn with_manual_clock(f: impl FnOnce()) {
    register_core_tables();
    let previous = set_work_clock(Some(|| NOW_US.get()));
    next_frame();
    f();
    set_work_clock(previous);
}

fn spend(us: u64) {
    NOW_US.set(NOW_US.get() + us);
}

fn next_frame() {
    spend(16_000);
}

const SHARE: FrameShare = FrameShare { budget_us: nativeview_abi::DurationUs(4_000), max_steps: 1 };

type Log = Rc<RefCell<Vec<usize>>>;

/// `n` deferred effects following one signal, each costing `cost_us`; `rank(i)` orders them.
fn followers(
    n: usize,
    cost_us: u64,
    rank: impl Fn(usize) -> FrameRank + Copy + 'static,
) -> (ReactiveSurface, Signal<u32>, Log) {
    let log: Log = Rc::default();
    let sink = Rc::clone(&log);
    let slot = Rc::new(Cell::new(None));
    let out = Rc::clone(&slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let value = Signal::new(0u32);
        out.set(Some(value));
        for i in 0..n {
            let sink = Rc::clone(&sink);
            create_deferred_effect(
                move || value.get(),
                SHARE,
                move || rank(i),
                || false,
                || {},
                move |_| {
                    spend(cost_us);
                    sink.borrow_mut().push(i);
                },
            );
        }
    });
    surface.reconcile(FrameId(1));
    let value = slot.get().expect("mounted");
    (surface, value, log)
}

fn set(surface: &ReactiveSurface, signal: Signal<u32>, value: u32) {
    surface.run_in_runtime(|| signal.set(value));
}

#[test]
fn work_that_fits_the_budget_lands_in_the_same_frame() {
    with_manual_clock(|| {
        let (mut surface, value, log) = followers(4, 500, |_| FrameRank::OnScreen);
        assert!(log.borrow().is_empty(), "the initial value is already applied");
        assert_eq!(surface.tick_demand(0), TickDemand::Idle);
        set(&surface, value, 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(*log.borrow(), [0, 1, 2, 3]);
        assert_eq!(surface.tick_demand(16), TickDemand::Idle);
    });
}

#[test]
fn work_beyond_the_budget_waits_for_the_next_frame_in_rank_order() {
    with_manual_clock(|| {
        let rank = |i| match i % 3 {
            0 => FrameRank::Background,
            1 => FrameRank::NearScreen,
            _ => FrameRank::OnScreen,
        };
        let (mut surface, value, log) = followers(9, 1_500, rank);
        set(&surface, value, 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(*log.borrow(), [2, 5, 8], "three steps of 1.5 ms use up 4 ms, visible first");
        assert_eq!(surface.tick_demand(16), TickDemand::NextFrame);

        // Another reconcile of the same frame (an event) does not open the budget again.
        surface.reconcile(FrameId(3));
        assert_eq!(log.borrow().len(), 3, "waiting jobs need a new frame");

        next_frame();
        assert!(surface.tick(16));
        surface.reconcile(FrameId(4));
        assert_eq!(*log.borrow(), [2, 5, 8, 1, 4, 7]);
        next_frame();
        assert!(surface.tick(32));
        surface.reconcile(FrameId(5));
        assert_eq!(log.borrow()[6..], [0, 3, 6]);
        assert_eq!(surface.tick_demand(48), TickDemand::Idle);
        assert!(!surface.tick(48));
    });
}

#[test]
fn replaced_values_are_skipped_and_a_return_cancels_the_work() {
    with_manual_clock(|| {
        let seen: Rc<RefCell<Vec<u32>>> = Rc::default();
        let sink = Rc::clone(&seen);
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let (busy, value) = (Signal::new(0u32), Signal::new(0u32));
            out.set(Some((busy, value)));
            create_deferred_effect(move || busy.get(), SHARE, || FrameRank::OnScreen, || false, || {}, |_| spend(5_000));
            create_deferred_effect(move || value.get(), SHARE, || FrameRank::NearScreen, || false, || {}, move |v| {
                sink.borrow_mut().push(*v);
            });
        });
        surface.reconcile(FrameId(1));
        let (busy, value) = slot.get().expect("mounted");
        for v in 1..=3 {
            next_frame();
            surface.run_in_runtime(|| {
                busy.set(v);
                value.set(v);
            });
            surface.reconcile(FrameId(1 + u64::from(v)));
            assert!(seen.borrow().is_empty(), "the frame is spent on the visible job");
        }
        next_frame();
        surface.tick(0);
        surface.reconcile(FrameId(5));
        assert_eq!(*seen.borrow(), [3], "only the newest value is applied");

        next_frame();
        surface.run_in_runtime(|| {
            busy.set(9);
            value.set(9);
        });
        surface.reconcile(FrameId(6));
        surface.run_in_runtime(|| value.set(3));
        next_frame();
        surface.tick(0);
        surface.reconcile(FrameId(7));
        assert_eq!(*seen.borrow(), [3], "the applied value came back before the job ran");
    });
}

#[test]
fn urgent_work_ignores_the_budget() {
    with_manual_clock(|| {
        let log: Log = Rc::default();
        let sink = Rc::clone(&log);
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let value = Signal::new(0u32);
            out.set(Some(value));
            for i in 0..6 {
                let sink = Rc::clone(&sink);
                create_deferred_effect(move || value.get(), SHARE, || FrameRank::OnScreen, move || i % 2 == 1, || {}, move |_| {
                    spend(4_000);
                    sink.borrow_mut().push(i);
                });
            }
        });
        surface.reconcile(FrameId(1));
        set(&surface, slot.get().expect("mounted"), 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(*log.borrow(), [0, 1, 3, 5]);
    });
}

#[test]
fn the_budget_covers_the_reactive_work_a_step_causes() {
    with_manual_clock(|| {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mounts: Rc<Cell<u32>> = Rc::default();
        let count = Rc::clone(&mounts);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let value = Signal::new(0u32);
            out.set(Some(value));
            let mut root = Node::new();
            for _ in 0..6 {
                let shown = Signal::new(0u32);
                create_deferred_effect(move || value.get(), SHARE, || FrameRank::OnScreen, || false, || {}, move |v| shown.set(*v));
                let count = Rc::clone(&count);
                root = root.child(Match::new(move || shown.get(), move |v: &u32| {
                    if *v > 0 {
                        spend(2_000);
                        count.set(count.get() + 1);
                    }
                    Text(format!("v{v}"))
                }));
            }
            root
        });
        surface.reconcile(FrameId(1));
        set(&surface, slot.get().expect("mounted"), 7);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(mounts.get(), 2, "applying costs nothing, mounting what it shows does");
        let texts = live_texts(surface.store());
        assert_eq!(texts.len(), 6, "the others still show the old content: {texts:?}");
        assert_eq!(texts.iter().filter(|t| *t == "v0").count(), 4);
    });
}

#[test]
fn a_deferred_view_requested_beside_a_running_queue_still_waits_for_the_next_frame() {
    with_manual_clock(|| {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let value = Signal::new(0u32);
            out.set(Some(value));
            create_deferred_effect(move || value.get(), SHARE, || FrameRank::OnScreen, || false, || {}, |_| {});
            Node::new().child(Show::new(
                move || value.get() > 0,
                || Deferred::new(|| Text("heavy")).fallback(|| Text("skeleton")),
            ))
        });
        surface.reconcile(FrameId(1));
        set(&surface, slot.get().expect("mounted"), 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(live_texts(surface.store()), ["skeleton"]);
        next_frame();
        assert!(surface.tick(16));
        surface.reconcile(FrameId(3));
        assert_eq!(live_texts(surface.store()), ["heavy"]);
    });
}

#[test]
fn suspended_jobs_ask_for_no_frame_and_disposed_ones_leave_the_queue() {
    with_manual_clock(|| {
        let applied: Rc<Cell<u32>> = Rc::default();
        let sink = Rc::clone(&applied);
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let scope: Rc<Cell<Option<ScopeId>>> = Rc::default();
        let scope_out = Rc::clone(&scope);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let (busy, value, visible) = (Signal::new(0u32), Signal::new(0u32), Signal::new(true));
            out.set(Some((busy, value, visible)));
            create_deferred_effect(move || busy.get(), SHARE, || FrameRank::OnScreen, || false, || {}, |_| spend(5_000));
            Node::new().child(Show::new(visible, move || {
                scope_out.set(Some(current_scope_id()));
                let sink = Rc::clone(&sink);
                create_deferred_effect(move || value.get(), SHARE, || FrameRank::NearScreen, || false, || {}, move |v| sink.set(*v));
                Text("row")
            }))
        });
        surface.reconcile(FrameId(1));
        let (busy, value, visible) = slot.get().expect("mounted");
        next_frame();
        surface.run_in_runtime(|| {
            busy.set(1);
            value.set(1);
        });
        surface.reconcile(FrameId(2));
        assert_eq!(surface.tick_demand(0), TickDemand::NextFrame);

        let row = scope.get().expect("row scope");
        surface.run_in_runtime(|| set_scope_activity(row, ScopeActivity::Suspended));
        assert_eq!(surface.tick_demand(0), TickDemand::Idle);
        next_frame();
        assert!(!surface.tick(0));
        surface.reconcile(FrameId(3));
        assert_eq!(applied.get(), 0);

        surface.run_in_runtime(|| set_scope_activity(row, ScopeActivity::Active));
        assert_eq!(surface.tick_demand(0), TickDemand::NextFrame);
        surface.run_in_runtime(|| visible.set(false));
        surface.reconcile(FrameId(4));
        assert_eq!(surface.tick_demand(0), TickDemand::Idle, "the disposed row left the queue");
        assert_eq!(applied.get(), 0);
    });
}

/// Logs the frame each step runs in and lets `next` request the job again.
struct Requests<F> {
    log: Log,
    frame: Rc<Cell<usize>>,
    handle: Rc<RefCell<Option<FrameJobHandle>>>,
    next: F,
}

impl<F: Fn(&FrameJobHandle, usize)> FrameJob for Requests<F> {
    fn share(&self) -> FrameShare {
        SHARE
    }
    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        self.log.borrow_mut().push(self.frame.get());
        (self.next)(self.handle.borrow().as_ref().expect("registered"), self.log.borrow().len());
        FrameStep::Done
    }
}

type Requested = (ReactiveSurface, Log, Rc<Cell<usize>>, Rc<RefCell<Option<FrameJobHandle>>>);

fn requests(next: impl Fn(&FrameJobHandle, usize) + 'static) -> Requested {
    let (log, frame, handle) = (Log::default(), Rc::new(Cell::new(1)), Rc::new(RefCell::new(None)));
    let job = Requests { log: Rc::clone(&log), frame: Rc::clone(&frame), handle: Rc::clone(&handle), next };
    let out = Rc::clone(&handle);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        *out.borrow_mut() = register_frame_job(job);
    });
    surface.reconcile(FrameId(1));
    (surface, log, frame, handle)
}

fn run_frame(surface: &mut ReactiveSurface, frame: &Cell<usize>) {
    frame.set(frame.get() + 1);
    next_frame();
    surface.tick(0);
    surface.reconcile(FrameId(frame.get() as u64));
}

#[test]
fn a_job_can_request_itself_while_it_runs() {
    with_manual_clock(|| {
        let (mut surface, log, frame, handle) = requests(|job, runs| match runs {
            1 => job.request(),
            2 | 3 => job.request_next_frame(),
            _ => {}
        });
        surface.run_in_runtime(|| handle.borrow().as_ref().expect("job").request());
        for _ in 0..5 {
            run_frame(&mut surface, &frame);
        }
        assert_eq!(*log.borrow(), [2, 2, 3, 4]);
        assert_eq!(surface.tick_demand(0), TickDemand::Idle);
    });
}

#[test]
fn a_job_due_in_this_frame_can_be_put_off_to_the_next() {
    with_manual_clock(|| {
        let (mut surface, log, frame, handle) = requests(|_, _| {});
        surface.run_in_runtime(|| handle.borrow().as_ref().expect("job").request_next_frame());
        frame.set(2);
        next_frame();
        surface.tick(0);
        surface.run_in_runtime(|| handle.borrow().as_ref().expect("job").request_next_frame());
        surface.reconcile(FrameId(2));
        assert!(log.borrow().is_empty());
        run_frame(&mut surface, &frame);
        assert_eq!(*log.borrow(), [3]);
    });
}

#[test]
fn a_delayed_job_runs_once_the_requests_stop() {
    with_manual_clock(|| {
        let (mut surface, log, frame, handle) = requests(|_, _| {});
        for _ in 0..20 {
            surface.run_in_runtime(|| handle.borrow().as_ref().expect("job").request_after(150));
            run_frame(&mut surface, &frame);
            assert!(log.borrow().is_empty(), "every request starts the delay again");
        }
        assert_eq!(surface.tick_demand(0), TickDemand::AfterMs(134), "one timer, no frames");
        spend(134_000);
        run_frame(&mut surface, &frame);
        assert_eq!(log.borrow().len(), 1);
        assert_eq!(surface.tick_demand(0), TickDemand::Idle);
    });
}

struct Panics;

impl FrameJob for Panics {
    fn share(&self) -> FrameShare {
        SHARE
    }
    #[allow(clippy::panic)]
    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        panic!("row renderer failed")
    }
}

#[test]
fn a_panicking_step_reaches_its_error_boundary_and_not_the_queue() {
    with_manual_clock(|| {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let applied: Rc<Cell<u32>> = Rc::default();
        let sink = Rc::clone(&applied);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let value = Signal::new(0u32);
            out.set(Some(value));
            let boundary = ErrorBoundary::new(
                || {
                    register_frame_job(Panics).expect("in a surface").request_next_frame();
                    Text("content")
                },
                |_, _| Text("failed"),
            );
            create_deferred_effect(move || value.get(), SHARE, || FrameRank::Background, || false, || {}, move |v| sink.set(*v));
            Node::new().child(boundary)
        });
        surface.reconcile(FrameId(1));
        assert_eq!(live_texts(surface.store()), ["content"]);
        next_frame();
        set(&surface, slot.get().expect("mounted"), 5);
        surface.tick(0);
        surface.reconcile(FrameId(2));
        assert_eq!(live_texts(surface.store()), ["failed"]);
        assert_eq!(applied.get(), 5, "the other jobs run on");
        assert_eq!(surface.tick_demand(0), TickDemand::Idle);
    });
}

#[test]
fn a_job_requested_by_the_frame_it_runs_in_does_not_wake_the_host_again() {
    with_manual_clock(|| {
        let (mut surface, value, log) = followers(1, 0, |_| FrameRank::OnScreen);
        set(&surface, value, 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(log.borrow().len(), 1);
        assert!(!surface.poll_work(std::task::Waker::noop()), "nothing is left to do");
        assert!(!surface.has_dirty_work());
    });
}

#[test]
fn cheap_work_is_not_capped_by_count() {
    with_manual_clock(|| {
        let (mut surface, value, log) = followers(200, 0, |_| FrameRank::OnScreen);
        set(&surface, value, 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(log.borrow().len(), 200);
    });
}

#[test]
fn a_steady_queue_allocates_nothing() {
    with_manual_clock(|| {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let value = Signal::new(0u32);
            out.set(Some(value));
            for i in 0..64u32 {
                create_deferred_effect(
                    move || value.get(),
                    SHARE,
                    move || if i % 2 == 0 { FrameRank::OnScreen } else { FrameRank::NearScreen },
                    || false,
                    || {},
                    |_| spend(100),
                );
            }
        });
        surface.reconcile(FrameId(1));
        let value = slot.get().expect("mounted");
        let frame = |surface: &mut ReactiveSurface, v: u32| {
            set(surface, value, v);
            next_frame();
            surface.tick(0);
            surface.reconcile(FrameId(1 + u64::from(v)));
            surface.tick_demand(0);
        };
        for v in 1..=8 {
            frame(&mut surface, v);
        }
        let ((), allocs) = count_allocs(|| {
            for v in 9..=40 {
                frame(&mut surface, v);
            }
        });
        assert_eq!(allocs, 0);
    });
}

struct PutOff {
    log: Rc<RefCell<Vec<&'static str>>>,
    hook: Rc<dyn Fn()>,
}

impl FrameJob for PutOff {
    fn share(&self) -> FrameShare {
        SHARE
    }

    fn put_off(&self) {
        self.log.borrow_mut().push("put off");
        (self.hook)();
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        spend(5_000);
        self.log.borrow_mut().push("step");
        FrameStep::Done
    }
}

/// Two jobs of which one fits a frame, inside an error boundary; `hook` runs with each put-off.
fn put_off_jobs(
    hook: impl Fn(&FrameJobHandle) + 'static,
) -> (ReactiveSurface, Rc<RefCell<Vec<&'static str>>>) {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let sink = Rc::clone(&log);
    let hook = Rc::new(hook);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ErrorBoundary::new(
            move || {
                for _ in 0..2 {
                    let own: Rc<RefCell<Option<FrameJobHandle>>> = Rc::default();
                    let (hook, handle) = (Rc::clone(&hook), Rc::clone(&own));
                    let job = PutOff {
                        log: Rc::clone(&sink),
                        hook: Rc::new(move || hook(handle.borrow().as_ref().expect("handle"))),
                    };
                    let registered = register_frame_job(job).expect("queue");
                    registered.request();
                    *own.borrow_mut() = Some(registered);
                }
                Text("jobs")
            },
            |_, _| Text("failed"),
        )
    });
    surface.reconcile(FrameId(1));
    (surface, log)
}

#[test]
fn a_job_without_time_is_put_off_once_per_frame_and_what_that_changes_lands_in_it() {
    with_manual_clock(|| {
        let shown = Rc::new(Cell::new(None));
        let out = Rc::clone(&shown);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let (value, stand_in) = (Signal::new(0u32), Signal::new(false));
            out.set(Some(value));
            for _ in 0..2 {
                create_deferred_effect(
                    move || value.get(),
                    SHARE,
                    || FrameRank::OnScreen,
                    || false,
                    move || stand_in.set(true),
                    |_| spend(5_000),
                );
            }
            Text(move || if stand_in.get() { "waiting" } else { "all shown" })
        });
        surface.reconcile(FrameId(1));
        set(&surface, shown.get().expect("mounted"), 1);
        next_frame();
        surface.reconcile(FrameId(2));
        assert_eq!(live_texts(surface.store()), ["waiting"], "in the frame that had no time");

        let (mut surface, log) = put_off_jobs(|_| {});
        assert_eq!(*log.borrow(), ["step", "put off"]);
        next_frame();
        surface.tick(0);
        surface.reconcile(FrameId(2));
        assert_eq!(*log.borrow(), ["step", "put off", "step"]);
        assert_eq!(surface.tick_demand(16), TickDemand::Idle);
    });
}

#[test]
fn a_job_can_cancel_itself_when_it_is_put_off() {
    with_manual_clock(|| {
        let (surface, log) = put_off_jobs(FrameJobHandle::cancel);
        assert_eq!(*log.borrow(), ["step", "put off"]);
        assert_eq!(surface.tick_demand(16), TickDemand::Idle, "a cancelled job is not queued again");
    });
}

#[test]
fn a_panic_while_put_off_reaches_the_error_boundary_and_not_the_queue() {
    with_manual_clock(|| {
        let (mut surface, _) = put_off_jobs(|_| panic!("no stand-in"));
        next_frame();
        surface.tick(0);
        surface.reconcile(FrameId(2));
        assert_eq!(live_texts(surface.store()), ["failed"]);
        assert_eq!(surface.tick_demand(16), TickDemand::Idle);
    });
}
