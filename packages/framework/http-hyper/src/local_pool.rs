//! Shared fixed OS worker pool running single-threaded Tokio [`tokio::task::LocalSet`] runtimes
//! for `!Send` tasks (streaming SSR renders and live server-side UI host sessions) with
//! round-robin dispatch, per-worker permit bounds, and non-panicking backpressure.

use core::fmt;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};

/// Type-erased `!Send` future scheduled onto a dedicated [`LocalSetPool`] worker thread.
pub type LocalBoxFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;

/// Job factory invoked on the chosen worker thread to construct a `!Send` task holding its slot
/// permit until completion or cancellation.
pub type LocalPoolJob = Box<dyn FnOnce(OwnedSemaphorePermit) -> LocalBoxFuture + Send + 'static>;

/// Error returned when creating or dispatching onto a [`LocalSetPool`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalPoolError {
    /// Failed to build a worker Tokio runtime or spawn its OS thread.
    Init(String),
    /// Every worker's bounded permit/channel capacity is currently saturated.
    Overloaded,
    /// All worker channels have closed.
    Closed,
}

impl fmt::Display for LocalPoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Init(msg) => write!(f, "local-set pool init failed: {msg}"),
            Self::Overloaded => f.write_str("local-set pool overloaded"),
            Self::Closed => f.write_str("local-set pool closed"),
        }
    }
}

impl std::error::Error for LocalPoolError {}

struct Worker {
    jobs: mpsc::Sender<(LocalPoolJob, OwnedSemaphorePermit)>,
    slots: Arc<Semaphore>,
}

impl Worker {
    /// Attempts to claim a permit and enqueue `job` non-blockingly.
    /// Returns `Err((job, saturated))` where `saturated` distinguishes capacity full from closed.
    fn try_submit(&self, job: LocalPoolJob) -> Result<(), (LocalPoolJob, bool)> {
        if self.jobs.is_closed() {
            return Err((job, false));
        }
        let Ok(permit) = Arc::clone(&self.slots).try_acquire_owned() else {
            return Err((job, true));
        };
        match self.jobs.try_send((job, permit)) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full((returned, _permit))) => Err((returned, true)),
            Err(TrySendError::Closed((returned, _permit))) => Err((returned, false)),
        }
    }
}

/// Borrowed handle to the [`LocalSetPool`] worker that accepted a dispatched job.
#[derive(Clone, Copy)]
pub struct LocalWorkerHandle<'a> {
    jobs: &'a mpsc::Sender<(LocalPoolJob, OwnedSemaphorePermit)>,
}

impl LocalWorkerHandle<'_> {
    /// Returns `true` when the owning worker's job channel has closed.
    #[must_use]
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.jobs.is_closed()
    }
}

struct LocalSetPoolInner {
    workers: Vec<Worker>,
    next_worker: AtomicUsize,
    slots_per_worker: usize,
}

/// Cloneable handle to a fixed pool of dedicated OS threads running single-threaded Tokio
/// `LocalSet` runtimes for `!Send` workloads.
///
/// Dropping the last clone closes all worker channels without blocking; each thread drains any
/// already-dispatched local tasks via `local.await` before exiting cleanly.
#[derive(Clone)]
pub struct LocalSetPool {
    inner: Arc<LocalSetPoolInner>,
}

impl fmt::Debug for LocalSetPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalSetPool")
            .field("worker_count", &self.inner.workers.len())
            .field("slots_per_worker", &self.inner.slots_per_worker)
            .finish()
    }
}

