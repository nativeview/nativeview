use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;

use nativeview_backend_web::events::AppAnswer;
use nativeview_backend_web::WebTableSystem;
use nativeview_engine::VsyncPacer;
use nativeview_resources::{MemoryTrimOutcome, MemoryTrimParticipant};
use nativeview_store::{TableSlot, Transaction};

use super::*;
use crate::wake::RafDriverHooks;

struct ScriptedWebHook {
    demand: Arc<AtomicU32>,
    ticks: Arc<AtomicU32>,
}

impl ScriptedWebHook {
    fn current(&self) -> TickDemand {
        match self.demand.load(Ordering::Acquire) {
            0 => TickDemand::Idle,
            1 => TickDemand::NextFrame,
            ms => TickDemand::AfterMs(ms),
        }
    }
}

impl FrameTickHook for ScriptedWebHook {
    fn demand(&self) -> TickDemand {
        self.current()
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.ticks.fetch_add(1, Ordering::AcqRel);
        self.current()
    }
}

#[test]
fn web_app_session_drives_raf_timeout_and_idle_zero_cpu() {
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let mut session = WebAppSession::new_reactive_surface(
        SurfaceId::ROOT,
        surface,
        |_| {},
        WebBackend::new(),
        Viewport::default(),
    );
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let raf_ev = Arc::clone(&events);
    let to_ev = Arc::clone(&events);
    session.set_pacer(RafVsyncPacer::with_hooks(RafDriverHooks {
        on_raf: Box::new(move |on| raf_ev.lock().unwrap().push(format!("raf:{on}"))),
        on_timeout: Box::new(move |ms| to_ev.lock().unwrap().push(format!("to:{ms:?}"))),
    }));

    let code = Arc::new(AtomicU32::new(0));
    let ticks = Arc::new(AtomicU32::new(0));
    let (id, waker) = session.add_tick_hook_with_priority(
        TickPriority::MOTION,
        Box::new(ScriptedWebHook {
            demand: Arc::clone(&code),
            ticks: Arc::clone(&ticks),
        }),
    );

    let (_, d0) = session.tick_at(100).unwrap();
    assert_eq!(d0, TickDemand::Idle);
    assert!(!session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), None);

    // Wake via SlotWaker -> NextFrame arms rAF.
    code.store(1, Ordering::Release);
    waker.wake();
    let (_, d1) = session.tick_at(116).unwrap();
    assert_eq!(d1, TickDemand::NextFrame);
    assert!(session.pacer().is_active());
    assert_eq!(ticks.load(Ordering::Acquire), 1);

    // Transition to AfterMs(300) -> disarms rAF, arms timeout(300).
    code.store(300, Ordering::Release);
    let (_, d2) = session.tick_at(132).unwrap();
    assert_eq!(d2, TickDemand::AfterMs(300));
    assert!(!session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), Some(300));

    // Transition to Idle -> cancels timeout (0% CPU).
    code.store(0, Ordering::Release);
    let (_, d3) = session.tick_at(432).unwrap();
    assert_eq!(d3, TickDemand::Idle);
    assert!(!session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), None);
    assert!(session.remove_tick_hook(id));
    assert!(!events.lock().unwrap().is_empty());
}

