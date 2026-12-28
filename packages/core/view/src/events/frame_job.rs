//! Work a surface spreads over frames ([`FrameJob`]): one queue and one time budget per surface,
//! shared by progressive mounting, deferred views, and recycled list slots.
//!
//! `ReactiveSurface::reconcile` runs the queue after its effects settled. Jobs run in
//! [`FrameRank`] order, one [`FrameJob::step`] at a time, and the reactive work a step causes is
//! flushed before the clock is read again, so the budget covers what a step really costs. What
//! does not fit waits for the next frame, which `tick_demand` asks for.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::DurationUs;
use nativeview_engine::ext::frame::{TickDemand, work_clock_us};
use nativeview_reactive::{
    ScopeId, catch_boundary_panic, create_effect, current_scope_id, current_surface_waker,
    in_scope, is_scope_active, is_scope_alive, on_activate, on_cleanup, throw_error,
    try_use_context, untrack,
};

use crate::context::MountCx;
use crate::origins::WrittenBy;

/// Runs of the queue closer together than this belong to one frame and share its budget: a frame's
/// events and its frame callback each reconcile once. Below a 144 Hz frame, so every frame up to
/// that rate gets a budget; faster displays get one every other frame.
const FRAME_WINDOW_US: u64 = 6_000;

/// Steps one run takes when the thread has no work clock.
const UNTIMED_STEPS: usize = 32;

/// Order in which queued [`FrameJob`]s run within a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum FrameRank {
    /// Its result is on screen.
    OnScreen,
    /// Its result can scroll on screen soon.
    NearScreen,
    /// Nobody waits for it.
    #[default]
    Background,
}

/// Outcome of one [`FrameJob::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStep {
    /// Nothing is left; the job runs again only when requested.
    Done,
    /// The job has more steps.
    More,
}

/// How much of a frame a [`FrameJob`] may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameShare {
    /// The job starts no step once the surface's jobs have used this much of the frame.
    pub budget_us: DurationUs,
    /// Most steps this job takes per frame.
    pub max_steps: usize,
}

/// Work split into steps that a surface runs within its frame budget; see the module docs.
pub trait FrameJob {
    /// The job's place in the frame, read when the queue runs.
    fn rank(&self) -> FrameRank {
        FrameRank::Background
    }

    /// The job's share of the frame.
    fn share(&self) -> FrameShare;

    /// `true` while the next step must not wait for a later frame, whatever the budget.
    fn is_urgent(&self) -> bool {
        false
    }

    /// The frame has no time for the job, which waits for the next one. Runs inside the scope that
    /// registered the job, again for every frame that puts it off.
    fn put_off(&self) {}

    /// Runs one step inside the scope that registered the job.
    fn step(&self, cx: &mut MountCx<'_>) -> FrameStep;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Idle,
    Ready,
    Waiting,
    /// Waits for [`JobCell::due_us`].
    Delayed,
    Running,
}

struct JobCell {
    scope: ScopeId,
    written_by: WrittenBy,
    place: Cell<Place>,
    rank: Cell<FrameRank>,
    /// Queue order within a rank.
    seq: Cell<u32>,
    /// [`Queue::run`] when the job was parked.
    parked_in: Cell<u32>,
    /// Work-clock time a delayed job is due.
    due_us: Cell<u64>,
    /// Where the job asked to go while it was running.
    requeue: Cell<Place>,
    job: Box<dyn FrameJob>,
}

#[derive(Default)]
struct Queue {
    /// Runs in the next queue run.
    ready: RefCell<Vec<Rc<JobCell>>>,
    /// Runs in the next frame.
    waiting: RefCell<Vec<Rc<JobCell>>>,
    /// Runs once its delay has passed.
    delayed: RefCell<Vec<Rc<JobCell>>>,
    unsorted: Cell<bool>,
    next_seq: Cell<u32>,
    run: Cell<u32>,
    /// A reconcile is in progress and will still run the ready queue.
    reconciling: Cell<bool>,
    frame_start_us: Cell<Option<u64>>,
    spent_us: Cell<u64>,
}

/// A surface's queue of [`FrameJob`]s, provided as context in its root scope.
#[derive(Clone, Default)]
pub(crate) struct FrameJobs(Rc<Queue>);

/// A registered [`FrameJob`]; the job is dropped from the queue with the scope that registered it.
#[derive(Clone)]
pub struct FrameJobHandle {
    cell: Rc<JobCell>,
    jobs: FrameJobs,
}

impl FrameJobHandle {
    /// Queues the job for the reconcile in progress, or the next one. A job already waiting for
    /// the next frame keeps waiting unless it is urgent.
    pub fn request(&self) {
        match self.cell.place.get() {
            Place::Running => self.cell.requeue.set(Place::Ready),
            // Its rank may have changed.
            Place::Ready => self.jobs.0.unsorted.set(true),
            Place::Waiting if !self.cell.job.is_urgent() => {}
            Place::Idle | Place::Waiting | Place::Delayed => {
                self.jobs.unqueue(&self.cell);
                self.jobs.push_ready(Rc::clone(&self.cell));
                self.jobs.wake_host();
            }
        }
    }