impl LocalSetPool {
    /// Spawns `worker_count.max(1)` OS threads named `"{thread_prefix}-{idx}"`, each bounded to
    /// `slots_per_worker.max(1)` concurrent queued + active tasks.
    pub fn new(
        thread_prefix: &str,
        worker_count: usize,
        slots_per_worker: usize,
    ) -> Result<Self, LocalPoolError> {
        let worker_count = worker_count.max(1);
        let slots = slots_per_worker.max(1);
        let mut workers = Vec::with_capacity(worker_count);

        for idx in 0..worker_count {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|err| LocalPoolError::Init(format!("worker {idx} runtime: {err}")))?;
            let (tx, mut rx) = mpsc::channel::<(LocalPoolJob, OwnedSemaphorePermit)>(slots);

            std::thread::Builder::new()
                .name(format!("{thread_prefix}-{idx}"))
                .spawn(move || {
                    let local = tokio::task::LocalSet::new();
                    rt.block_on(async move {
                        local
                            .run_until(async move {
                                while let Some((job, permit)) = rx.recv().await {
                                    tokio::task::spawn_local(job(permit));
                                }
                            })
                            .await;
                        local.await;
                    });
                })
                .map_err(|err| LocalPoolError::Init(format!("worker {idx} thread: {err}")))?;

            workers.push(Worker {
                jobs: tx,
                slots: Arc::new(Semaphore::new(slots)),
            });
        }

        Ok(Self {
            inner: Arc::new(LocalSetPoolInner {
                workers,
                next_worker: AtomicUsize::new(0),
                slots_per_worker: slots,
            }),
        })
    }

    /// Number of dedicated `LocalSet` worker threads in this pool.
    #[must_use]
    #[inline]
    pub fn worker_count(&self) -> usize {
        self.inner.workers.len()
    }

    /// Maximum queued + active tasks permitted per worker thread.
    #[must_use]
    #[inline]
    pub fn slots_per_worker(&self) -> usize {
        self.inner.slots_per_worker
    }

    /// Total free task slots currently available across all worker threads.
    #[must_use]
    #[inline]
    pub fn available_permits(&self) -> usize {
        self.inner
            .workers
            .iter()
            .map(|w| w.slots.available_permits())
            .sum()
    }

    /// Dispatches `job` onto the next worker with a free slot in round-robin order without
    /// blocking or panicking, scanning sibling workers whenever the starting worker is saturated.
    pub fn dispatch(&self, mut job: LocalPoolJob) -> Result<LocalWorkerHandle<'_>, LocalPoolError> {
        let workers = &self.inner.workers;
        let len = workers.len();
        let start = self.inner.next_worker.fetch_add(1, Ordering::Relaxed) % len;
        let mut saw_full = false;

        for offset in 0..len {
            let worker = &workers[(start + offset) % len];
            match worker.try_submit(job) {
                Ok(()) => return Ok(LocalWorkerHandle { jobs: &worker.jobs }),
                Err((returned, full)) => {
                    saw_full |= full;
                    job = returned;
                }
            }
        }

        Err(if saw_full {
            LocalPoolError::Overloaded
        } else {
            LocalPoolError::Closed
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn dispatches_not_send_tasks_and_enforces_backpressure() {
        let pool = LocalSetPool::new("test-local", 2, 1).expect("spawn pool");
        assert_eq!(pool.worker_count(), 2);
        assert_eq!(pool.slots_per_worker(), 1);
        assert_eq!(pool.available_permits(), 2);

        let (hold1_tx, hold1_rx) = oneshot::channel::<()>();
        let (hold2_tx, hold2_rx) = oneshot::channel::<()>();
        let (done_tx, done_rx) = oneshot::channel::<usize>();

        pool.dispatch(Box::new(move |permit| {
            Box::pin(async move {
                let not_send = Rc::new(41usize);
                let _ = hold1_rx.await;
                let _ = done_tx.send(*not_send + 1);
                drop(permit);
            })
        }))
        .expect("slot 1");

        pool.dispatch(Box::new(move |permit| {
            Box::pin(async move {
                let _ = hold2_rx.await;
                drop(permit);
            })
        }))
        .expect("slot 2");

        // All 2 slots saturated -> non-blocking Overloaded.
        let overflow = pool.dispatch(Box::new(|permit| Box::pin(async move { drop(permit) })));
        assert!(matches!(overflow, Err(LocalPoolError::Overloaded)));

        let _ = hold1_tx.send(());
        let _ = hold2_tx.send(());
        assert_eq!(done_rx.await.expect("result"), 42);
    }
}
