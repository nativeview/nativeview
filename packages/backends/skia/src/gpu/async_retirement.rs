//! Push-based asynchronous GPU retirement worker shared by Vulkan and Direct3D 12 swapchains.
//!
//! Prevents `FrameBackpressureGate` deadlocks on demand-rendered apps by dropping retired
//! external-texture handle/lease batches as soon as the signaled GPU fence completes, without
//! requiring a subsequent `begin_native_frame()` poll.
//!
//! Drop order (`[INV:gpu-context-loss-drop-order]`): [`AsyncRetirementWorker::shutdown`] (also
//! invoked in `Drop`) signals shutdown, wakes any blocked wait, joins the worker thread, discards
//! uncompleted fences, and drops every queued payload strictly BEFORE the owning swapchain
//! destroys its `VkDevice` or `ID3D12Device`.

use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

pub(crate) type GpuDropToken = Box<dyn Any + Send>;

/// Outcome of one fence wait step on the retirement worker thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FenceWaitOutcome {
    /// Fence completed up to at least the returned ticket; drop payload and recycle fence.
    Completed(u64),
    /// Fence has not signaled yet; re-check shutdown and wait again.
    Pending,
    /// GPU device was lost or removed; drop all queued payloads and flag device loss.
    DeviceLost,
}

/// Platform fence wait/cleanup strategy executed exclusively on the retirement worker thread.
pub(crate) trait FenceWaitDriver: Send + 'static {
    type Fence: Send + 'static;

    /// Waits for `(ticket, fence)` without holding the queue mutex.
    fn wait_fence(&mut self, ticket: u64, fence: &Self::Fence) -> FenceWaitOutcome;

    /// Recycles a completed fence (e.g., reset & push back to a Vulkan free pool).
    fn recycle_fence(&mut self, _fence: Self::Fence) {}

    /// Releases an uncompleted fence on shutdown or device loss.
    fn discard_fence(&mut self, _fence: Self::Fence) {}

    /// Runs once right before the worker thread exits to release driver-owned handles.
    fn finish(&mut self) {}
}

struct QueueState<F> {
    pending: VecDeque<(u64, F, Vec<GpuDropToken>)>,
    shutdown: bool,
    in_flight_active: bool,
}

struct Shared<F> {
    state: Mutex<QueueState<F>>,
    cvar: Condvar,
    completed_ticket: AtomicU64,
    device_lost: AtomicBool,
    on_wake: Option<Box<dyn Fn() + Send + Sync>>,
}

impl<F> Shared<F> {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, QueueState<F>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Dedicated single-thread push-based retirement worker with deterministic join-on-drop.
pub(crate) struct AsyncRetirementWorker<F: Send + 'static> {
    shared: Arc<Shared<F>>,
    thread: Option<JoinHandle<()>>,
}

