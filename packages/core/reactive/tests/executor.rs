//! Scoped `!Send` executor tests: SurfaceWaker concurrent wake stress, TaskWaker deduplication,
//! wait_for_work cancellation safety, spawn_in_scope survival/cancellation, and drain hooks.

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

use nativeview_reactive::{
    create_child_scope, flush, in_scope, register_drain_hook, spawn, spawn_in_scope,
    ReactiveRuntime, ScopeId, Signal,
};

struct CountingWaker {
    wakes: AtomicUsize,
}

impl Wake for CountingWaker {
    fn wake(self: Arc<Self>) {
        self.wakes.fetch_add(1, Ordering::AcqRel);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wakes.fetch_add(1, Ordering::AcqRel);
    }
}

struct ManualGate {
    ready: AtomicBool,
    waker: Mutex<Option<Waker>>,
    polls: AtomicUsize,
}

impl ManualGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ready: AtomicBool::new(false),
            waker: Mutex::new(None),
            polls: AtomicUsize::new(0),
        })
    }

    fn open_and_wake(&self) {
        self.ready.store(true, Ordering::Release);
        let w = self.waker.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(w) = w {
            w.wake();
        }
    }

    fn wake_only(&self) {
        let w = self.waker.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(w) = w {
            w.wake();
        }
    }
}

struct WaitGate(Arc<ManualGate>);

impl Future for WaitGate {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.0.polls.fetch_add(1, Ordering::AcqRel);
        if self.0.ready.load(Ordering::Acquire) {
            Poll::Ready(())
        } else {
            *self.0.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

struct DropFlag {
    dropped: Rc<Cell<bool>>,
}

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.dropped.set(true);
    }
}

#[test]
fn task_waker_deduplicates_repeated_wakes_and_routes_through_host_waker() {
    let rt = ReactiveRuntime::new();
    let gate = ManualGate::new();
    let host = Arc::new(CountingWaker {
        wakes: AtomicUsize::new(0),
    });
    let host_waker = Waker::from(Arc::clone(&host));
    let done = Rc::new(Cell::new(false));

    rt.run(|| {
        let g = Arc::clone(&gate);
        let d = Rc::clone(&done);
        let task = spawn(async move {
            WaitGate(g).await;
            d.set(true);
        })
        .expect("spawn succeeds on live scope");
        assert!(task.is_alive());
    });

    // Initial poll registers waker and parks.
    assert!(!rt.poll_work(&host_waker));
    assert_eq!(gate.polls.load(Ordering::Acquire), 1);
    assert!(!done.get());

    // Fire 100 repeated wakes before polling -> TaskWaker deduplicates to 1 enqueue!
    for _ in 0..100 {
        gate.wake_only();
    }
    assert!(host.wakes.load(Ordering::Acquire) >= 1);
    let _ = rt.poll_work(&host_waker);
    assert_eq!(
        gate.polls.load(Ordering::Acquire),
        2,
        "100 repeated wakes before poll must coalesce into 1 task poll"
    );

    // Open gate and finish.
    gate.open_and_wake();
    let _ = rt.poll_work(&host_waker);
    assert!(done.get());
}

#[test]
fn surface_waker_concurrent_wake_stress_never_loses_final_wake() {
    let rt = ReactiveRuntime::new();
    let sw = rt.surface_waker();
    let host = Arc::new(CountingWaker {
        wakes: AtomicUsize::new(0),
    });
    let host_waker = Waker::from(Arc::clone(&host));

    let counter = Arc::new(AtomicUsize::new(0));
    let observed = Rc::new(Cell::new(0usize));
    let c_hook = Arc::clone(&counter);
    let obs_hook = Rc::clone(&observed);

    rt.run(|| {
        register_drain_hook(ScopeId::ROOT, move || {
            obs_hook.set(c_hook.load(Ordering::Acquire));
        })
        .expect("drain hook");
    });

    const THREADS: usize = 4;
    const ITERS: usize = 500;
    let total = THREADS * ITERS;

    let mut handles = Vec::new();
    for _ in 0..THREADS {
        let w = sw.clone();
        let c = Arc::clone(&counter);
        handles.push(std::thread::spawn(move || {
            for _ in 0..ITERS {
                c.fetch_add(1, Ordering::AcqRel);
                w.wake();
            }
        }));
    }

    // Interleave poll_work concurrently with background threads.
    let mut polls = 0usize;
    while observed.get() < total && polls < 100_000 {
        let _ = rt.poll_work(&host_waker);
        polls += 1;
        std::thread::yield_now();
    }

    for h in handles {
        h.join().expect("thread join");
    }
    // One final poll guarantees observing the final value with zero lost wakes!
    let _ = rt.poll_work(&host_waker);
    assert_eq!(observed.get(), total);
}

