use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId, ValidatedEvents};
use nativeview_engine::Viewport;
use nativeview_store::Transaction;

use super::*;
use crate::DesktopHostError;

struct DummyApp;
impl DesktopApp for DummyApp {
    fn generation(&self) -> u64 { 1 }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool { false }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> { Ok(1) }
}

struct ScriptedHook {
    demand: Arc<AtomicU32>,
    ticks: Arc<AtomicU32>,
}

impl ScriptedHook {
    fn current(&self) -> TickDemand {
        match self.demand.load(Ordering::Acquire) {
            0 => TickDemand::Idle,
            1 => TickDemand::NextFrame,
            ms => TickDemand::AfterMs(ms),
        }
    }
}

impl FrameTickHook for ScriptedHook {
    fn demand(&self) -> TickDemand {
        self.current()
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.ticks.fetch_add(1, Ordering::AcqRel);
        self.current()
    }
}

#[test]
fn desktop_session_tick_hooks_drive_idle_next_frame_after_ms_and_waker() {
    let mut session = DesktopSession::new(
        DummyApp,
        SurfaceId::ROOT,
        Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    let demand_code = Arc::new(AtomicU32::new(0));
    let ticks = Arc::new(AtomicU32::new(0));
    let (id, waker) = session.add_tick_hook_with_priority(
        TickPriority::TIMER,
        Box::new(ScriptedHook {
            demand: Arc::clone(&demand_code),
            ticks: Arc::clone(&ticks),
        }),
    );

    assert_eq!(session.tick_demand_dt(0.016, 100, false), TickDemand::Idle);
    assert_eq!(ticks.load(Ordering::Acquire), 0);

    // Wake via SlotWaker and transition to AfterMs(250).
    demand_code.store(250, Ordering::Release);
    waker.wake();
    assert!(session.take_tick_wake_pending());
    assert_eq!(session.tick_demand_dt(0.016, 100, false), TickDemand::AfterMs(250));
    assert_eq!(ticks.load(Ordering::Acquire), 1);

    // Before deadline: does not re-tick, returns remaining AfterMs.
    assert_eq!(session.tick_demand_dt(0.016, 200, false), TickDemand::AfterMs(150));
    assert_eq!(ticks.load(Ordering::Acquire), 1);

    // At deadline (350ms): ticks and switches to NextFrame.
    demand_code.store(1, Ordering::Release);
    assert_eq!(session.tick_demand_dt(0.016, 350, false), TickDemand::NextFrame);
    assert_eq!(ticks.load(Ordering::Acquire), 2);

    // Remove hook -> back to Idle.
    assert!(session.remove_tick_hook(id));
    assert_eq!(session.tick_demand_dt(0.016, 366, false), TickDemand::Idle);
}

#[test]
fn desktop_session_initial_after_ms_wakes_and_non_mutating_after_ms_skips_rasterize() {
    let mut session = DesktopSession::new(
        DummyApp,
        SurfaceId::ROOT,
        Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    let demand_code = Arc::new(AtomicU32::new(100));
    let ticks = Arc::new(AtomicU32::new(0));
    let (_id, _waker) = session.add_tick_hook_with_priority(
        TickPriority::TIMER,
        Box::new(ScriptedHook {
            demand: Arc::clone(&demand_code),
            ticks: Arc::clone(&ticks),
        }),
    );
    // Initial AfterMs hook triggers wake bridge so the event loop arms its WaitUntil deadline.
    assert!(session.take_tick_wake_pending());
    // Deadline is anchored to monotonic now_ms (not 0), so immediate check reports AfterMs.
    assert!(matches!(session.next_tick_demand(), TickDemand::AfterMs(_)));

    // Non-mutating AfterMs hook tick with dt_s == 0.0 must not force a redundant rasterize.
    let now_ms = session.monotonic_now_ms() + 150;
    let frames_before = session.frame_counter;
    let dirty_before = session.pixel_buffer_dirty;
    assert_eq!(session.tick_demand_dt(0.0, now_ms, false), TickDemand::AfterMs(100));
    assert_eq!(ticks.load(Ordering::Acquire), 1);
    assert_eq!(session.frame_counter, frames_before);
    assert_eq!(session.pixel_buffer_dirty, dirty_before);
}

/// An app whose one job (armed by any dispatched batch) runs `DELAY_MS` after the frame
/// that arms it, the way a surface-local gesture engine's double-tap window does.
#[derive(Default)]
struct ClockApp {
    job: Option<Option<u64>>,
    pending_capture: bool,
    ticks: u32,
    fired: Vec<u64>,
}

const DELAY_MS: u64 = 300;

impl DesktopApp for ClockApp {
    fn generation(&self) -> u64 { 1 }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        self.job = Some(None);
        false
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> { Ok(1) }
    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest)) {
        if std::mem::take(&mut self.pending_capture) {
            sink(nativeview_engine::tracker::PointerCaptureRequest { capture: true, ..Default::default() });
        }
    }
    fn tick(&mut self, now_ms: u64) -> bool {
        self.pending_capture = true;
        self.ticks += 1;
        match self.job {
            Some(None) => {
                self.job = Some(Some(now_ms + DELAY_MS));
                false
            }
            Some(Some(at)) if now_ms >= at => {
                self.job = None;
                self.fired.push(now_ms);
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
}

fn arm(session: &mut DesktopSession<ClockApp>) {
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, nativeview_abi::NodeId::NULL, nativeview_abi::TimestampUs(0), "arm", &[]);
    let _ = session.dispatch_app_events(batch.as_validated());
}

#[test]
fn desktop_session_ticks_the_app_only_on_the_frames_it_asked_for() {
    let mut session = DesktopSession::new(
        ClockApp::default(),
        SurfaceId::ROOT,
        Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    for now in [0, 16, 1_000] {
        assert_eq!(session.tick_demand_dt(0.016, now, false), TickDemand::Idle, "{now}");
    }
    assert_eq!(session.app().ticks, 0, "an idle app is never ticked");
    let _ = session.take_tick_wake_pending();

    // A dispatch that arms a deadline wakes the host, which then asks for a frame.
    arm(&mut session);
    assert!(session.take_tick_wake_pending());
    assert_eq!(session.next_tick_demand_at(1_000), TickDemand::NextFrame);
    // The next frame arms it; the frames before it is due leave the app alone.
    assert_eq!(session.tick_demand_dt(0.016, 1_016, false), TickDemand::AfterMs(300));
    assert!(!session.app().pending_capture, "tick left capture pending until another event");
    assert_eq!(session.tick_demand_dt(0.016, 1_100, false), TickDemand::AfterMs(216));
    assert_eq!(session.tick_demand_dt(0.016, 1_315, false), TickDemand::AfterMs(1));
    assert_eq!(session.app().ticks, 1);
    let frames = session.frame_counter;
    assert_eq!(session.tick_demand_dt(0.016, 1_316, false), TickDemand::Idle);
    assert_eq!(session.app().fired, [1_316]);
    assert!(session.frame_counter > frames, "a dirty app tick renders");
    assert!(!session.app().pending_capture, "tick left capture pending until another event");

    // Re-dispatching while the same deadline stands neither moves it nor wakes the host again.
    arm(&mut session);
    assert!(session.take_tick_wake_pending());
    assert_eq!(session.tick_demand_dt(0.016, 2_000, false), TickDemand::AfterMs(300));
    arm(&mut session);
    assert!(session.take_tick_wake_pending(), "re-armed: the app asks for the next frame again");
    assert_eq!(session.tick_demand_dt(0.016, 2_100, false), TickDemand::AfterMs(300));
    assert_eq!(session.tick_demand_dt(0.016, 2_400, false), TickDemand::Idle);
    assert_eq!(session.app().fired, [1_316, 2_400]);
    let ticks = session.app().ticks;
    for now in [2_500, 9_000] {
        assert_eq!(session.tick_demand_dt(0.016, now, false), TickDemand::Idle);
    }
    assert_eq!(session.app().ticks, ticks, "idle again: no more ticks");
}

#[test]
fn desktop_session_dispatch_host_event_forwards_reduced_motion_to_live_and_late_tick_hooks() {
    use std::sync::Mutex;
    struct RmHook(Arc<Mutex<Vec<bool>>>);
    impl FrameTickHook for RmHook {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn tick(&mut self, _tx: &mut nativeview_store::Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
            self.0.lock().unwrap().push(reduced);
            TickDemand::NextFrame
        }
    }

    let mut session = DesktopSession::new(
        DummyApp,
        SurfaceId::ROOT,
        Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    let live = Arc::new(Mutex::new(Vec::new()));
    let _ = session.add_tick_hook(Box::new(RmHook(Arc::clone(&live))));
    let _ = session.take_tick_wake_pending();

    let make_rm = |rm: bool| crate::DesktopHostEvent::DirectEvent {
        service_id: nativeview_abi::HostServiceId(nativeview_abi::NV_SERVICE_WINDOW),
        event_id: nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION,
        flags: 0,
        payload: Vec::new(),
        reduce_animations: Some(rm),
        font_scale_x1000: None,
    };
    let _ = session.dispatch_host_event(&make_rm(true));
    assert_eq!(*live.lock().unwrap(), [true]);
    assert!(session.take_tick_wake_pending());

    let late = Arc::new(Mutex::new(Vec::new()));
    let _ = session.add_tick_hook(Box::new(RmHook(Arc::clone(&late))));
    assert_eq!(*late.lock().unwrap(), [true]);
    assert!(session.take_tick_wake_pending());

    let _ = session.dispatch_host_event(&make_rm(false));
    assert_eq!(*live.lock().unwrap(), [true, false]);
    assert_eq!(*late.lock().unwrap(), [true, false]);
}
