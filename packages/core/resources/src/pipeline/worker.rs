//! Generalized bounded off-thread worker pool (`max_queue_cap = 64`), LIFO newest `frame_epoch`
//! priority, oldest-epoch drop on overflow, generation-fenced deduplication, scheduled wakes,
//! coalesced wake sink, deterministic `hold`/`drain`, and clean `Drop` shutdown.
//!
//! A panicking job handler is contained: its `in_flight` ownership and active count are released
//! and the worker keeps serving the queue. Dropping the pool from inside a handler (the handler
//! held the last owner) shuts down without joining the calling worker thread.

use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::thread::{self, JoinHandle};

use nativeview_store::lru::FastBuildHasher;

use crate::external_frame::FrameWakeFn;

use super::clock::ResourceClock;
use super::state::ResourceGeneration;
use super::wake::CoalescedWake;

/// Default maximum pending jobs retained in [`ResourceWorkerPool`].
pub const DEFAULT_MAX_WORKER_QUEUE_CAP: usize = 64;

/// Configuration for [`ResourceWorkerPool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceWorkerConfig {
    /// Thread name prefix (`"<prefix>-0"`, `"<prefix>-1"`, ...).
    pub name_prefix: &'static str,
    /// Maximum queued jobs before the oldest `frame_epoch` job is dropped.
    pub max_queue_cap: usize,
    /// Explicit worker thread count (`None` picks `available_parallelism().clamp(1, 4)`).
    pub worker_count: Option<usize>,
}

impl Default for ResourceWorkerConfig {
    fn default() -> Self {
        Self {
            name_prefix: "nv-res-worker",
            max_queue_cap: DEFAULT_MAX_WORKER_QUEUE_CAP,
            worker_count: None,
        }
    }
}

/// One queued or executing work item inside [`ResourceWorkerPool`].
#[derive(Debug)]
pub struct ResourceWorkerJob<K, J> {
    /// Cache key used for in-flight deduplication.
    pub key: K,
    /// Cache generation at enqueue time, used to fence stale completions after purges.
    pub generation: ResourceGeneration,
    /// Monotonic frame epoch used for LIFO newest-frame scheduling priority.
    pub frame_epoch: u64,
    /// Caller-defined work payload passed to the pool handler.
    pub payload: J,
}

/// Result of calling [`ResourceWorkerPool::enqueue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnqueueOutcome {
    /// Job was newly added to the queue.
    Enqueued,
    /// Key was already queued or running for a same-or-newer generation (priority bumped if queued).
    Deduplicated,
    /// Queue was full and the incoming job had an older `frame_epoch` than every queued item: it
    /// was not queued. A queued job's completion fires the wake sink, so the caller re-requests
    /// it on the next frame.
    DroppedAsOldest,
    /// Pool has already been shut down.
    Closed,
}

impl EnqueueOutcome {
    /// `true` iff the job will run (newly queued, or already queued/running).
    #[inline]
    pub const fn is_accepted(self) -> bool {
        matches!(self, Self::Enqueued | Self::Deduplicated)
    }
}

type JobHandler<K, J> = Arc<dyn Fn(ResourceWorkerJob<K, J>) -> bool + Send + Sync>;

struct PoolState<K, J, S> {
    queue: Vec<ResourceWorkerJob<K, J>>,
    in_flight: HashMap<K, ResourceGeneration, S>,
    max_queue_cap: usize,
    active_jobs: usize,
    spawned: bool,
    closed: bool,
    held: bool,
    wake_at_ms: Option<u64>,
}