#[test]
fn web_app_session_merges_coexisting_hooks_on_add_and_remove() {
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let mut session = WebAppSession::new_reactive_surface(
        SurfaceId::ROOT,
        surface,
        |_| {},
        WebBackend::new(),
        Viewport::default(),
    );
    session.set_pacer(RafVsyncPacer::with_hooks(RafDriverHooks {
        on_raf: Box::new(|_| {}),
        on_timeout: Box::new(|_| {}),
    }));

    // Add NextFrame hook -> rAF active.
    let (nf_id, _) = session.add_tick_hook_with_priority(
        TickPriority::MOTION,
        Box::new(ScriptedWebHook {
            demand: Arc::new(AtomicU32::new(1)),
            ticks: Arc::new(AtomicU32::new(0)),
        }),
    );
    assert!(session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), None);

    // Adding an AfterMs(400) hook must NOT downgrade active rAF!
    let (after_long_id, _) = session.add_tick_hook_with_priority(
        TickPriority::TIMER,
        Box::new(ScriptedWebHook {
            demand: Arc::new(AtomicU32::new(400)),
            ticks: Arc::new(AtomicU32::new(0)),
        }),
    );
    assert!(session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), None);

    // Removing the NextFrame hook re-applies the remaining AfterMs(400) demand.
    assert!(session.remove_tick_hook(nf_id));
    assert!(!session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), Some(400));

    // Adding a later AfterMs(900) hook must NOT extend the earlier AfterMs(400) timeout.
    let (after_later_id, _) = session.add_tick_hook_with_priority(
        TickPriority::TIMER,
        Box::new(ScriptedWebHook {
            demand: Arc::new(AtomicU32::new(900)),
            ticks: Arc::new(AtomicU32::new(0)),
        }),
    );
    assert_eq!(session.pacer().pending_timeout_ms(), Some(400));

    // Removing the earlier hook falls back to the remaining AfterMs(900), then Idle.
    assert!(session.remove_tick_hook(after_long_id));
    assert_eq!(session.pacer().pending_timeout_ms(), Some(900));
    assert!(session.remove_tick_hook(after_later_id));
    assert!(!session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), None);
}

#[test]
fn web_app_session_notify_memory_pressure_reaches_hub_and_web_plugins() {
    struct HubProbe(AtomicU8);
    impl MemoryTrimParticipant for HubProbe {
        fn name(&self) -> &'static str {
            "web-test-probe"
        }
        fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
            self.0.store(level as u8, Ordering::Release);
            MemoryTrimOutcome {
                bytes_freed: 512,
                entries_evicted: 2,
            }
        }
    }

    struct PluginProbe(Arc<AtomicU8>);
    impl WebTableSystem for PluginProbe {
        fn slot(&self) -> TableSlot {
            TableSlot(99)
        }
        fn trim_memory(&self, level: MemoryPressureLevel) {
            self.0.store(level as u8, Ordering::Release);
        }
    }

    let hub_probe = Arc::new(HubProbe(AtomicU8::new(0)));
    let _reg = MemoryPressureHub::global()
        .register_scoped(Arc::clone(&hub_probe) as Arc<dyn MemoryTrimParticipant>);
    let plugin_level = Arc::new(AtomicU8::new(0));
    let mut backend = WebBackend::new();
    backend.register_table_system(PluginProbe(Arc::clone(&plugin_level)));

    let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    let session = WebAppSession::new_reactive_surface(
        SurfaceId::ROOT,
        surface,
        |_| {},
        backend,
        Viewport::default(),
    );

    let report = session.notify_memory_pressure(MemoryPressureLevel::Background);
    assert!(report.participants_notified >= 1);
    assert!(report.bytes_freed >= 512);
    assert_eq!(
        hub_probe.0.load(Ordering::Acquire),
        MemoryPressureLevel::Background as u8
    );
    assert_eq!(
        plugin_level.load(Ordering::Acquire),
        MemoryPressureLevel::Background as u8
    );
}

/// A [`ReactiveWebApp`] whose one job (armed by any dispatched batch) runs `DELAY_MS` after the
/// frame that arms it, the way a surface-local gesture engine's double-tap window does.
struct ClockWebApp {
    inner: ReactiveWebApp,
    job: Option<Option<u64>>,
    pending_capture: Rc<Cell<bool>>,
    ticks: Arc<AtomicU32>,
    fired: Arc<Mutex<Vec<u64>>>,
}

const DELAY_MS: u64 = 300;