    /// Queues the job for the next frame, also when it was due in this one.
    pub fn request_next_frame(&self) {
        if self.cell.place.get() == Place::Running {
            self.cell.requeue.set(Place::Waiting);
            return;
        }
        self.jobs.unqueue(&self.cell);
        self.jobs.park(Rc::clone(&self.cell));
        self.jobs.wake_host();
    }

    /// Queues the job for the first frame after `delay_ms`, replacing an earlier delay. Without a
    /// work clock that is the next frame.
    pub fn request_after(&self, delay_ms: u32) {
        let Some(now) = work_clock_us() else {
            return self.request_next_frame();
        };
        self.cell
            .due_us
            .set(now.saturating_add(u64::from(delay_ms) * 1_000));
        match self.cell.place.get() {
            Place::Delayed => {}
            Place::Running => self.cell.requeue.set(Place::Delayed),
            Place::Idle | Place::Ready | Place::Waiting => {
                self.jobs.unqueue(&self.cell);
                self.jobs.delay(Rc::clone(&self.cell));
                self.jobs.wake_host();
            }
        }
    }

    /// Takes the job out of the queue.
    pub fn cancel(&self) {
        self.cell.requeue.set(Place::Idle);
        self.jobs.unqueue(&self.cell);
    }
}

/// Registers `job` in the current scope. `None` outside a `ReactiveSurface`.
pub fn register_frame_job(job: impl FrameJob + 'static) -> Option<FrameJobHandle> {
    let jobs = try_use_context::<FrameJobs>()?;
    let cell = Rc::new(JobCell {
        scope: current_scope_id(),
        written_by: WrittenBy::now(),
        place: Cell::new(Place::Idle),
        rank: Cell::new(FrameRank::Background),
        seq: Cell::new(0),
        parked_in: Cell::new(0),
        due_us: Cell::new(0),
        requeue: Cell::new(Place::Idle),
        job: Box::new(job),
    });
    let (queue, gone) = (jobs.clone(), Rc::downgrade(&cell));
    on_cleanup(move || {
        if let Some(cell) = gone.upgrade() {
            queue.unqueue(&cell);
        }
    });
    let resumed = Rc::downgrade(&cell);
    on_activate(move || {
        // A suspended job asks for no frame, so the host has to ask again.
        if resumed
            .upgrade()
            .is_some_and(|c| c.place.get() != Place::Idle)
        {
            current_surface_waker().wake();
        }
    });
    Some(FrameJobHandle { cell, jobs })
}

impl FrameJobs {
    fn push_ready(&self, cell: Rc<JobCell>) {
        let seq = self.0.next_seq.get();
        self.0.next_seq.set(seq.wrapping_add(1));
        cell.seq.set(seq);
        cell.place.set(Place::Ready);
        self.0.ready.borrow_mut().push(cell);
        self.0.unsorted.set(true);
    }

    fn park(&self, cell: Rc<JobCell>) {
        cell.place.set(Place::Waiting);
        cell.parked_in.set(self.0.run.get());
        self.0.waiting.borrow_mut().push(cell);
    }

    fn delay(&self, cell: Rc<JobCell>) {
        cell.place.set(Place::Delayed);
        self.0.delayed.borrow_mut().push(cell);
    }

    /// A request outside a reconcile needs the host to start one or to ask for the demand.
    fn wake_host(&self) {
        if !self.0.reconciling.get() {
            current_surface_waker().wake();
        }
    }

    fn unqueue(&self, cell: &Rc<JobCell>) {
        let queue = match cell.place.get() {
            Place::Ready => &self.0.ready,
            Place::Waiting => &self.0.waiting,
            Place::Delayed => &self.0.delayed,
            Place::Idle | Place::Running => return,
        };
        cell.place.set(Place::Idle);
        queue.borrow_mut().retain(|c| !Rc::ptr_eq(c, cell));
    }

    /// Moves the waiting jobs to the ready queue, except those parked under the number `keep`.
    fn wake_waiting(&self, keep: Option<u32>) {
        let mut waiting = self.0.waiting.borrow_mut();
        let mut kept = 0;
        for i in 0..waiting.len() {
            if keep.is_some_and(|run| waiting[i].parked_in.get() == run) {
                waiting.swap(kept, i);
                kept += 1;
            } else {
                self.push_ready(Rc::clone(&waiting[i]));
            }
        }
        waiting.truncate(kept);
    }