impl<K, J, S> PoolState<K, J, S>
where
    K: Eq + Hash + Clone,
    S: BuildHasher,
{
    fn new(max_queue_cap: usize, hasher: S) -> Self {
        Self {
            queue: Vec::new(),
            in_flight: HashMap::with_hasher(hasher),
            max_queue_cap: max_queue_cap.max(1),
            active_jobs: 0,
            spawned: false,
            closed: false,
            held: false,
            wake_at_ms: None,
        }
    }

    fn admit(&mut self, job: ResourceWorkerJob<K, J>) -> EnqueueOutcome {
        if self
            .in_flight
            .get(&job.key)
            .is_some_and(|&owner| owner >= job.generation)
        {
            if let Some(existing) = self
                .queue
                .iter_mut()
                .find(|j| j.key == job.key && j.generation >= job.generation)
            {
                existing.frame_epoch = existing.frame_epoch.max(job.frame_epoch);
            }
            return EnqueueOutcome::Deduplicated;
        }
        if self.queue.len() >= self.max_queue_cap
            && let Some((oldest_idx, oldest_epoch)) = self
                .queue
                .iter()
                .enumerate()
                .map(|(idx, j)| (idx, j.frame_epoch))
                .min_by_key(|&(_, epoch)| epoch)
        {
            if job.frame_epoch < oldest_epoch {
                return EnqueueOutcome::DroppedAsOldest;
            }
            let dropped = self.queue.swap_remove(oldest_idx);
            self.release(&dropped.key, dropped.generation);
        }
        self.in_flight.insert(job.key.clone(), job.generation);
        self.queue.push(job);
        EnqueueOutcome::Enqueued
    }

    fn take_newest(&mut self) -> Option<ResourceWorkerJob<K, J>> {
        let best_idx = self
            .queue
            .iter()
            .enumerate()
            .max_by_key(|(idx, j)| (j.frame_epoch, *idx))
            .map(|(idx, _)| idx)?;
        self.active_jobs += 1;
        Some(self.queue.swap_remove(best_idx))
    }

    fn drop_queued_before(&mut self, min_gen: ResourceGeneration) {
        let mut idx = 0;
        while idx < self.queue.len() {
            if self.queue[idx].generation < min_gen {
                let job = self.queue.swap_remove(idx);
                self.release(&job.key, job.generation);
            } else {
                idx += 1;
            }
        }
    }

    #[inline]
    fn release(&mut self, key: &K, generation: ResourceGeneration) {
        if self.in_flight.get(key) == Some(&generation) {
            self.in_flight.remove(key);
        }
    }
}

enum Work<K, J> {
    Job(ResourceWorkerJob<K, J>),
    Wake,
}

struct PoolInner<K, J, S> {
    config: ResourceWorkerConfig,
    state: Mutex<PoolState<K, J, S>>,
    work_cv: Condvar,
    drain_cv: Condvar,
    handles: Mutex<Vec<JoinHandle<()>>>,
    wake: CoalescedWake,
    clock: RwLock<ResourceClock>,
    handler: JobHandler<K, J>,
}

