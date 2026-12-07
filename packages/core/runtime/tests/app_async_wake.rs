//! An `NvApp` task woken off-dispatch (a timer, a fetch: here a background thread) must wake the
//! host through the runtime's single `WakeBridge`, and the next tick must poll it to completion.
//! Regression: `NvAppAdapter` never polled `NvApp` tasks, so `KitchenSinkModule` tooltip timers
//! fired into the void and the delayed tooltip never opened.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::{Duration, Instant};

use nativeview_abi::{FrameId, InterfaceId, SurfaceId, ValidatedEvents};
use nativeview_engine::{export_nv_app, NvApp};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, TextContent};
use nativeview_test_support::count_allocs;
use nv_runtime::{CAbiAppAdapter, NvAppAdapter, RuntimeBuilder};

nativeview_test_support::install_counting_allocator!();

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

struct CAbiAsyncApp {
    gate: Arc<Gate>,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    wire: Vec<u8>,
    label_node: NodeId,
    phase: u32,
    dirty: bool,
}

impl NvApp for CAbiAsyncApp {
    fn create(_surface_id: SurfaceId) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let label_node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.edit::<TextContent>(n).text("waiting");
            tx.set_children(NodeId::ROOT, &[n]);
            tx.commit_into(&mut changes);
            n
        };
        Self {
            gate: GATE.with(|g| g.borrow().clone()).expect("gate"),
            store,
            changes,
            enc: WireEncoder::default(),
            wire: Vec::new(),
            label_node,
            phase: 0,
            dirty: true,
        }
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.dirty {
            return &[];
        }
        self.dirty = false;
        self.wire.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.wire);
        self.changes = ChangeSet::default();
        &self.wire
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn poll_work(&mut self, waker: &Waker) -> bool {
        if self.phase >= 2 {
            return false;
        }
        if self.gate.open.swap(false, Ordering::AcqRel) {
            self.phase += 1;
            let text = if self.phase == 1 { "ready" } else { "done" };
            let mut tx = self.store.tx();
            tx.edit::<TextContent>(self.label_node).text(text);
            tx.commit_into(&mut self.changes);
            self.dirty = true;
            return true;
        }
        *self.gate.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker.clone());
        false
    }
}

export_nv_app!(CAbiAsyncApp, symbol = nv_test_cabi_async_get_interface);

unsafe extern "C" {
    fn nv_test_cabi_async_get_interface(id: InterfaceId) -> *const c_void;
}

fn published_text(rt: &nv_runtime::SurfaceRuntime) -> String {
    let guard = rt.acquire_scene().expect("acquire scene");
    let view = guard.view();
    if view.text_slab.is_null() || view.text_slab_len == 0 {
        return String::new();
    }
    // SAFETY: `view.text_slab` is readable for `view.text_slab_len` UTF-8 bytes while `guard` lives.
    let bytes = unsafe { std::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    std::str::from_utf8(bytes)
        .expect("valid utf8 text slab")
        .trim_end_matches('\0')
        .to_owned()
}

#[test]
fn c_abi_app_poll_work_wakes_runtime_updates_scene_and_is_zero_alloc_on_idle_ticks() {
    let gate = Arc::new(Gate::default());
    GATE.with(|g| *g.borrow_mut() = Some(Arc::clone(&gate)));

    // SAFETY: `nv_test_cabi_async_get_interface` is generated by `export_nv_app!` in this binary.
    let adapter =
        unsafe { CAbiAppAdapter::from_get_interface(nv_test_cabi_async_get_interface, SurfaceId::ROOT) }
            .expect("attach C ABI async app");
    let host_wakes = Arc::new(AtomicU32::new(0));
    let mut rt = RuntimeBuilder::new().app(Box::new(adapter)).build();
    let wakes_cb = Arc::clone(&host_wakes);
    rt.set_wake_callback(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));

    // 1. Initial tick renders `"waiting"` and polls `poll_work` over C ABI to arm the waker.
    rt.tick(0.016).unwrap();
    let _ = rt.wake_bridge().take_pending();
    assert_eq!(published_text(&rt), "waiting");
    assert!(gate.waker.lock().unwrap().is_some(), "initial tick must poll C ABI app and arm waker");

    // 2. Warm one idle tick, then assert steady-state idle ticks allocate 0 bytes.
    rt.tick(0.016).unwrap();
    let (idle_changed, idle_allocs) = count_allocs(|| rt.tick(0.016).unwrap());
    assert!(!idle_changed);
    assert_eq!(
        idle_allocs, 0,
        "idle CAbiAppAdapter tick with poll_work must allocate 0 bytes, got {idle_allocs}"
    );

    // 3. Background thread wakes the exported app's Waker -> host callback & WakeBridge fire.
    let wakes_before = host_wakes.load(Ordering::Relaxed);
    let bg = Arc::clone(&gate);
    std::thread::spawn(move || bg.open()).join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !rt.wake_bridge().is_pending() {
        assert!(Instant::now() < deadline, "C ABI async wake must trigger runtime WakeBridge");
        std::thread::yield_now();
    }
    assert!(
        host_wakes.load(Ordering::Relaxed) > wakes_before,
        "host wake callback must fire when C ABI app wakes"
    );

    // 4. Next tick polls `poll_work` -> returns true -> re-renders scene to `"ready"`.
    let changed = rt.tick(0.016).unwrap();
    assert!(changed, "woken C ABI poll_work must dirty and re-render the scene");
    assert!(published_text(&rt).contains("ready"), "scene text must contain \"ready\", got {:?}", published_text(&rt));

    // 5. Second wake cycle proves the exported app's internal wake latch re-armed on poll_work.
    let _ = rt.wake_bridge().take_pending();
    rt.tick(0.016).unwrap(); // re-arms gate waker for phase 1 -> 2
    let wakes_before_2 = host_wakes.load(Ordering::Relaxed);
    let bg2 = Arc::clone(&gate);
    std::thread::spawn(move || bg2.open()).join().unwrap();
    let deadline2 = Instant::now() + Duration::from_secs(2);
    while !rt.wake_bridge().is_pending() {
        assert!(Instant::now() < deadline2, "second C ABI async wake must also trigger WakeBridge");
        std::thread::yield_now();
    }
    assert!(host_wakes.load(Ordering::Relaxed) > wakes_before_2);
    let changed2 = rt.tick(0.016).unwrap();
    assert!(changed2);
    assert!(published_text(&rt).contains("done"), "scene text must contain \"done\", got {:?}", published_text(&rt));

    // 6. Clean teardown: dropping `rt` unregisters the wake callback before destroying the app.
    drop(rt);
}