#[test]
fn wait_for_work_is_strictly_arm_only_and_cancellation_safe() {
    let rt = ReactiveRuntime::new();
    let drain_ran = Rc::new(Cell::new(false));
    let d_c = Rc::clone(&drain_ran);
    let sw = rt.surface_waker();

    let sig = rt.run(|| {
        register_drain_hook(ScopeId::ROOT, move || {
            d_c.set(true);
        });
        Signal::new(0i32)
    });

    let host = Arc::new(CountingWaker {
        wakes: AtomicUsize::new(0),
    });
    let host_waker = Waker::from(Arc::clone(&host));
    let mut cx = Context::from_waker(&host_waker);

    // 1. Poll wait_for_work when idle -> Pending; drop future mid-flight (cancellation!).
    {
        let mut fut = rt.wait_for_work();
        assert_eq!(Pin::new(&mut fut).poll(&mut cx), Poll::Pending);
    }

    // 2. Wake from background -> wait_for_work MUST become Ready(()) WITHOUT running drain hooks!
    sw.wake();
    assert!(host.wakes.load(Ordering::Acquire) >= 1);
    {
        let mut fut = rt.wait_for_work();
        assert_eq!(Pin::new(&mut fut).poll(&mut cx), Poll::Ready(()));
    }
    assert!(
        !drain_ran.get(),
        "wait_for_work is strictly arm-only and must NEVER run drain hooks"
    );

    // 3. poll_work runs the drain hook!
    let _ = rt.poll_work(&host_waker);
    assert!(drain_ran.get());

    // 4. UI-thread dirty work also makes wait_for_work immediately Ready(()).
    rt.run(|| {
        nativeview_reactive::create_effect(move || {
            let _ = sig.get();
        });
        flush();
        sig.set(1);
    });
    {
        let mut fut = rt.wait_for_work();
        assert_eq!(Pin::new(&mut fut).poll(&mut cx), Poll::Ready(()));
    }
}

#[test]
fn spawn_in_scope_survives_leaf_unmount_and_cancels_on_provider_unmount() {
    let rt = ReactiveRuntime::new();
    let gate = ManualGate::new();
    let dropped = Rc::new(Cell::new(false));
    let host = Arc::new(CountingWaker {
        wakes: AtomicUsize::new(0),
    });
    let host_waker = Waker::from(Arc::clone(&host));

    let (provider_scope, leaf_scope, task) = rt.run(|| {
        let provider = create_child_scope(ScopeId::ROOT).expect("provider");
        let leaf = create_child_scope(provider).expect("leaf");
        let g = Arc::clone(&gate);
        let d = Rc::clone(&dropped);

        let task = in_scope(leaf, || {
            spawn_in_scope(provider, async move {
                let _flag = DropFlag { dropped: d };
                WaitGate(g).await;
            })
            .expect("spawn_in_scope succeeds")
        });
        (provider, leaf, task)
    });

    let _ = rt.poll_work(&host_waker);
    rt.run(|| assert!(task.is_alive()));
    assert!(!dropped.get());

    // Unmount leaf scope -> task owned by provider MUST survive!
    rt.dispose_scope(leaf_scope);
    rt.run(|| assert!(task.is_alive()));
    assert!(!dropped.get());

    // Spawning on disposed leaf scope must return None cleanly!
    rt.run(|| {
        assert!(spawn_in_scope(leaf_scope, async {}).is_none());
    });

    // Unmount provider scope -> task MUST cancel & drop immediately!
    rt.dispose_scope(provider_scope);
    rt.run(|| assert!(!task.is_alive()));
    assert!(dropped.get());
}

#[test]
fn spawn_with_synchronous_same_thread_waker_checking_has_dirty_work_does_not_borrow_conflict() {
    thread_local! {
        static TEST_RT: std::cell::RefCell<Option<ReactiveRuntime>> = const { std::cell::RefCell::new(None) };
    }

    struct ReentrantWaker {
        checked: AtomicBool,
    }
    impl Wake for ReentrantWaker {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            TEST_RT.with(|cell| {
                if let Some(rt) = cell.borrow().as_ref() {
                    let _ = rt.has_dirty_work();
                    self.checked.store(true, Ordering::Release);
                }
            });
        }
    }

    let rw = Arc::new(ReentrantWaker {
        checked: AtomicBool::new(false),
    });
    let waker = Waker::from(Arc::clone(&rw));

    TEST_RT.with(|cell| {
        *cell.borrow_mut() = Some(ReactiveRuntime::new());
    });

    // Arm `host_waker` via `poll_work`, then spawn a task on the same thread!
    TEST_RT.with(|cell| {
        let borrow = cell.borrow();
        let rt = borrow.as_ref().expect("rt");
        assert!(!rt.poll_work(&waker));
        rt.run(|| {
            let task = spawn(async {}).expect("spawn succeeds");
            assert!(task.is_alive());
        });
    });

    TEST_RT.with(|cell| {
        *cell.borrow_mut() = None;
    });

    assert!(
        rw.checked.load(Ordering::Acquire),
        "re-entrant same-thread waker calling rt.has_dirty_work() must run cleanly outside core borrow"
    );
}
