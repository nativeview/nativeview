//! The attached app's share of the frame clock (`input/app_clock.rs`): the viewport reaches the
//! app as one root `LayoutEvent::Layout` per change (on attach, on `set_viewport`), and the app's
//! own scheduled work runs in `tick_ex` exactly on the frame its `tick_demand` asked for, with no
//! call while it is idle.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs, ValidatedEvents};
use nativeview_engine::Viewport;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, TickDemand};

const DELAY_MS: u64 = 300;

/// When the app's one scheduled job fires.
#[derive(Clone, Copy)]
enum Job {
    Idle,
    /// Armed on the next frame (like a gesture deadline set by a sample).
    Unarmed,
    At(u64),
}

#[derive(Default)]
struct Probe {
    layouts: Mutex<Vec<(f32, f32)>>,
    ticks: AtomicU32,
    fired: Mutex<Vec<u64>>,
}

struct ClockApp {
    probe: Arc<Probe>,
    job: Job,
}

impl ClockApp {
    fn new(probe: &Arc<Probe>) -> Box<Self> {
        Box::new(Self { probe: Arc::clone(probe), job: Job::Idle })
    }
}

impl RuntimeApp for ClockApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        AppFrame::Clean
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if ev.is_viewport() {
                self.probe.layouts.lock().expect("layouts").push((ev.width(), ev.height()));
            } else if ev.is_custom() && ev.custom_name() == "arm" {
                self.job = Job::Unarmed;
            }
        }
        false
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.probe.ticks.fetch_add(1, Ordering::Relaxed);
        match self.job {
            Job::Unarmed => {
                self.job = Job::At(now_ms + DELAY_MS);
                false
            }
            Job::At(t) if now_ms >= t => {
                self.job = Job::Idle;
                self.probe.fired.lock().expect("fired").push(now_ms);
                true
            }
            _ => false,
        }
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        match self.job {
            Job::Idle => TickDemand::Idle,
            Job::Unarmed => TickDemand::NextFrame,
            Job::At(t) => TickDemand::AfterMs(t.saturating_sub(now_ms) as u32).normalize(),
        }
    }
}

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 300.0, scale_factor: 1.0 }
}

fn arm() -> EventBatchBuf {
    let mut b = EventBatchBuf::new();
    b.push_custom(SurfaceId::ROOT, NodeId::NULL, TimestampUs(0), "arm", &[]);
    b
}

#[test]
fn the_viewport_reaches_the_app_once_per_change_and_again_on_attach() {
    let probe = Arc::new(Probe::default());
    let mut rt = RuntimeBuilder::new().viewport(viewport(400.0)).app(ClockApp::new(&probe)).build();
    assert!(probe.layouts.lock().unwrap().is_empty(), "delivered on the first frame");
    rt.tick_ex(0.016, 16).unwrap();
    rt.tick_ex(0.016, 32).unwrap();
    rt.set_viewport(viewport(400.0)).unwrap();
    rt.tick_ex(0.016, 48).unwrap();
    assert_eq!(*probe.layouts.lock().unwrap(), [(400.0, 300.0)]);
    rt.set_viewport(viewport(320.0)).unwrap();
    rt.tick_ex(0.016, 64).unwrap();
    assert_eq!(*probe.layouts.lock().unwrap(), [(400.0, 300.0), (320.0, 300.0)]);

    let next = Arc::new(Probe::default());
    rt.attach_app(ClockApp::new(&next)).unwrap();
    rt.tick_ex(0.016, 80).unwrap();
    assert_eq!(*next.layouts.lock().unwrap(), [(320.0, 300.0)], "a new app hears the viewport");
}

