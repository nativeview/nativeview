//! Lazy bounded off-thread image decode worker pool (`MAX_QUEUE_CAP = 64`), LIFO newest-frame
//! scheduling, generation-fenced completion, lock-free coalesced wake sink, and clean shutdown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nativeview_media_fit::ImageFit;

use super::cache_state::ImageCacheCore;
use super::clock::{ImageCacheClock, MonotonicClock};
use super::data_uri::{decode_bytes_with_fit, decode_image_uri_with_fit};
use super::{DecodeGeneration, ImageKeyHash};
use nativeview_store::lru::IdentityU64BuildHasher;

/// Maximum pending off-thread decode requests; when full, the oldest `frame_epoch` request
/// (queued or incoming) is dropped, so scrolling back immediately re-enqueues it.
pub(crate) const MAX_DECODE_QUEUE_CAP: usize = crate::policy::MAX_PENDING_DECODE_JOBS;

pub(crate) type WakeSink = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct DecodeJob {
    pub(crate) src: Arc<str>,
    pub(crate) src_hash: u64,
    pub(crate) inflight_key: ImageKeyHash,
    pub(crate) inline_bytes: Option<Arc<[u8]>>,
    pub(crate) dst_w_px: f32,
    pub(crate) dst_h_px: f32,
    pub(crate) fit: ImageFit,
    pub(crate) explicit_bucket: Option<u16>,
    pub(crate) frame_epoch: u64,
    pub(crate) generation: DecodeGeneration,
}

struct PoolState {
    queue: Vec<DecodeJob>,
    /// Newest [`DecodeGeneration`] queued or decoding per key. A request is deduplicated only
    /// against same-or-newer generations, and a finishing/dropped job releases the key only if it
    /// still owns it, so a stale pre-`Critical` worker can never swallow a post-trim request.
    in_flight: HashMap<ImageKeyHash, DecodeGeneration, IdentityU64BuildHasher>,
    active_jobs: usize,
    spawned: bool,
    closed: bool,
    /// Workers start no queued job while set ([`ImageDecoderPool::hold`]).
    held: bool,
    /// Clock time of the earliest scheduled wake ([`ImageDecoderPool::schedule_wake_at`]).
    wake_at: Option<Duration>,
}

/// What an idle worker picked up.
enum Work {
    Decode(DecodeJob),
    /// A scheduled wake came due.
    Wake,
}

pub(crate) struct ImageDecoderPool {
    state: Mutex<PoolState>,
    work_cv: Condvar,
    drain_cv: Condvar,
    handles: Mutex<Vec<JoinHandle<()>>>,
    wake_sink: Mutex<Option<WakeSink>>,
    wake_pending: AtomicBool,
    has_wake_sink: AtomicBool,
    clock: RwLock<Arc<dyn ImageCacheClock>>,
}

impl std::fmt::Debug for ImageDecoderPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageDecoderPool")
            .field("has_wake_sink", &self.has_wake_sink.load(Ordering::Relaxed))
            .field("wake_pending", &self.wake_pending.load(Ordering::Relaxed))
            .finish()
    }
}

