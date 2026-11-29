//! Lazy bounded off-thread image decode worker pool (`MAX_QUEUE_CAP = 64`), LIFO newest-frame
//! scheduling, generation-fenced completion, lock-free coalesced wake sink, and clean shutdown.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use nve_tables::tables::ImageFit;

use super::cache_state::ImageCacheCore;
use super::data_uri::{decode_bytes_with_fit, decode_image_uri_with_fit};
use super::{DecodeGeneration, ImageKeyHash};
use crate::slab_lru::IdentityU64BuildHasher;

/// Maximum pending off-thread decode requests; when full, the oldest `frame_epoch` entry is
/// dropped and evicted from `in_flight` so scrolling back immediately re-enqueues it.
pub(crate) const MAX_DECODE_QUEUE_CAP: usize = 64;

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
    in_flight: HashSet<ImageKeyHash, IdentityU64BuildHasher>,
    active_jobs: usize,
    spawned: bool,
    closed: bool,
}

pub(crate) struct ImageDecoderPool {
    state: Mutex<PoolState>,
    work_cv: Condvar,
    drain_cv: Condvar,
    handles: Mutex<Vec<JoinHandle<()>>>,
    wake_sink: Mutex<Option<WakeSink>>,
    wake_pending: AtomicBool,
    has_wake_sink: AtomicBool,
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
        let state = Mutex::new(PoolState {
            queue: Vec::new(),
            in_flight: HashSet::with_hasher(IdentityU64BuildHasher),
            active_jobs: 0,
            spawned: false,
            closed: false,
        });
        drop(state.lock());
        Self {
            state,
            work_cv: Condvar::new(),
            drain_cv: Condvar::new(),
            handles: Mutex::new(Vec::new()),
            wake_sink: Mutex::new(None),
            wake_pending: AtomicBool::new(false),
            has_wake_sink: AtomicBool::new(false),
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

    /// Enqueues `job` (deduplicated by `inflight_key`), lazily spawning `1..=4` worker threads on
    /// first async decode. Never holds `pool` lock across thread spawn or cache insertion.
    pub(crate) fn enqueue(&self, core: &Arc<ImageCacheCore>, job: DecodeJob) -> bool {
        let needs_spawn = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if g.closed {
                return false;
            }
            if !g.in_flight.insert(job.inflight_key) {
                // Already queued or actively decoding; bump frame_epoch if still in queue so it
                // stays prioritized under fast scroll.
                if let Some(existing) = g
                    .queue
                    .iter_mut()
                    .find(|j| j.inflight_key == job.inflight_key)
                {
                    existing.frame_epoch = existing.frame_epoch.max(job.frame_epoch);
                }
                return true;
            }
            if g.queue.len() >= MAX_DECODE_QUEUE_CAP
                && let Some((oldest_idx, _)) = g
                    .queue
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, j)| j.frame_epoch)
            {
                let dropped = g.queue.swap_remove(oldest_idx);
                g.in_flight.remove(&dropped.inflight_key);
            }
            g.queue.push(job);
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
                .name(format!("nve-img-decode-{idx}"))
                .spawn(move || worker_loop(worker_core))
            {
                handles.push(handle);
            }
        }
    }

    /// Discards all not-yet-started queued jobs (removing them from `in_flight`). Already-running
    /// workers are fenced by `DecodeGeneration` on completion.
    pub(crate) fn clear_queued(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let state = &mut *g;
        for job in state.queue.drain(..) {
            state.in_flight.remove(&job.inflight_key);
        }
        if state.queue.is_empty() && state.active_jobs == 0 {
            self.drain_cv.notify_all();
        }
    }

    pub(crate) fn in_flight_count(&self) -> usize {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.in_flight.len()
    }

    /// Blocks until both queued and actively decoding jobs have finished (deterministic test hook).
    pub(crate) fn drain(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !g.queue.is_empty() || g.active_jobs > 0 {
            g = self.drain_cv.wait(g).unwrap_or_else(|e| e.into_inner());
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

fn worker_loop(core: Arc<ImageCacheCore>) {
    loop {
        let job = {
            let mut g = core.pool.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if g.closed {
                    return;
                }
                if !g.queue.is_empty() {
                    // Highest `frame_epoch` (LIFO / newest visible frame) wins under scroll churn.
                    let best_idx = g
                        .queue
                        .iter()
                        .enumerate()
                        .max_by_key(|(idx, j)| (j.frame_epoch, *idx))
                        .map(|(idx, _)| idx)
                        .unwrap_or(0);
                    let job = g.queue.swap_remove(best_idx);
                    g.active_jobs += 1;
                    break job;
                }
                g = core.pool.work_cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };

        // Run all file I/O, header peeks, and streaming decode strictly OUTSIDE any mutex.
        let explicit = job.explicit_bucket.map(u32::from);
        let decoded = if let Some(ref bytes) = job.inline_bytes {
            decode_bytes_with_fit(bytes, job.dst_w_px, job.dst_h_px, job.fit, explicit)
        } else {
            decode_image_uri_with_fit(&job.src, job.dst_w_px, job.dst_h_px, job.fit, explicit)
        };

        let mut inserted = false;
        if let Ok((img, effective_bucket)) = decoded {
            core.record_decode();
            inserted = core.complete_async_decode(
                job.src,
                job.src_hash,
                effective_bucket,
                job.generation,
                Arc::new(img),
            );
        }

        // Remove from `in_flight` and notify any `drain()` waiters.
        {
            let mut g = core.pool.state.lock().unwrap_or_else(|e| e.into_inner());
            g.in_flight.remove(&job.inflight_key);
            g.active_jobs = g.active_jobs.saturating_sub(1);
            if g.queue.is_empty() && g.active_jobs == 0 {
                core.pool.drain_cv.notify_all();
            }
        }

        // Invoke wake sink strictly OUTSIDE all locks so re-entrant `trim_memory()` cannot deadlock.
        if inserted {
            core.pool.notify_wake_coalesced();
        }
    }
}