    /// Whether [`Self::run`] has work now.
    pub(crate) fn has_ready(&self) -> bool {
        self.0
            .ready
            .borrow()
            .iter()
            .any(|c| is_scope_active(c.scope))
    }

    /// Opens a frame: everything queued may run. `true` when an active job is queued.
    pub(crate) fn tick(&self) -> bool {
        self.wake_waiting(None);
        if !self.0.delayed.borrow().is_empty() {
            let now = work_clock_us().unwrap_or(u64::MAX);
            self.0.delayed.borrow_mut().retain(|cell| {
                let waits = cell.due_us.get() > now;
                if !waits {
                    self.push_ready(Rc::clone(cell));
                }
                waits
            });
        }
        self.has_ready()
    }

    pub(crate) fn demand(&self) -> TickDemand {
        let active =
            |q: &RefCell<Vec<Rc<JobCell>>>| q.borrow().iter().any(|c| is_scope_active(c.scope));
        if active(&self.0.ready) || active(&self.0.waiting) {
            return TickDemand::NextFrame;
        }
        let delayed = self.0.delayed.borrow();
        let Some(due) = delayed
            .iter()
            .filter(|c| is_scope_active(c.scope))
            .map(|c| c.due_us.get())
            .min()
        else {
            return TickDemand::Idle;
        };
        let wait_ms = work_clock_us().map_or(0, |now| due.saturating_sub(now).div_ceil(1_000));
        TickDemand::AfterMs(u32::try_from(wait_ms).unwrap_or(u32::MAX)).normalize()
    }

    fn pop_ready(&self) -> Option<Rc<JobCell>> {
        if self.0.unsorted.replace(false) {
            // `rank` is the job's code: it runs without the queue borrowed.
            let mut i = 0;
            while let Some(cell) = self.nth_ready(i) {
                cell.rank.set(cell.job.rank());
                i += 1;
            }
            // Last first: `pop` takes the lowest rank, oldest job.
            self.0
                .ready
                .borrow_mut()
                .sort_unstable_by_key(|c| core::cmp::Reverse((c.rank.get(), c.seq.get())));
        }
        self.0.ready.borrow_mut().pop()
    }

    fn nth_ready(&self, i: usize) -> Option<Rc<JobCell>> {
        self.0.ready.borrow().get(i).cloned()
    }

    /// Marks the start of a reconcile, which ends with [`Self::run`].
    pub(crate) fn begin(&self) {
        self.0.reconciling.set(true);
    }

    /// Runs queued jobs within the frame's budget. `flush` settles the reactive work of a step.
    pub(crate) fn run(&self, cx: &mut MountCx<'_>, flush: &mut dyn FnMut(&mut MountCx<'_>)) {
        // One number for the reconcile's effects and one for the run itself, so a job parked by
        // this reconcile's effects waits for the next frame.
        let run = self.0.run.get().wrapping_add(1);
        self.0.run.set(run);
        if self.has_ready() {
            self.run_ready(cx, flush, run.wrapping_sub(1));
        }
        self.0.run.set(run.wrapping_add(1));
        self.0.reconciling.set(false);
    }