impl WebSessionApp for ClockWebApp {
    fn register_web_systems(&self, backend: &mut WebBackend) {
        self.inner.register_web_systems(backend);
    }
    fn commit_to_timed(&mut self, frame_id: FrameId, backend: &mut WebBackend) -> Result<(u64, nativeview_engine::BackendApplyStats), BackendError> {
        self.inner.commit_to_timed(frame_id, backend)
    }
    fn store(&self) -> &NodeStore {
        WebSessionApp::store(&self.inner)
    }
    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        WebSessionApp::poll_work(&mut self.inner, waker)
    }
    fn dispatch_events(&mut self, _events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        self.job = Some(None);
        false
    }
    fn take_answer(&mut self) -> AppAnswer {
        AppAnswer::default()
    }
    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest)) {
        if self.pending_capture.take() {
            sink(nativeview_engine::tracker::PointerCaptureRequest { capture: true, ..Default::default() });
        }
    }
    fn tick(&mut self, now_ms: u64) -> bool {
        self.pending_capture.set(true);
        self.ticks.fetch_add(1, Ordering::AcqRel);
        match self.job {
            Some(None) => {
                self.job = Some(Some(now_ms + DELAY_MS));
                false
            }
            Some(Some(at)) if now_ms >= at => {
                self.job = None;
                self.fired.lock().expect("fired").push(now_ms);
                true
            }
            _ => false,
        }
    }
    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        match self.job {
            None => TickDemand::Idle,
            Some(None) => TickDemand::NextFrame,
            Some(Some(at)) => TickDemand::AfterMs(at.saturating_sub(now_ms) as u32).normalize(),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[test]
fn web_app_session_ticks_the_app_only_on_the_frames_it_asked_for() {
    let ticks = Arc::new(AtomicU32::new(0));
    let fired = Arc::new(Mutex::new(Vec::new()));
    let pending_capture = Rc::new(Cell::new(false));
    let app = ClockWebApp {
        inner: ReactiveWebApp::from_surface(ReactiveSurface::new(SurfaceId::ROOT, || ()), |_| {}),
        job: None,
        pending_capture: Rc::clone(&pending_capture),
        ticks: Arc::clone(&ticks),
        fired: Arc::clone(&fired),
    };
    let mut session = WebAppSession::with_app(SurfaceId::ROOT, Box::new(app), WebBackend::new(), Viewport::default());
    session.set_pacer(RafVsyncPacer::with_hooks(RafDriverHooks {
        on_raf: Box::new(|_| {}),
        on_timeout: Box::new(|_| {}),
    }));
    session.render_initial().unwrap();
    for now in [0, 16, 1_000] {
        assert_eq!(session.tick_at(now).unwrap().1, TickDemand::Idle, "{now}");
    }
    assert_eq!(ticks.load(Ordering::Acquire), 0, "an idle app is never ticked");
    assert!(!session.pacer().is_active());

    // A dispatch that arms a deadline starts the rAF loop.
    assert!(session.dispatch_keydown("a", false, false).unwrap().is_none());
    assert!(session.pacer().is_active());
    // The next frame arms it as a timeout; frames before it is due leave the app alone.
    assert_eq!(session.tick_at(1_016).unwrap().1, TickDemand::AfterMs(300));
    assert!(!pending_capture.get(), "tick left capture pending until another event");
    assert!(!session.pacer().is_active());
    assert_eq!(session.pacer().pending_timeout_ms(), Some(300));
    assert_eq!(session.tick_at(1_100).unwrap().1, TickDemand::AfterMs(216));
    assert_eq!(ticks.load(Ordering::Acquire), 1);
    let frame = session.frame_id();
    let (timing, demand) = session.tick_at(1_316).unwrap();
    assert_eq!(demand, TickDemand::Idle);
    assert_eq!(*fired.lock().unwrap(), [1_316]);
    assert!(timing.is_some() && session.frame_id() > frame, "a dirty app tick renders");
    assert!(!pending_capture.get(), "tick left capture pending until another event");
    assert_eq!(session.pacer().pending_timeout_ms(), None);
    for now in [2_000, 9_000] {
        assert_eq!(session.tick_at(now).unwrap().1, TickDemand::Idle);
    }
    assert_eq!(ticks.load(Ordering::Acquire), 2, "idle again: no more ticks");
}

#[test]
fn seed_reduced_motion_updates_app_first_then_live_and_late_tick_hooks() {
    struct OrderApp {
        inner: ReactiveWebApp,
        log: Arc<Mutex<Vec<&'static str>>>,
    }
    impl WebSessionApp for OrderApp {
        fn register_web_systems(&self, backend: &mut WebBackend) { self.inner.register_web_systems(backend); }
        fn commit_to_timed(&mut self, f: FrameId, b: &mut WebBackend) -> Result<(u64, nativeview_engine::BackendApplyStats), BackendError> {
            self.inner.commit_to_timed(f, b)
        }
        fn store(&self) -> &NodeStore { WebSessionApp::store(&self.inner) }
        fn store_mut(&mut self) -> Option<&mut NodeStore> { WebSessionApp::store_mut(&mut self.inner) }
        fn poll_work(&mut self, w: &core::task::Waker) -> bool { WebSessionApp::poll_work(&mut self.inner, w) }
        fn dispatch_events(&mut self, e: nativeview_abi::ValidatedEvents<'_>) -> bool { WebSessionApp::dispatch_events(&mut self.inner, e) }
        fn take_answer(&mut self) -> AppAnswer { WebSessionApp::take_answer(&mut self.inner) }
        fn set_reduced_motion(&mut self, reduced: bool) -> bool {
            self.log.lock().unwrap().push(if reduced { "app:true" } else { "app:false" });
            self.inner.set_reduced_motion(reduced)
        }
        fn as_any(&self) -> &dyn std::any::Any { self }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
    }

    struct MotionProbeHook {
        tag: &'static str,
        log: Arc<Mutex<Vec<&'static str>>>,
    }
    impl FrameTickHook for MotionProbeHook {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand { TickDemand::Idle }
        fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
            self.log.lock().unwrap().push(match (self.tag, reduced) {
                ("early", true) => "early:true",
                ("early", false) => "early:false",
                (_, true) => "late:true",
                (_, false) => "late:false",
            });
            TickDemand::NextFrame
        }
    }

    let log = Arc::new(Mutex::new(Vec::new()));
    let app = OrderApp {
        inner: ReactiveWebApp::from_surface(ReactiveSurface::new(SurfaceId::ROOT, || ()), |_| {}),
        log: Arc::clone(&log),
    };
    let mut session = WebAppSession::with_app(SurfaceId::ROOT, Box::new(app), WebBackend::new(), Viewport::default());
    session.set_pacer(RafVsyncPacer::with_hooks(RafDriverHooks {
        on_raf: Box::new(|_| {}),
        on_timeout: Box::new(|_| {}),
    }));
    let wakes = Arc::new(AtomicU32::new(0));
    let wakes_cb = Arc::clone(&wakes);
    session.set_tick_wake_callback(Some(Arc::new(move || { wakes_cb.fetch_add(1, Ordering::AcqRel); })));

    let _ = session.add_tick_hook(Box::new(MotionProbeHook { tag: "early", log: Arc::clone(&log) }));
    assert!(log.lock().unwrap().is_empty(), "starts false: no initial call");

    // App receives reduced_motion BEFORE tick hooks, pacer arms rAF, and wake fires.
    assert!(session.seed_reduced_motion(true));
    assert_eq!(*log.lock().unwrap(), ["app:true", "early:true"]);
    assert!(session.pacer().is_active());
    assert_eq!(wakes.load(Ordering::Acquire), 1);

    // Repeating the same value is a no-op for both app trait and hooks.
    assert!(!session.seed_reduced_motion(true));
    assert_eq!(*log.lock().unwrap(), ["app:true", "early:true", "app:true"]);

    // Drain tick back to idle, then register a late hook: FrameTickRegistry seeds it.
    let (_, d) = session.tick_at(16).unwrap();
    assert_eq!(d, TickDemand::Idle);
    assert!(!session.pacer().is_active());
    let _ = session.add_tick_hook(Box::new(MotionProbeHook { tag: "late", log: Arc::clone(&log) }));
    assert_eq!(*log.lock().unwrap(), ["app:true", "early:true", "app:true", "late:true"]);
    assert!(session.pacer().is_active());

    // Turning reduced motion off updates app first, then both early and late hooks.
    let _ = session.tick_at(32).unwrap();
    log.lock().unwrap().clear();
    assert!(session.seed_reduced_motion(false));
    assert_eq!(*log.lock().unwrap(), ["app:false", "early:false", "late:false"]);
    assert!(session.pacer().is_active());
}