#[test]
fn the_app_ticks_only_on_the_frames_it_asked_for() {
    let probe = Arc::new(Probe::default());
    let mut rt = RuntimeBuilder::new().viewport(viewport(400.0)).app(ClockApp::new(&probe)).build();
    for now in [0, 16, 32, 1_000] {
        assert_eq!(rt.tick_ex(0.016, now).unwrap().demand, TickDemand::Idle, "{now}");
    }
    assert_eq!(probe.ticks.load(Ordering::Relaxed), 0, "an idle app is never ticked");

    let outcome = rt.dispatch_events_with_outcome(arm().as_validated()).unwrap();
    assert!(outcome.needs_tick(), "the dispatch asks the host for a frame");
    // The next frame arms the job; the frames before it is due do not tick the app.
    assert_eq!(rt.tick_ex(0.016, 1_016).unwrap().demand, TickDemand::AfterMs(300));
    assert_eq!(rt.tick_ex(0.016, 1_100).unwrap().demand, TickDemand::AfterMs(216));
    assert_eq!(rt.tick_ex(0.016, 1_315).unwrap().demand, TickDemand::AfterMs(1));
    assert_eq!(probe.ticks.load(Ordering::Relaxed), 1);
    assert_eq!(rt.tick_ex(0.016, 1_316).unwrap().demand, TickDemand::Idle);
    assert_eq!(*probe.fired.lock().unwrap(), [1_316]);
    assert_eq!(probe.ticks.load(Ordering::Relaxed), 2);

    // A dispatch between frames converts the app's relative demand against the last frame.
    rt.dispatch_events_with_outcome(arm().as_validated()).unwrap();
    rt.tick_ex(0.016, 2_000).unwrap();
    let mut b = EventBatchBuf::new();
    b.push_custom(SurfaceId::ROOT, NodeId::NULL, TimestampUs(0), "noop", &[]);
    rt.dispatch_events_with_outcome(b.as_validated()).unwrap();
    assert_eq!(rt.tick_ex(0.016, 2_299).unwrap().demand, TickDemand::AfterMs(1));
    rt.tick_ex(0.016, 2_300).unwrap();
    assert_eq!(*probe.fired.lock().unwrap(), [1_316, 2_300]);
    for now in [2_400, 5_000] {
        rt.tick_ex(0.016, now).unwrap();
    }
    assert_eq!(probe.ticks.load(Ordering::Relaxed), 4, "idle again: no more ticks");
}

/// An app that registers/arms a frame tick during its initial `render_frame` (e.g.
/// `SplashHandoff` arming a post-paint `ViewFrameTick` on mount with zero user input).
struct MountTickApp {
    mounted: bool,
    pending: bool,
    ticks: Arc<AtomicU32>,
}

impl RuntimeApp for MountTickApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.mounted {
            self.mounted = true;
            self.pending = true;
        }
        AppFrame::Clean
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn tick(&mut self, _now_ms: u64) -> bool {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        std::mem::take(&mut self.pending)
    }

    fn tick_demand(&self, _now_ms: u64) -> TickDemand {
        if self.pending { TickDemand::NextFrame } else { TickDemand::Idle }
    }
}

#[test]
fn render_armed_frame_tick_is_scheduled_without_input_dispatch() {
    let ticks = Arc::new(AtomicU32::new(0));
    let app = Box::new(MountTickApp {
        mounted: false,
        pending: false,
        ticks: Arc::clone(&ticks),
    });
    let mut rt = RuntimeBuilder::new().viewport(viewport(400.0)).app(app).build();

    // Frame 1 mounts the view, which arms a post-paint NextFrame tick without any input event.
    let frame1 = rt.tick_ex(0.016, 16).unwrap();
    assert_eq!(
        frame1.demand,
        TickDemand::NextFrame,
        "mount-armed ViewFrameTick must report NextFrame so hosts pump frame 2"
    );
    assert_eq!(ticks.load(Ordering::Relaxed), 0, "tick fires after frame 1 commits, not before");

    // Frame 2 runs the armed tick once and returns to Idle.
    let frame2 = rt.tick_ex(0.016, 32).unwrap();
    assert_eq!(ticks.load(Ordering::Relaxed), 1, "post-paint tick runs on frame 2");
    assert_eq!(frame2.demand, TickDemand::Idle, "returns to Idle once the one-shot tick completes");

    // Subsequent idle frames never tick again.
    for now in [48, 64, 500] {
        assert_eq!(rt.tick_ex(0.016, now).unwrap().demand, TickDemand::Idle);
    }
    assert_eq!(ticks.load(Ordering::Relaxed), 1);
}