    fn run_ready(
        &self,
        cx: &mut MountCx<'_>,
        flush: &mut dyn FnMut(&mut MountCx<'_>),
        this_reconcile: u32,
    ) {
        let start_us = work_clock_us();
        let same_frame = match (start_us, self.0.frame_start_us.get()) {
            (Some(now), Some(start)) => now.saturating_sub(start) < FRAME_WINDOW_US,
            _ => false,
        };
        if !same_frame {
            self.0.frame_start_us.set(start_us);
            self.0.spent_us.set(0);
            // Jobs the previous frame had no time for compete with this frame's by rank.
            self.wake_waiting(Some(this_reconcile));
        }
        let elapsed_us = || match (work_clock_us(), start_us) {
            (Some(now), Some(start)) => Some(now.saturating_sub(start)),
            _ => None,
        };
        let mut steps = 0usize;
        let mut put_off = false;
        while let Some(cell) = self.pop_ready() {
            if !is_scope_alive(cell.scope) {
                cell.place.set(Place::Idle);
                continue;
            }
            if !is_scope_active(cell.scope) {
                self.park(cell);
                continue;
            }
            let share = cell.job.share();
            let mut own_steps = 0usize;
            loop {
                let has_time = steps == 0
                    || match elapsed_us() {
                        Some(us) => self.0.spent_us.get() + us < share.budget_us.raw(),
                        None => steps < UNTIMED_STEPS,
                    };
                if !(cell.job.is_urgent() || (has_time && own_steps < share.max_steps.max(1))) {
                    // Parked first, so the job may cancel or reschedule itself.
                    self.park(Rc::clone(&cell));
                    if own_steps == 0 {
                        put_off = true;
                        let hook = || in_scope(cell.scope, || untrack(|| cell.job.put_off()));
                        if let Err(error) = catch_boundary_panic(hook) {
                            in_scope(cell.scope, || throw_error(error));
                        }
                    }
                    break;
                }
                cell.place.set(Place::Running);
                cell.requeue.set(Place::Idle);
                let step = catch_boundary_panic(|| {
                    let _writer = cell.written_by.enter();
                    in_scope(cell.scope, || untrack(|| cell.job.step(cx)))
                });
                steps += 1;
                own_steps += 1;
                if step.as_ref().is_ok_and(|s| *s == FrameStep::More) {
                    flush(cx);
                    if is_scope_active(cell.scope) {
                        continue;
                    }
                    // The step's own effects suspended or disposed the job's scope.
                    if is_scope_alive(cell.scope) {
                        self.park(cell);
                    }
                    break;
                }
                // Idle before the flush: an effect of the step may request the job again.
                cell.place.set(Place::Idle);
                if let Err(error) = step {
                    in_scope(cell.scope, || throw_error(error));
                } else if is_scope_alive(cell.scope) {
                    match cell.requeue.get() {
                        Place::Ready => self.push_ready(Rc::clone(&cell)),
                        Place::Waiting => self.park(Rc::clone(&cell)),
                        Place::Delayed => self.delay(Rc::clone(&cell)),
                        Place::Idle | Place::Running => {}
                    }
                }
                flush(cx);
                break;
            }
        }
        if put_off {
            flush(cx);
        }
        if let Some(us) = elapsed_us() {
            self.0
                .spent_us
                .set(self.0.spent_us.get().saturating_add(us));
        }
    }
}

struct DeferredApply<T, R, U, P, A> {
    applied: RefCell<T>,
    pending: RefCell<Option<T>>,
    rank: R,
    urgent: U,
    put_off: P,
    apply: A,
    share: FrameShare,
}

impl<T, R, U, P, A> DeferredApply<T, R, U, P, A>
where
    T: Clone,
    A: Fn(&T),
{
    fn apply_pending(&self) {
        let Some(next) = self.pending.borrow_mut().take() else {
            return;
        };
        (self.apply)(&next);
        *self.applied.borrow_mut() = next;
    }
}

struct DeferredApplyJob<T, R, U, P, A>(Rc<DeferredApply<T, R, U, P, A>>);

impl<T, R, U, P, A> FrameJob for DeferredApplyJob<T, R, U, P, A>
where
    T: Clone,
    R: Fn() -> FrameRank,
    U: Fn() -> bool,
    P: Fn(),
    A: Fn(&T),
{
    fn rank(&self) -> FrameRank {
        (self.0.rank)()
    }

    fn share(&self) -> FrameShare {
        self.0.share
    }

    fn is_urgent(&self) -> bool {
        (self.0.urgent)()
    }

    fn put_off(&self) {
        (self.0.put_off)();
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        self.0.apply_pending();
        FrameStep::Done
    }
}

/// Follows `source` within the surface's frame budget: when its value changes, `apply` gets the
/// newest one in the same frame if there is time, else in a later frame, and values replaced
/// before that are skipped. What the last applied value shows stays up until then.
///
/// `apply` is not called for the value `source` has now. `rank` orders the work among the
/// surface's [`FrameJob`]s, `urgent` applies it whatever the budget (nothing is shown yet), and
/// `put_off` runs when a frame ends without it.
/// Outside a `ReactiveSurface` every change applies at once.
pub fn create_deferred_effect<T: Clone + PartialEq + 'static>(
    source: impl Fn() -> T + 'static,
    share: FrameShare,
    rank: impl Fn() -> FrameRank + 'static,
    urgent: impl Fn() -> bool + 'static,
    put_off: impl Fn() + 'static,
    apply: impl Fn(&T) + 'static,
) {
    let state = Rc::new(DeferredApply {
        applied: RefCell::new(untrack(&source)),
        pending: RefCell::new(None),
        rank,
        urgent,
        put_off,
        apply,
        share,
    });
    let handle = register_frame_job(DeferredApplyJob(Rc::clone(&state)));
    create_effect(move || {
        let next = source();
        if *state.applied.borrow() == next {
            if state.pending.borrow_mut().take().is_some()
                && let Some(handle) = &handle
            {
                handle.cancel();
            }
            return;
        }
        *state.pending.borrow_mut() = Some(next);
        match &handle {
            Some(handle) => handle.request(),
            None => untrack(|| state.apply_pending()),
        }
    });
}