impl<F: Send + 'static> AsyncRetirementWorker<F> {
    pub(crate) fn spawn<D: FenceWaitDriver<Fence = F>>(
        name: &'static str,
        driver: D,
        on_wake: Option<Box<dyn Fn() + Send + Sync>>,
    ) -> Option<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(QueueState {
                pending: VecDeque::new(),
                shutdown: false,
                in_flight_active: false,
            }),
            cvar: Condvar::new(),
            completed_ticket: AtomicU64::new(0),
            device_lost: AtomicBool::new(false),
            on_wake,
        });
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || run_worker_loop(worker_shared, driver))
            .ok()?;
        Some(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Enqueues `(ticket, fence, batch)` for async retirement. Returns `Err((fence, batch))` if
    /// the worker is shutting down or already observed device loss, so callers can destroy `fence`
    /// and synchronize before dropping `batch` (preventing `VkFence` leaks and GPU UAF).
    pub(crate) fn enqueue(
        &self,
        ticket: u64,
        fence: F,
        batch: Vec<GpuDropToken>,
    ) -> Result<(), (F, Vec<GpuDropToken>)> {
        let mut st = self.shared.lock_state();
        if st.shutdown || self.shared.device_lost.load(Ordering::Acquire) {
            drop(st);
            return Err((fence, batch));
        }
        st.pending.push_back((ticket, fence, batch));
        self.shared.cvar.notify_one();
        Ok(())
    }

    #[inline]
    pub(crate) fn completed_ticket(&self) -> u64 {
        self.shared.completed_ticket.load(Ordering::Acquire)
    }

    #[cfg(any(all(feature = "skia-d3d", target_os = "windows"), test))]
    #[inline]
    pub(crate) fn advance_completed_ticket(&self, ticket: u64) {
        self.shared.completed_ticket.fetch_max(ticket, Ordering::Release);
    }

    #[cfg(any(feature = "skia-vulkan", all(feature = "skia-d3d", target_os = "windows"), test))]
    #[inline]
    pub(crate) fn is_device_lost(&self) -> bool {
        self.shared.device_lost.load(Ordering::Acquire)
    }

    /// Blocks until every queued and active batch has been retired (call after GPU idle sync).
    #[cfg(any(feature = "skia-vulkan", all(feature = "skia-d3d", target_os = "windows"), test))]
    pub(crate) fn wait_drained(&self) {
        let mut st = self.shared.lock_state();
        while !st.shutdown && (!st.pending.is_empty() || st.in_flight_active) {
            st = self
                .shared
                .cvar
                .wait(st)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Marks the GPU lost and wakes any blocked wait so pending payloads drop without hanging.
    #[cfg(any(feature = "skia-vulkan", all(feature = "skia-d3d", target_os = "windows"), test))]
    pub(crate) fn mark_device_lost(&self) {
        self.shared.device_lost.store(true, Ordering::Release);
        self.shared.cvar.notify_all();
        if let Some(wake) = self.shared.on_wake.as_ref() {
            wake();
        }
    }

    /// Stops the worker thread deterministically and joins it before returning.
    pub(crate) fn shutdown(&mut self) {
        {
            let mut st = self.shared.lock_state();
            st.shutdown = true;
            self.shared.cvar.notify_all();
        }
        if let Some(wake) = self.shared.on_wake.as_ref() {
            wake();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl<F: Send + 'static> Drop for AsyncRetirementWorker<F> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn drain_all_discard<F, D: FenceWaitDriver<Fence = F>>(shared: &Shared<F>, driver: &mut D) {
    let drained: Vec<_> = {
        let mut st = shared.lock_state();
        st.pending.drain(..).collect()
    };
    for (_, fence, batch) in drained {
        driver.discard_fence(fence);
        drop(batch);
    }
}

fn run_worker_loop<F, D: FenceWaitDriver<Fence = F>>(shared: Arc<Shared<F>>, mut driver: D) {
    loop {
        let item = {
            let mut st = shared.lock_state();
            while st.pending.is_empty() && !st.shutdown {
                st = shared.cvar.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if st.shutdown {
                break;
            }
            let next = st.pending.pop_front();
            if next.is_some() {
                st.in_flight_active = true;
            }
            next
        };
        let Some((ticket, fence, batch)) = item else {
            continue;
        };

        let (mut fence_opt, mut batch_opt) = (Some(fence), Some(batch));
        let discard_cur = |drv: &mut D, fo: &mut Option<F>, bo: &mut Option<Vec<GpuDropToken>>| {
            if let Some(f) = fo.take() { drv.discard_fence(f); }
            drop(bo.take());
        };
        loop {
            if shared.lock_state().shutdown {
                discard_cur(&mut driver, &mut fence_opt, &mut batch_opt);
                break;
            }
            if shared.device_lost.load(Ordering::Acquire) {
                discard_cur(&mut driver, &mut fence_opt, &mut batch_opt);
                drain_all_discard(&shared, &mut driver);
                break;
            }
            let Some(f_ref) = fence_opt.as_ref() else { break; };
            match driver.wait_fence(ticket, f_ref) {
                FenceWaitOutcome::Completed(done_ticket) => {
                    shared.completed_ticket.fetch_max(done_ticket.max(ticket), Ordering::Release);
                    drop(batch_opt.take());
                    if let Some(f) = fence_opt.take() { driver.recycle_fence(f); }
                    break;
                }
                FenceWaitOutcome::Pending => continue,
                FenceWaitOutcome::DeviceLost => {
                    shared.device_lost.store(true, Ordering::Release);
                    discard_cur(&mut driver, &mut fence_opt, &mut batch_opt);
                    drain_all_discard(&shared, &mut driver);
                    break;
                }
            }
        }

        let mut st = shared.lock_state();
        st.in_flight_active = false;
        if st.pending.is_empty() || st.shutdown {
            shared.cvar.notify_all();
        }
    }
    drain_all_discard(&shared, &mut driver);
    driver.finish();
    let mut st = shared.lock_state();
    st.in_flight_active = false;
    shared.cvar.notify_all();
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::{Duration, Instant};

    use nativeview_resources::external_frame::FrameBackpressureGate;

    use super::*;

    struct MockDriver {
        signaled: Arc<AtomicU64>,
        fail_lost: Arc<AtomicBool>,
        recycled: Arc<AtomicUsize>,
        discarded: Arc<AtomicUsize>,
        finished: Arc<AtomicBool>,
    }

    impl FenceWaitDriver for MockDriver {
        type Fence = u64;

        fn wait_fence(&mut self, ticket: u64, _fence: &u64) -> FenceWaitOutcome {
            if self.fail_lost.load(Ordering::Acquire) {
                return FenceWaitOutcome::DeviceLost;
            }
            let cur = self.signaled.load(Ordering::Acquire);
            if cur >= ticket {
                FenceWaitOutcome::Completed(cur)
            } else {
                thread::sleep(Duration::from_millis(2));
                FenceWaitOutcome::Pending
            }
        }

        fn recycle_fence(&mut self, _fence: u64) {
            self.recycled.fetch_add(1, Ordering::AcqRel);
        }

        fn discard_fence(&mut self, _fence: u64) {
            self.discarded.fetch_add(1, Ordering::AcqRel);
        }

        fn finish(&mut self) {
            self.finished.store(true, Ordering::Release);
        }
    }

    #[test]
    fn async_retirement_releases_backpressure_gate_without_caller_poll() {
        let signaled = Arc::new(AtomicU64::new(0));
        let fail_lost = Arc::new(AtomicBool::new(false));
        let recycled = Arc::new(AtomicUsize::new(0));
        let discarded = Arc::new(AtomicUsize::new(0));
        let finished = Arc::new(AtomicBool::new(false));

        let mut worker = AsyncRetirementWorker::spawn(
            "nv-retire-test",
            MockDriver {
                signaled: Arc::clone(&signaled),
                fail_lost: Arc::clone(&fail_lost),
                recycled: Arc::clone(&recycled),
                discarded: Arc::clone(&discarded),
                finished: Arc::clone(&finished),
            },
            None,
        )
        .expect("spawn retirement worker");

        let gate = Arc::new(FrameBackpressureGate::new(2));
        let p1 = gate.try_acquire_owned().expect("permit 1");
        let p2 = gate.try_acquire_owned().expect("permit 2");
        assert!(gate.try_acquire_owned().is_none(), "gate saturated at 2");

        assert!(worker.enqueue(1, 101, vec![Box::new(p1)]).is_ok());
        assert!(worker.enqueue(2, 102, vec![Box::new(p2)]).is_ok());
        assert_eq!(gate.in_flight(), 2, "permits remain held until GPU signals fence");

        // Signal fence asynchronously without calling ANY poll/begin_frame method on the worker.
        signaled.store(2, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(2);
        while gate.in_flight() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(gate.in_flight(), 0, "worker must push-drop permits on fence signal");
        assert!(gate.try_acquire_owned().is_some(), "gate unblocked for demand-rendered app");
        worker.wait_drained();
        assert_eq!(worker.completed_ticket(), 2);
        worker.advance_completed_ticket(5);
        assert_eq!(worker.completed_ticket(), 5);
        assert_eq!(recycled.load(Ordering::Acquire), 2);
        assert_eq!(discarded.load(Ordering::Acquire), 0);

        worker.shutdown();
        assert!(finished.load(Ordering::Acquire));
    }

    #[test]
    fn async_retirement_device_lost_and_shutdown_drop_queued_payloads_immediately() {
        let signaled = Arc::new(AtomicU64::new(0));
        let fail_lost = Arc::new(AtomicBool::new(false));
        let recycled = Arc::new(AtomicUsize::new(0));
        let discarded = Arc::new(AtomicUsize::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        let woke = Arc::new(AtomicUsize::new(0));
        let woke_cb = Arc::clone(&woke);

        let mut worker = AsyncRetirementWorker::spawn(
            "nv-retire-loss-test",
            MockDriver {
                signaled: Arc::clone(&signaled),
                fail_lost: Arc::clone(&fail_lost),
                recycled: Arc::clone(&recycled),
                discarded: Arc::clone(&discarded),
                finished: Arc::clone(&finished),
            },
            Some(Box::new(move || {
                woke_cb.fetch_add(1, Ordering::AcqRel);
            })),
        )
        .expect("spawn retirement worker");

        let gate = Arc::new(FrameBackpressureGate::new(2));
        assert!(worker.enqueue(10, 201, vec![Box::new(gate.try_acquire_owned().unwrap())]).is_ok());
        assert!(worker.enqueue(11, 202, vec![Box::new(gate.try_acquire_owned().unwrap())]).is_ok());
        worker.mark_device_lost();
        fail_lost.store(true, Ordering::Release);

        worker.wait_drained();
        assert!(worker.is_device_lost());
        assert_eq!(gate.in_flight(), 0, "device loss must drop all queued payloads");
        assert_eq!(discarded.load(Ordering::Acquire), 2);
        // Enqueueing after device loss must return the fence + batch back to the caller (no leak).
        let rejected = worker.enqueue(12, 203, vec![Box::new(gate.try_acquire_owned().unwrap())]);
        assert!(matches!(rejected, Err((203, _))));
        drop(rejected);
        assert_eq!(gate.in_flight(), 0);

        worker.shutdown();
        assert!(woke.load(Ordering::Acquire) >= 1);
        assert!(finished.load(Ordering::Acquire));
    }
}