impl<K, J, S> PoolInner<K, J, S>
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
    S: BuildHasher + Send + 'static,
{
    fn lock(&self) -> MutexGuard<'_, PoolState<K, J, S>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn clock(&self) -> ResourceClock {
        self.clock.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[inline]
    fn now_ms(&self) -> u64 {
        self.clock.read().unwrap_or_else(|e| e.into_inner()).now_ms()
    }

    /// Spawns the workers once. Holding `handles` while checking `closed` orders this against
    /// [`Self::shutdown`], so every spawned thread is joined. If no thread could be spawned the
    /// pool stays unspawned and the next enqueue retries.
    fn spawn_workers(self: &Arc<Self>) {
        let worker_count = self
            .config
            .worker_count
            .unwrap_or_else(|| {
                thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(2)
                    .clamp(1, 4)
            })
            .clamp(1, 4);
        let mut handles = self.handles.lock().unwrap_or_else(|e| e.into_inner());
        if !handles.is_empty() || self.lock().closed {
            return;
        }
        let prefix = self.config.name_prefix;
        for idx in 0..worker_count {
            let worker_inner = Arc::clone(self);
            if let Ok(handle) = thread::Builder::new()
                .name(format!("{prefix}-{idx}"))
                .spawn(move || worker_loop(worker_inner))
            {
                handles.push(handle);
            }
        }
        if handles.is_empty() {
            self.lock().spawned = false;
        }
    }

    fn next_work(&self) -> Option<Work<K, J>> {
        let mut g = self.lock();
        loop {
            if g.closed {
                return None;
            }
            if !g.held
                && let Some(job) = g.take_newest()
            {
                return Some(Work::Job(job));
            }
            let Some(at_ms) = g.wake_at_ms else {
                g = self.work_cv.wait(g).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let clock = self.clock();
            if clock.now_ms() >= at_ms {
                g.wake_at_ms = None;
                g.active_jobs += 1;
                return Some(Work::Wake);
            }
            g = match clock.real_time_until_ms(at_ms) {
                Some(timeout) => {
                    self.work_cv
                        .wait_timeout(g, timeout)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
                None => self.work_cv.wait(g).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }

    fn finish_active(&self) {
        let mut g = self.lock();
        g.active_jobs = g.active_jobs.saturating_sub(1);
        if g.active_jobs == 0 {
            self.drain_cv.notify_all();
        }
    }

    fn shutdown(&self) {
        self.wake.set(None);
        {
            let mut g = self.lock();
            g.closed = true;
            g.queue.clear();
            g.in_flight.clear();
            g.wake_at_ms = None;
            self.work_cv.notify_all();
            self.drain_cv.notify_all();
        }
        let workers = {
            let mut h = self.handles.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *h)
        };
        let current = thread::current().id();
        for handle in workers {
            if handle.thread().id() != current {
                let _ = handle.join();
            }
        }
    }
}

fn worker_loop<K, J, S>(inner: Arc<PoolInner<K, J, S>>)
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
    S: BuildHasher + Send + 'static,
{
    while let Some(work) = inner.next_work() {
        let job = match work {
            Work::Job(job) => job,
            Work::Wake => {
                inner.wake.notify();
                inner.finish_active();
                continue;
            }
        };

        let key = job.key.clone();
        let generation = job.generation;
        // A panicking handler counts as "no wake": the key is released below so the next frame can
        // re-request it, and this worker keeps serving the queue.
        let should_wake = catch_unwind(AssertUnwindSafe(|| (inner.handler)(job))).unwrap_or(false);

        // Release in-flight ownership strictly BEFORE firing wake so a repaint triggered by the
        // wake can immediately re-enqueue instead of coalescing against a completed job.
        inner.lock().release(&key, generation);
        if should_wake {
            inner.wake.notify();
        }
        inner.finish_active();
    }
}

/// Bounded, lazily spawned off-thread worker pool for async resource decoding/fetching.
///
/// Shuts down and joins all worker threads cleanly on [`Drop`].
pub struct ResourceWorkerPool<K, J, S = FastBuildHasher>
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
    S: BuildHasher + Send + 'static,
{
    inner: Arc<PoolInner<K, J, S>>,
}

impl<K, J, S> fmt::Debug for ResourceWorkerPool<K, J, S>
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
    S: BuildHasher + Send + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceWorkerPool")
            .field("name_prefix", &self.inner.config.name_prefix)
            .field("wake", &self.inner.wake)
            .finish()
    }
}

impl<K, J, S> Drop for ResourceWorkerPool<K, J, S>
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
    S: BuildHasher + Send + 'static,
{
    fn drop(&mut self) {
        self.inner.shutdown();
    }
}

impl<K, J> ResourceWorkerPool<K, J, FastBuildHasher>
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
{
    /// Creates a new lazily spawned [`ResourceWorkerPool`] using [`FastBuildHasher`].
    pub fn new(
        config: ResourceWorkerConfig,
        handler: impl Fn(ResourceWorkerJob<K, J>) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::with_hasher(config, FastBuildHasher, ResourceClock::default_clock(), handler)
    }
}

impl<K, J, S> ResourceWorkerPool<K, J, S>
where
    K: Eq + Hash + Clone + Send + 'static,
    J: Send + 'static,
    S: BuildHasher + Send + 'static,
{
    /// Creates a new lazily spawned [`ResourceWorkerPool`] with an explicit hasher and clock.
    pub fn with_hasher(
        config: ResourceWorkerConfig,
        hasher: S,
        clock: ResourceClock,
        handler: impl Fn(ResourceWorkerJob<K, J>) -> bool + Send + Sync + 'static,
    ) -> Self {
        let state = Mutex::new(PoolState::new(config.max_queue_cap, hasher));
        let inner = Arc::new(PoolInner {
            config,
            state,
            work_cv: Condvar::new(),
            drain_cv: Condvar::new(),
            handles: Mutex::new(Vec::new()),
            wake: CoalescedWake::default(),
            clock: RwLock::new(clock),
            handler: Arc::new(handler),
        });
        Self { inner }
    }

    /// Returns the current timestamp in milliseconds from the pool's [`ResourceClock`].
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.inner.now_ms()
    }

    /// Replaces the pool's [`ResourceClock`] and notifies waiting workers.
    pub fn set_clock(&self, clock: ResourceClock) {
        *self.inner.clock.write().unwrap_or_else(|e| e.into_inner()) = clock;
        self.notify_time_advanced();
    }

    /// Wakes workers and `drain()` after a manual [`ResourceClock`] has been advanced.
    pub fn notify_time_advanced(&self) {
        let _g = self.inner.lock();
        self.inner.work_cv.notify_all();
        self.inner.drain_cv.notify_all();
    }

    /// Schedules one coalesced wake at `deadline_ms` (earliest deadline wins). No-op without a
    /// wake sink.
    pub fn schedule_wake_at(&self, deadline_ms: u64) {
        if !self.has_wake_sink() {
            return;
        }
        let needs_spawn = {
            let mut g = self.inner.lock();
            if g.closed || g.wake_at_ms.is_some_and(|t| t <= deadline_ms) {
                return;
            }
            g.wake_at_ms = Some(deadline_ms);
            self.inner.work_cv.notify_all();
            !std::mem::replace(&mut g.spawned, true)
        };
        if needs_spawn {
            self.inner.spawn_workers();
        }
    }

    /// Returns `true` if a wake callback sink is currently installed.
    #[inline]
    pub fn has_wake_sink(&self) -> bool {
        self.inner.wake.has_sink()
    }

    /// Installs or clears the coalesced wake callback sink.
    pub fn set_wake_sink(&self, sink: Option<FrameWakeFn>) {
        self.inner.wake.set(sink);
    }

    /// Clears the pending wake flag after the host has consumed a frame wake.
    #[inline]
    pub fn clear_wake_pending(&self) {
        self.inner.wake.clear_pending();
    }

    /// Fires the registered wake sink strictly outside all locks, coalescing concurrent triggers.
    pub fn notify_wake_coalesced(&self) {
        self.inner.wake.notify();
    }

    /// Enqueues `job` (deduplicated by `(key, generation)`), lazily spawning workers on first use.
    pub fn enqueue(&self, job: ResourceWorkerJob<K, J>) -> EnqueueOutcome {
        let (outcome, needs_spawn) = {
            let mut g = self.inner.lock();
            if g.closed {
                return EnqueueOutcome::Closed;
            }
            let outcome = g.admit(job);
            if outcome != EnqueueOutcome::Enqueued {
                return outcome;
            }
            let spawn_now = !g.spawned;
            if spawn_now {
                g.spawned = true;
            }
            self.inner.work_cv.notify_one();
            (outcome, spawn_now)
        };
        if needs_spawn {
            self.inner.spawn_workers();
        }
        outcome
    }

    /// Discards not-yet-started queued jobs older than `min_gen` and releases their `in_flight`
    /// ownership.
    pub fn clear_older_than(&self, min_gen: ResourceGeneration) {
        let mut g = self.inner.lock();
        g.drop_queued_before(min_gen);
        if g.queue.is_empty() && g.active_jobs == 0 {
            self.inner.drain_cv.notify_all();
        }
    }

    /// Holds (`true`) or releases (`false`) worker execution for deterministic testing.
    pub fn hold(&self, held: bool) {
        let mut g = self.inner.lock();
        g.held = held;
        self.inner.work_cv.notify_all();
        self.inner.drain_cv.notify_all();
    }

    /// Blocks until every queued/active job and every due scheduled wake has completed.
    /// Panics if called while workers are held with non-empty queue.
    pub fn drain(&self) {
        let mut g = self.inner.lock();
        loop {
            assert!(
                !(g.held && !g.queue.is_empty()),
                "drain() with held workers and queued jobs would never return"
            );
            let wake_due = g.wake_at_ms.is_some_and(|at| self.inner.now_ms() >= at);
            if g.closed || (g.queue.is_empty() && g.active_jobs == 0 && !wake_due) {
                return;
            }
            if !g.spawned {
                // Pending work but no workers (every spawn failed): retry once; without workers
                // nothing can finish it, so return instead of waiting forever.
                g.spawned = true;
                drop(g);
                self.inner.spawn_workers();
                g = self.inner.lock();
                if !g.spawned {
                    return;
                }
                continue;
            }
            g = self.inner.drain_cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The pending scheduled wake time (ms), if any (diagnostic).
    pub fn scheduled_wake_at_ms(&self) -> Option<u64> {
        self.inner.lock().wake_at_ms
    }

    /// Returns the number of keys currently tracked as queued or executing.
    pub fn in_flight_count(&self) -> usize {
        self.inner.lock().in_flight.len()
    }

    /// Returns the number of jobs currently executing on worker threads.
    pub fn active_count(&self) -> usize {
        self.inner.lock().active_jobs
    }

    /// Returns the number of jobs waiting in the pending queue.
    pub fn queued_count(&self) -> usize {
        self.inner.lock().queue.len()
    }

    /// Stops all worker threads cleanly: clears wake sink, marks closed, wakes workers, and joins.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}
