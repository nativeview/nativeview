//! [`use_frame_loop`]: a step that runs once per frame while there is something to move.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{Key64, SurfaceId};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, current_surface_waker, is_scope_active, on_activate,
    on_cleanup, ScopeId,
};
use nativeview_store::NodeStore;

use crate::context::with_mount_cx;
use crate::ViewFrameTick;

const TICK_KEY: u64 = Key64::of("nv.view.frame_loop").0;

/// Longest step of one frame, so motion continues where it was after a stalled frame.
const MAX_STEP_MS: u64 = 100;

struct Loop {
    scope: ScopeId,
    step: RefCell<Box<dyn FnMut(f32) -> bool>>,
    running: Cell<bool>,
    /// Whether the surface has this loop in its list.
    listed: Cell<bool>,
    /// Frame time of the last step; `None` until the first frame after a start or a pause.
    last_ms: Cell<Option<u64>>,
    surface: RefCell<Option<Rc<Loops>>>,
}

impl Loop {
    /// Runs the step of one frame and returns whether the loop goes on.
    fn frame(&self, now_ms: u64) -> bool {
        if self.running.get() && !is_scope_active(self.scope) {
            self.last_ms.set(None);
        } else if self.running.get() {
            let elapsed = self.last_ms.replace(Some(now_ms)).map_or(0, |last| now_ms.saturating_sub(last));
            // The step may start the loop itself, whatever it returns.
            self.running.set(false);
            if (self.step.borrow_mut())(elapsed.min(MAX_STEP_MS) as f32 / 1_000.0) {
                self.running.set(true);
            }
        }
        // A step can also end the scope it runs in.
        let goes_on = self.running.get() && self.surface.borrow().is_some();
        self.listed.set(goes_on);
        goes_on
    }
}

/// The running loops of one surface.
#[derive(Default)]
struct Loops(RefCell<Vec<Rc<Loop>>>);

impl Loops {
    fn add(&self, l: &Rc<Loop>) {
        if !l.listed.replace(true) {
            self.0.borrow_mut().push(Rc::clone(l));
        }
        current_surface_waker().wake();
    }
}

struct LoopsTick(Rc<Loops>);

impl ViewFrameTick for LoopsTick {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, now_ms: u64) -> bool {
        // The list is not borrowed while steps run, so they can start other loops.
        let mut running = self.0.0.take();
        let ran = running.iter().any(|l| is_scope_active(l.scope));
        running.retain(|l| l.frame(now_ms));
        let mut added = self.0.0.replace(running);
        self.0.0.borrow_mut().append(&mut added);
        ran
    }

    fn demand(&self, _now_ms: u64) -> TickDemand {
        if self.0.0.borrow().iter().any(|l| l.running.get() && is_scope_active(l.scope)) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }
}

/// Handle of [`use_frame_loop`].
#[derive(Clone)]
pub struct FrameLoop(Rc<Loop>);

impl FrameLoop {
    /// Runs the step from the next frame on, until it returns `false` or [`Self::stop`]. A running
    /// loop keeps its clock. Returns `false` when no surface drives frames yet (a loop started
    /// before its view is mounted begins with the mount).
    pub fn start(&self) -> bool {
        if !self.0.running.replace(true) && !self.0.listed.get() {
            self.0.last_ms.set(None);
        }
        let surface = self.0.surface.borrow();
        if let Some(loops) = surface.as_ref() {
            loops.add(&self.0);
        }
        surface.is_some()
    }

    /// Stops the loop. The next [`Self::start`] begins with a step of zero seconds.
    pub fn stop(&self) {
        self.0.running.set(false);
        self.0.last_ms.set(None);
    }

    /// Whether the step runs again with the next frame.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.0.running.get()
    }
}

/// Runs `step` once per frame after [`FrameLoop::start`], until it returns `false`: for a
/// simulation, or anything else that computes its next state from the time that passed.
///
/// `step` gets the seconds since the last frame (`0.0` on the first one, at most `0.1` after a
/// stall) and usually sets signals. At rest nothing runs and no frame is asked for. The loop
/// pauses while its scope is suspended and ends with it.
///
/// ```rust
/// use nativeview_reactive::LocalSignal;
/// use nativeview_view::{use_frame_loop, ReactiveSurface, Text};
///
/// let _store = ReactiveSurface::render_to_store(|| {
///     let height = LocalSignal::new(100.0f32);
///     let fall = use_frame_loop(move |dt| {
///         height.set((height.peek() - 50.0 * dt).max(0.0));
///         height.peek() > 0.0
///     });
///     fall.start();
///     Text(move || format!("{:.0} m", height.get()))
/// });
/// ```
pub fn use_frame_loop(step: impl FnMut(f32) -> bool + 'static) -> FrameLoop {
    let scope = current_scope_id();
    let this = FrameLoop(Rc::new(Loop {
        scope,
        step: RefCell::new(Box::new(step)),
        running: Cell::new(false),
        listed: Cell::new(false),
        last_ms: Cell::new(None),
        surface: RefCell::new(None),
    }));

    let gone = this.clone();
    on_cleanup(move || {
        gone.stop();
        if let Some(loops) = gone.0.surface.take()
            && let Ok(mut list) = loops.0.try_borrow_mut()
        {
            list.retain(|l| !Rc::ptr_eq(l, &gone.0));
        }
    });
    let resumed = this.clone();
    on_activate(move || {
        // A paused loop asks for no frame, so the host has to ask again.
        if resumed.is_running() {
            current_surface_waker().wake();
        }
    });
    let mounted = this.clone();
    create_effect_with_payload_in_scope(scope, move |payload| {
        if mounted.0.surface.borrow().is_some() {
            return;
        }
        let _ = with_mount_cx(payload, |cx| {
            if let Some(loops) = cx.surface_state(TICK_KEY, Loops::default) {
                let ticked = Rc::clone(&loops);
                cx.ensure_frame_tick(TICK_KEY, move || Box::new(LoopsTick(ticked)));
                *mounted.0.surface.borrow_mut() = Some(loops);
            }
        });
        if mounted.is_running() {
            mounted.start();
        }
    });
    this
}
