//! A `ReactiveSurface` whose store a `LaidOutScene` lays out and hit-tests, exactly as a host
//! drives them: raw samples resolve against the scene (with the Stage 2 engine installed or
//! not), and the resolved batch dispatches to the surface.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NV_POINTER_TYPE_TOUCH,
    NodeId, NvTrackpadPhase, RawPointerInput, RawTrackpadInput, TimestampUs,
};
use nativeview_engine::Viewport;
use nativeview_engine::tracker::PointerCaptureRequests;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::Length;
use nativeview_tables::tables::{Interaction, Layout, Position, TouchAction, core_realization_order};
use nativeview_view::{Modifier, ReactiveSurface, View, table_fn};

pub use super::super::fixture::{Cancel, Down, Move, S, Up};

/// Which engine recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// `install_gestures` on the scene.
    Two,
    /// No engine in the scene: the surface recognizes.
    Three,
}

pub const BOTH: [Stage; 2] = [Stage::Two, Stage::Three];

/// A shared record of callback calls.
pub type Log = Rc<RefCell<Vec<String>>>;

pub fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

pub fn push(log: &Log, s: impl Into<String>) {
    log.borrow_mut().push(s.into());
}

pub fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// Places the node absolutely and records its id in `slot`.
pub fn place(slot: &Rc<Cell<NodeId>>, x: f32, y: f32, w: f32, h: f32) -> impl Modifier + use<> {
    let slot = Rc::clone(slot);
    table_fn(move |tx, n| {
        slot.set(n);
        tx.edit::<Layout>(n)
            .position(Position::Absolute)
            .inset_left(Length::points(x))
            .inset_top(Length::points(y))
            .width(Length::points(w))
            .height(Length::points(h));
    })
}

pub fn id_slot() -> Rc<Cell<NodeId>> {
    Rc::new(Cell::new(NodeId::NULL))
}

pub struct ViewFx {
    pub surface: ReactiveSurface,
    pub scene: LaidOutScene<TaffyStoreLayout>,
    raw: EventBatchBuf,
    pub out: EventBatchBuf,
    frame: u64,
}

impl ViewFx {
    pub fn new<V: View + 'static>(stage: Stage, root: impl FnOnce() -> V + 'static) -> Self {
        let mut surface = ReactiveSurface::new(S, root);
        surface
            .store_mut()
            .set_realization_order(core_realization_order());
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        });
        if stage == Stage::Two {
            let _ = nativeview_gestures::install_gestures(&mut scene);
        }
        let mut f = Self {
            surface,
            scene,
            raw: EventBatchBuf::with_capacity(1, 0),
            out: EventBatchBuf::with_capacity(64, 2048),
            frame: 0,
        };
        f.reconcile();
        f
    }

    /// Reconciles the surface and commits its changes to the scene.
    pub fn reconcile(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
        self.scene
            .commit_frame(self.surface.store(), self.surface.last_changes());
    }

    /// Dispatches the resolved batch to the surface (no reconcile: the zero-alloc guard measures
    /// exactly this).
    /// Dispatches the resolved events; `true` when the surface reports the batch handled.
    pub fn dispatch(&mut self) -> bool {
        let out = std::mem::take(&mut self.out);
        let handled = self.surface.dispatch_events(out.as_validated());
        self.out = out;
        handled
    }

    /// Hands the captures that the app asked for to the scene, as hosts do after every batch.
    pub fn apply_captures(&mut self) {
        let requests = PointerCaptureRequests::collect(|sink| self.surface.drain_pointer_capture_requests(sink));
        for request in requests.as_slice() {
            let _is_down = self.scene.request_pointer_capture(self.surface.store(), *request);
        }
    }

    fn deliver(&mut self) {
        let _ = self.dispatch();
        self.apply_captures();
        self.reconcile();
    }

    pub fn resolve_touch(&mut self, kind: InteractionEvent, id: u32, ms: u64, x: f32, y: f32) {
        self.resolve(NV_POINTER_TYPE_TOUCH, kind, id, ms, x, y);
    }

    pub fn resolve(&mut self, pointer_type: u8, kind: InteractionEvent, id: u32, ms: u64, x: f32, y: f32) {
        let buttons = u16::from(!matches!(kind, Up | Cancel));
        self.raw.clear();
        self.out.clear();
        self.raw.push_pointer_raw(RawPointerInput {
            surface: S,
            timestamp: TimestampUs(ms * 1_000),
            event: kind,
            x,
            y,
            pointer_id: id,
            buttons,
            pointer_type,
            flags: EventFlags::EMPTY,
        });
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        let _ = self
            .scene
            .resolve_pointer(self.surface.store(), &ev, &mut self.out);
    }

    /// One touch sample, then a frame when the scene asks for one (as hosts run their frame
    /// loop: deadlines arm on the frame after the sample that set them).
    pub fn touch(&mut self, kind: InteractionEvent, id: u32, ms: u64, x: f32, y: f32) {
        self.resolve_touch(kind, id, ms, x, y);
        self.deliver();
        self.frame_if_due(ms);
    }

    pub fn frame_if_due(&mut self, ms: u64) {
        if !self.scene.gesture_demand(ms).is_idle() || !self.surface.tick_demand(ms).is_idle() {
            self.tick(ms);
        }
    }

    /// Touch `id` drags from `from` to `to` in `steps` moves, 16 ms apart; returns the end time.
    pub fn drag(&mut self, id: u32, ms: u64, from: [f32; 2], to: [f32; 2], steps: u32) -> u64 {
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            self.touch(
                Move,
                id,
                ms + u64::from(s) * 16,
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            );
        }
        ms + u64::from(steps) * 16
    }

    /// A frame at `ms`: the scene's deadlines (Stage 2) and the surface's (Stage 3), as a
    /// runtime host's `tick_ex` runs both.
    pub fn tick(&mut self, ms: u64) {
        self.out.clear();
        let _ = self
            .scene
            .tick_gestures(self.surface.store(), S, ms, &mut self.out);
        self.dispatch();
        let _ = self.surface.tick(ms);
        self.reconcile();
    }

    /// Touch `id` rests at `at` until `ms` (an unmoved sample, then a frame).
    pub fn hold(&mut self, id: u32, ms: u64, at: [f32; 2]) {
        self.touch(Move, id, ms, at[0], at[1]);
        self.tick(ms);
    }

    pub fn trackpad(&mut self, kind: InteractionEvent, ms: u64, at: [f32; 2], delta: f32, phase: NvTrackpadPhase) {
        self.raw.clear();
        self.out.clear();
        self.raw
            .try_push_trackpad_raw(
                kind,
                RawTrackpadInput {
                    surface: S,
                    timestamp: TimestampUs(ms * 1_000),
                    x: at[0],
                    y: at[1],
                    delta,
                    phase,
                    flags: EventFlags::EMPTY,
                },
            )
            .expect("valid trackpad sample");
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        let _ = self.scene.resolve_trackpad(
            self.surface.store(),
            &ev,
            EventSet::EMPTY,
            &mut self.out,
        );
        self.deliver();
    }

    pub fn touch_action(&self, node: NodeId) -> TouchAction {
        self.surface
            .store()
            .try_row::<Interaction>(node)
            .map_or(TouchAction::AUTO, |r| r.touch_action())
    }
}