impl ImageDecoderPool {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(PoolState::new()),
            work_cv: Condvar::new(),
            drain_cv: Condvar::new(),
            handles: Mutex::new(Vec::new()),
            wake_sink: Mutex::new(None),
            wake_pending: AtomicBool::new(false),
            has_wake_sink: AtomicBool::new(false),
            clock: RwLock::new(Arc::new(MonotonicClock::default())),
        }
    }

    fn lock(&self) -> MutexGuard<'_, PoolState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn clock(&self) -> Arc<dyn ImageCacheClock> {
        Arc::clone(&self.clock.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// Current time of the cache's clock (failure backoff and scheduled wakes).
    #[inline]
    pub(crate) fn now(&self) -> Duration {
        self.clock.read().unwrap_or_else(|e| e.into_inner()).now()
    }

    /// Installs `clock`; a manual clock's advances re-evaluate scheduled wakes and `drain()`.
    pub(crate) fn set_clock(&self, core: &Arc<ImageCacheCore>, clock: Arc<dyn ImageCacheClock>) {
        let weak = Arc::downgrade(core);
        clock.on_advance(Arc::new(move || {
            if let Some(core) = weak.upgrade() {
                core.pool.time_moved();
            }
        }));
        *self.clock.write().unwrap_or_else(|e| e.into_inner()) = clock;
        self.time_moved();
    }

    fn time_moved(&self) {
        let _g = self.lock();
        self.work_cv.notify_all();
        self.drain_cv.notify_all();
    }

    /// Schedules one coalesced wake at clock time `at` (the earliest scheduled one wins; the
    /// repaint it causes reschedules any later one), so a failed image repaints, and is retried,
    /// once its backoff ends. A no-op without a wake sink: nothing could repaint.
    pub(crate) fn schedule_wake_at(&self, core: &Arc<ImageCacheCore>, at: Duration) {
        if !self.has_wake_sink() {
            return;
        }
        let needs_spawn = {
            let mut g = self.lock();
            if g.closed || g.wake_at.is_some_and(|t| t <= at) {
                return;
            }
            g.wake_at = Some(at);
            self.work_cv.notify_all();
            !std::mem::replace(&mut g.spawned, true)
        };
        if needs_spawn {
            self.spawn_workers(core);
        }
    }

    #[inline]
    pub(crate) fn has_wake_sink(&self) -> bool {
        self.has_wake_sink.load(Ordering::Acquire)
    }

    pub(crate) fn set_wake_sink(&self, sink: Option<WakeSink>) {
        self.has_wake_sink.store(sink.is_some(), Ordering::Release);
        self.wake_pending.store(false, Ordering::Release);
        let mut g = self.wake_sink.lock().unwrap_or_else(|e| e.into_inner());
        *g = sink;
    }

    #[inline]
    pub(crate) fn clear_wake_pending(&self) {
        self.wake_pending.store(false, Ordering::Release);
    }

    /// Invokes the registered wake sink strictly outside all locks, coalescing concurrent
    /// completions into a single OS wakeup until the host calls [`Self::clear_wake_pending`].
    pub(crate) fn notify_wake_coalesced(&self) {
        if !self.has_wake_sink.load(Ordering::Acquire) {
            return;
        }
        if self.wake_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let sink = {
            let g = self.wake_sink.lock().unwrap_or_else(|e| e.into_inner());
            g.clone()
        };
        if let Some(wake) = sink {
            wake();
        } else {
            self.wake_pending.store(false, Ordering::Release);
        }
    }

    /// Enqueues `job` (deduplicated by `(inflight_key, generation)`), lazily spawning `1..=4`
    /// worker threads on first async decode. Never holds `pool` lock across thread spawn or cache
    /// insertion.
    pub(crate) fn enqueue(&self, core: &Arc<ImageCacheCore>, job: DecodeJob) -> bool {
        let needs_spawn = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.closed {
                return false;
            }
            if !g.admit(job) {
                return true;
            }
            let spawn_now = !g.spawned;
            if spawn_now {
                g.spawned = true;
            }
            self.work_cv.notify_one();
            spawn_now
        };

        if needs_spawn {
            self.spawn_workers(core);
        }
        true
    }

    fn spawn_workers(&self, core: &Arc<ImageCacheCore>) {
        let worker_count = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 4);
        let mut handles = self.handles.lock().unwrap_or_else(|e| e.into_inner());
        if !handles.is_empty() {
            return;
        }
        for idx in 0..worker_count {
            let worker_core = Arc::clone(core);
            if let Ok(handle) = thread::Builder::new()
                .name(format!("nv-img-decode-{idx}"))
                .spawn(move || worker_loop(worker_core))
            {
                handles.push(handle);
            }
        }
    }

    /// Discards not-yet-started queued jobs older than `min_gen` (releasing their `in_flight`
    /// ownership). Jobs already enqueued for `min_gen` survive, and already-running workers are
    /// fenced by `DecodeGeneration` on completion.
    pub(crate) fn clear_queued(&self, min_gen: DecodeGeneration) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.drop_queued_before(min_gen);
        if g.queue.is_empty() && g.active_jobs == 0 {
            self.drain_cv.notify_all();
        }
    }

    pub(crate) fn in_flight_count(&self) -> usize {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.in_flight.len()
    }

    /// Active decodes plus wakes being delivered (diagnostic).
    pub(crate) fn active_count(&self) -> usize {
        self.lock().active_jobs
    }

    /// Blocks until every queued and active job has finished and delivered its wake, and every
    /// scheduled wake that is due has been delivered (workers signal `drain_cv` only after the
    /// wake sink returned). Panics at once while workers are held with queued jobs: those could
    /// never start (the one rule every host's drain follows).
    pub(crate) fn drain(&self) {
        let mut g = self.lock();
        loop {
            assert!(
                !(g.held && !g.queue.is_empty()),
                "drain() with held workers and queued jobs would never return"
            );
            let wake_due = g.wake_at.is_some_and(|at| self.now() >= at);
            if g.closed || (g.queue.is_empty() && g.active_jobs == 0 && !wake_due) {
                return;
            }
            g = self.drain_cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub(crate) fn hold(&self, held: bool) {
        let mut g = self.lock();
        g.held = held;
        self.work_cv.notify_all();
        self.drain_cv.notify_all();
    }

    /// Ends one active job or wake delivery, signalling `drain()` once nothing is active.
    fn finish_active(&self) {
        let mut g = self.lock();
        g.active_jobs = g.active_jobs.saturating_sub(1);
        if g.active_jobs == 0 {
            self.drain_cv.notify_all();
        }
    }

    /// Blocks until there is work: a queued job (unless held) or a scheduled wake that is due.
    /// Waits with a timeout toward the next wake on real clocks; manual clocks notify on advance.
    fn next_work(&self) -> Option<Work> {
        let mut g = self.lock();
        loop {
            if g.closed {
                return None;
            }
            if !g.held
                && let Some(job) = g.take_newest()
            {
                return Some(Work::Decode(job));
            }
            let Some(at) = g.wake_at else {
                g = self.work_cv.wait(g).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let clock = self.clock();
            if clock.now() >= at {
                g.wake_at = None;
                g.active_jobs += 1;
                return Some(Work::Wake);
            }
            g = match clock.real_time_until(at) {
                Some(timeout) => self.work_cv.wait_timeout(g, timeout).unwrap_or_else(|e| e.into_inner()).0,
                None => self.work_cv.wait(g).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }

    /// Stops all worker threads cleanly: clears `wake_sink`, marks closed, wakes workers, and joins.
    pub(crate) fn shutdown(&self) {
        self.set_wake_sink(None);
        {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            g.closed = true;
            g.queue.clear();
            g.in_flight.clear();
            self.work_cv.notify_all();
            self.drain_cv.notify_all();
        }
        let workers = {
            let mut h = self.handles.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *h)
        };
        for handle in workers {
            let _ = handle.join();
        }
    }
}

impl PoolState {
    fn new() -> Self {
        Self {
            queue: Vec::new(),
            in_flight: HashMap::with_hasher(IdentityU64BuildHasher),
            active_jobs: 0,
            spawned: false,
            closed: false,
            held: false,
            wake_at: None,
        }
    }

    /// Queues `job` unless the same key is already queued or decoding for this (or a newer)
    /// generation, in which case only its `frame_epoch` priority is bumped. Returns `true` when
    /// queued. A full queue drops whichever of its oldest-`frame_epoch` job and `job` is staler.
    fn admit(&mut self, job: DecodeJob) -> bool {
        if self
            .in_flight
            .get(&job.inflight_key)
            .is_some_and(|&owner| owner >= job.generation)
        {
            if let Some(existing) = self
                .queue
                .iter_mut()
                .find(|j| j.inflight_key == job.inflight_key && j.generation >= job.generation)
            {
                existing.frame_epoch = existing.frame_epoch.max(job.frame_epoch);
            }
            return false;
        }
        if self.queue.len() >= MAX_DECODE_QUEUE_CAP
            && let Some((oldest_idx, oldest_epoch)) = self
                .queue
                .iter()
                .enumerate()
                .map(|(idx, j)| (idx, j.frame_epoch))
                .min_by_key(|&(_, epoch)| epoch)
        {
            if job.frame_epoch < oldest_epoch {
                return false; // the incoming request is the stalest one
            }
            let dropped = self.queue.swap_remove(oldest_idx);
            self.release(&dropped);
        }
        self.in_flight.insert(job.inflight_key, job.generation);
        self.queue.push(job);
        true
    }

    /// Pops the highest-`frame_epoch` (LIFO / newest visible frame) job and marks it active.
    fn take_newest(&mut self) -> Option<DecodeJob> {
        let best_idx = self
            .queue
            .iter()
            .enumerate()
            .max_by_key(|(idx, j)| (j.frame_epoch, *idx))
            .map(|(idx, _)| idx)?;
        self.active_jobs += 1;
        Some(self.queue.swap_remove(best_idx))
    }

    fn drop_queued_before(&mut self, min_gen: DecodeGeneration) {
        let mut idx = 0;
        while idx < self.queue.len() {
            if self.queue[idx].generation < min_gen {
                let job = self.queue.swap_remove(idx);
                self.release(&job);
            } else {
                idx += 1;
            }
        }
    }

    /// Releases `job`'s `in_flight` ownership unless a newer generation already re-claimed the key.
    #[inline]
    fn release(&mut self, job: &DecodeJob) {
        if self.in_flight.get(&job.inflight_key) == Some(&job.generation) {
            self.in_flight.remove(&job.inflight_key);
        }
    }
}

fn worker_loop(core: Arc<ImageCacheCore>) {
    while let Some(work) = core.pool.next_work() {
        let job = match work {
            Work::Decode(job) => job,
            Work::Wake => {
                core.pool.notify_wake_coalesced();
                core.pool.finish_active();
                continue;
            }
        };

        // Run all file I/O, header peeks, and streaming decode strictly OUTSIDE any mutex.
        let explicit = job.explicit_bucket.map(u32::from);
        let decoded = if let Some(ref bytes) = job.inline_bytes {
            decode_bytes_with_fit(bytes, job.dst_w_px, job.dst_h_px, job.fit, explicit)
        } else {
            decode_image_uri_with_fit(&job.src, job.dst_w_px, job.dst_h_px, job.fit, explicit)
        };

        if decoded.is_ok() {
            core.record_decode();
        }
        let repaint = core.complete_async_decode(
            Arc::clone(&job.src),
            job.src_hash,
            job.inflight_key,
            job.generation,
            decoded.map(|(img, bucket)| (Arc::new(img), bucket)).map_err(drop),
        );

        // Release the key first, so the repaint the wake causes re-requests instead of joining
        // this finished job (which would leave it `Pending` with no further wake). Then wake,
        // strictly OUTSIDE all locks (a re-entrant `trim_memory()` cannot deadlock), and only
        // then leave `active_jobs`: `drain()` returning means every completion was delivered.
        core.pool.lock().release(&job);
        if repaint {
            core.pool.notify_wake_coalesced();
        }
        core.pool.finish_active();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(key: u64, generation: u64, frame_epoch: u64) -> DecodeJob {
        DecodeJob {
            src: Arc::from("file:///x.png"),
            src_hash: key,
            inflight_key: ImageKeyHash(key),
            inline_bytes: None,
            dst_w_px: 64.0,
            dst_h_px: 64.0,
            fit: ImageFit::Contain,
            explicit_bucket: None,
            frame_epoch,
            generation: DecodeGeneration(generation),
        }
    }

    #[test]
    fn stale_running_worker_never_swallows_post_trim_request() {
        let mut s = PoolState::new();
        assert!(s.admit(job(7, 1, 1)));
        let running_g1 = s.take_newest().expect("g1 job starts decoding");
        // Same-generation repeat while decoding is deduplicated.
        assert!(!s.admit(job(7, 1, 2)));
        // `trim_memory(Critical)` bumps to g2; the g2 request must queue despite the g1 worker.
        s.drop_queued_before(DecodeGeneration(2));
        assert!(s.admit(job(7, 2, 3)), "post-trim request must not be deduplicated");
        // The stale g1 worker finishing must not release g2's ownership.
        s.release(&running_g1);
        assert_eq!(s.in_flight.get(&ImageKeyHash(7)), Some(&DecodeGeneration(2)));
        assert!(!s.admit(job(7, 2, 4)), "g2 still owns the key");
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].frame_epoch, 4, "dedup bumps queued priority");
        // A late stale g1 request is dropped instead of shadowing g2.
        assert!(!s.admit(job(7, 1, 5)));
    }

    #[test]
    fn clear_queued_keeps_jobs_enqueued_for_the_new_generation() {
        let mut s = PoolState::new();
        assert!(s.admit(job(1, 1, 1)));
        assert!(s.admit(job(2, 2, 1)));
        s.drop_queued_before(DecodeGeneration(2));
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].inflight_key, ImageKeyHash(2));
        assert!(!s.in_flight.contains_key(&ImageKeyHash(1)));
        assert!(s.in_flight.contains_key(&ImageKeyHash(2)));
    }

    #[test]
    fn full_queue_drops_oldest_epoch_and_releases_its_key() {
        let mut s = PoolState::new();
        for k in 0..MAX_DECODE_QUEUE_CAP as u64 {
            assert!(s.admit(job(k + 100, 1, k + 10)));
        }
        // An incoming request staler than everything queued is the one dropped.
        assert!(!s.admit(job(2, 1, 0)));
        assert!(!s.in_flight.contains_key(&ImageKeyHash(2)), "rejected job never owns its key");
        assert_eq!(s.queue.len(), MAX_DECODE_QUEUE_CAP);
        assert!(s.admit(job(1, 1, 1_000)));
        assert_eq!(s.queue.len(), MAX_DECODE_QUEUE_CAP);
        assert!(!s.in_flight.contains_key(&ImageKeyHash(100)), "oldest epoch evicted");
        assert_eq!(s.take_newest().map(|j| j.inflight_key), Some(ImageKeyHash(1)));
    }
}
