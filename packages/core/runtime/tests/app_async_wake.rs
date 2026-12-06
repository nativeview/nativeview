//! An `NvApp` task woken off-dispatch (a timer, a fetch: here a background thread) must wake the
//! host through the runtime's single `WakeBridge`, and the next tick must poll it to completion.
//! Regression: `NvAppAdapter` never polled `NvApp` tasks, so `KitchenSinkModule` tooltip timers
//! fired into the void and the delayed tooltip never opened.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::{Duration, Instant};

use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::NvApp;
use nv_runtime::{NvAppAdapter, RuntimeBuilder};

/// Shared one-shot gate a background thread opens.
#[derive(Default)]
struct Gate {
    open: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Gate {
    fn open(&self) {
        self.open.store(true, Ordering::Release);
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            w.wake();
        }
    }
}

thread_local! {
    static GATE: std::cell::RefCell<Option<Arc<Gate>>> = const { std::cell::RefCell::new(None) };
}

struct TimerApp {
    gate: Arc<Gate>,
    completed: Arc<AtomicU32>,
    done: bool,
}

impl NvApp for TimerApp {
    fn create(_surface_id: SurfaceId) -> Self {
        Self {
            gate: GATE.with(|g| g.borrow().clone()).expect("gate"),
            completed: Arc::new(AtomicU32::new(0)),
            done: false,
        }
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &[]
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    /// Polls the pending task: `Ready` once the gate opened, else arms `waker`.
    fn poll_work(&mut self, waker: &Waker) -> bool {
        if self.done {
            return false;
        }
        if self.gate.open.load(Ordering::Acquire) {
            self.done = true;
            self.completed.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        *self.gate.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker.clone());
        false
    }
}

#[test]
fn nv_app_task_woken_off_dispatch_wakes_the_host_and_completes_on_the_next_tick() {
    let gate = Arc::new(Gate::default());
    GATE.with(|g| *g.borrow_mut() = Some(Arc::clone(&gate)));
    let adapter = NvAppAdapter::<TimerApp>::create(SurfaceId::ROOT);
    let completed = Arc::clone(&adapter.inner().completed);
    let mut rt = RuntimeBuilder::new().app(Box::new(adapter)).build();

    rt.tick(0.016).unwrap();
    let _ = rt.wake_bridge().take_pending();
    assert!(gate.waker.lock().unwrap().is_some(), "the first tick polls the task and arms the runtime waker");
    assert_eq!(completed.load(Ordering::Relaxed), 0);

    let bg = Arc::clone(&gate);
    std::thread::spawn(move || bg.open()).join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !rt.wake_bridge().is_pending() {
        assert!(Instant::now() < deadline, "an off-dispatch task wake must request a host frame");
        std::thread::yield_now();
    }

    rt.tick(0.016).unwrap();
    assert_eq!(completed.load(Ordering::Relaxed), 1, "the woken tick polls the task to completion");
}
