use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use nativeview_engine::VsyncPacer;
use nativeview_store::Transaction;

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
