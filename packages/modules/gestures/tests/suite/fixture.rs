//! The scene every case runs in.
//!
//! ```text
//! root 800×600
//! ├─ list    (0,0)     300×600  vertical scroll (content 1000 tall)
//! │  ├─ row  (0,0)     300×100
//! │  └─ filler (0,900) 300×100
//! ├─ canvas  (400,0)   400×300
//! └─ outer   (400,300) 400×300
//!    └─ inner (450,350) 200×200
//! ```
//!
//! None of the gesture nodes carries interaction listeners: the engine finds them through the
//! painted node of each down.

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH, NodeId, NvTrackpadPhase, RawPointerInput,
    RawTrackpadInput, ScrollEvent, SurfaceId, TimestampUs,
};
use nativeview_engine::Viewport;
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{
    GestureCommandQueue, GestureEngineState, GestureEvent, GestureHost, GestureSpec,
    GestureTableValue, NodeGestures, install_gestures,
};
use nativeview_layout::{LaidOutScene, PointerResolution, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    Interaction, Layout, Position, Scroll, ScrollAxes, TouchAction, core_realization_order,
};

pub const S: SurfaceId = SurfaceId::new(1, 0);
pub use InteractionEvent::{
    PointerCancel as Cancel, PointerDown as Down, PointerMove as Move, PointerUp as Up,
};
pub use nativeview_abi::NvGesturePhase as P;

/// The device half of a raw pointer sample.
#[derive(Debug, Clone, Copy)]
pub struct Device {
    pub ty: u8,
    pub id: u32,
    pub buttons: u16,
    pub flags: EventFlags,
}

pub struct Fx {
    pub store: NodeStore,
    pub scene: LaidOutScene<TaffyStoreLayout>,
    pub commands: GestureCommandQueue,
    pub list: NodeId,
    pub row: NodeId,
    pub canvas: NodeId,
    pub outer: NodeId,
    pub inner: NodeId,
    pub out: EventBatchBuf,
    raw: EventBatchBuf,
    /// Every gesture event since the last [`Fx::take`].
    pub log: Vec<(NodeId, u16, GestureEvent)>,
    /// Every app pointer event (`(kind, node)`) since the last [`Fx::take`].
    pub app: Vec<(InteractionEvent, NodeId)>,
}

fn boxed(tx: &mut nativeview_store::Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    id
}

impl Fx {
    pub fn new() -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        let list = boxed(&mut tx, 0.0, 0.0, 300.0, 600.0);
        tx.edit::<Scroll>(list)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::default().with(ScrollEvent::Scroll));
        let row = boxed(&mut tx, 0.0, 0.0, 300.0, 100.0);
        // The app listens to the row's pointer events (to observe takeovers).
        let app = [Down, Move, Up, Cancel, InteractionEvent::Press]
            .into_iter()
            .fold(EventSet::default(), EventSet::with);
        tx.edit::<Interaction>(row).listeners(app);
        let filler = boxed(&mut tx, 0.0, 900.0, 300.0, 100.0);
        tx.set_children(list, &[row, filler]);
        let canvas = boxed(&mut tx, 400.0, 0.0, 400.0, 300.0);
        let outer = boxed(&mut tx, 400.0, 300.0, 400.0, 300.0);
        let inner = boxed(&mut tx, 50.0, 50.0, 200.0, 200.0);
        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[list, canvas, outer]);
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        });
        scene.commit_frame(&store, &changes);
        let commands = install_gestures(&mut scene);
        Self {
            store,
            scene,
            commands,
            list,
            row,
            canvas,
            outer,
            inner,
            out: EventBatchBuf::with_capacity(64, 1024),
            raw: EventBatchBuf::with_capacity(1, 0),
            log: Vec::with_capacity(256),
            app: Vec::with_capacity(256),
        }
    }

    /// Attaches `g` to `node` (its touch-action derived from the gestures, as the view layer
    /// does).
    pub fn set(&mut self, node: NodeId, g: NodeGestures) -> GestureTableValue {
        let c = g.compile().expect("gestures compile");
        let mut tx = self.store.tx();
        c.write(&mut tx, node);
        tx.edit::<Interaction>(node)
            .touch_action(nativeview_gestures::derived_touch_action(c.flags));
        tx.commit_into(&mut ChangeSet::default());
        c
    }

    /// [`Self::set`] of one default-priority gesture.
    pub fn one(&mut self, node: NodeId, g: impl Into<GestureSpec>) -> GestureTableValue {
        self.set(node, NodeGestures::new().gesture(g))
    }

    /// Keeps `touch-action` at `auto` (a node that lets the core scroll freely).
    pub fn touch_action(&mut self, node: NodeId, ta: TouchAction) {
        let mut tx = self.store.tx();
        tx.edit::<Interaction>(node).touch_action(ta);
        tx.commit_into(&mut ChangeSet::default());
    }

    fn record(&mut self) {
        for ev in self.out.as_validated().iter() {
            if let Some(g) = GestureEvent::decode(&ev) {
                self.log
                    .push((ev.node(), ev.gesture_slot().unwrap_or(u16::MAX), g));
            } else if let Some(k) = ev.interaction() {
                self.app.push((k, ev.node()));
            }
        }
    }

    pub fn raw_sample(
        &mut self,
        kind: InteractionEvent,
        d: Device,
        ms: u64,
        [x, y]: [f32; 2],
    ) -> PointerResolution {
        self.raw.clear();
        self.out.clear();
        let input = RawPointerInput {
            surface: S,
            timestamp: TimestampUs(ms * 1_000),
            event: kind,
            x,
            y,
            pointer_id: d.id,
            buttons: d.buttons,
            pointer_type: d.ty,
            flags: d.flags,
        };
        self.raw.push_pointer_raw(input);
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        let r = self
            .scene
            .resolve_pointer(&self.store, &ev, &mut self.out)
            .expect("raw pointer sample");
        self.record();
        r
    }

    /// Touch contact `id`.
    pub fn touch(
        &mut self,
        kind: InteractionEvent,
        id: u32,
        ms: u64,
        x: f32,
        y: f32,
    ) -> PointerResolution {
        let buttons = u16::from(!matches!(kind, Up | Cancel));
        self.raw_sample(
            kind,
            Device {
                ty: NV_POINTER_TYPE_TOUCH,
                id,
                buttons,
                flags: EventFlags::EMPTY,
            },
            ms,
            [x, y],
        )
    }

    /// The mouse with `button` (W3C index).
    pub fn mouse(
        &mut self,
        kind: InteractionEvent,
        button: u8,
        ms: u64,
        x: f32,
        y: f32,
    ) -> PointerResolution {
        let buttons = if matches!(kind, Up) { 0 } else { 1 << button };
        self.raw_sample(
            kind,
            Device {
                ty: NV_POINTER_TYPE_MOUSE,
                id: 1,
                buttons,
                flags: EventFlags::EMPTY.with_pointer_button(button),
            },
            ms,
            [x, y],
        )
    }

    /// Pen contact `id`.
    pub fn pen(
        &mut self,
        kind: InteractionEvent,
        id: u32,
        ms: u64,
        x: f32,
        y: f32,
    ) -> PointerResolution {
        let buttons = u16::from(!matches!(kind, Up | Cancel));
        self.raw_sample(
            kind,
            Device {
                ty: NV_POINTER_TYPE_PEN,
                id,
                buttons,
                flags: EventFlags::EMPTY,
            },
            ms,
            [x, y],
        )
    }

    /// One drag of touch `id` from `from` to `to` in `steps` moves, 16 ms apart.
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

    pub fn trackpad(
        &mut self,
        kind: InteractionEvent,
        ms: u64,
        x: f32,
        y: f32,
        delta: f32,
        phase: NvTrackpadPhase,
    ) -> Option<PointerResolution> {
        self.raw.clear();
        self.out.clear();
        let input = RawTrackpadInput {
            surface: S,
            timestamp: TimestampUs(ms * 1_000),
            x,
            y,
            delta,
            phase,
            flags: EventFlags::EMPTY,
        };
        self.raw
            .try_push_trackpad_raw(kind, input)
            .expect("valid trackpad sample");
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        let r = self
            .scene
            .resolve_trackpad(&self.store, &ev, EventSet::EMPTY, &mut self.out);
        self.record();
        r
    }

    /// One frame at frame-clock `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> PointerResolution {
        self.out.clear();
        let r = self
            .scene
            .tick_gestures(&self.store, S, now_ms, &mut self.out);
        self.record();
        r
    }

    /// Takes the recorded gesture events.
    pub fn take(&mut self) -> Vec<(NodeId, u16, GestureEvent)> {
        self.app.clear();
        std::mem::take(&mut self.log)
    }

    /// `(slot, phase)` of the recorded events of `node`, then clears the log.
    pub fn phases(&mut self, node: NodeId) -> Vec<(u16, P)> {
        self.take()
            .into_iter()
            .filter(|(n, ..)| *n == node)
            .map(|(_, s, e)| (s, e.common().phase))
            .collect()
    }

    /// Phases the app saw for `node`.
    pub fn app_kinds(&self, node: NodeId) -> Vec<InteractionEvent> {
        self.app
            .iter()
            .filter(|(_, n)| *n == node)
            .map(|(k, _)| *k)
            .collect()
    }

    pub fn scroll_y(&self) -> f32 {
        self.scene.scroll_offset(self.list).1
    }
}

/// What a [`Direct`] host was asked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Requests {
    pub cancel_scroll: u32,
    pub cancel_menu: u32,
    pub take_over: u32,
}

/// A host without a scene: the hit is set per sample.
pub struct TestHost<'a> {
    pub store: &'a NodeStore,
    pub hit: Option<NodeId>,
    pub scroll_pending: bool,
    pub viewport: [f32; 2],
    pub requests: &'a mut Requests,
}

impl GestureHost for TestHost<'_> {
    fn store(&self) -> &NodeStore {
        self.store
    }
    fn surface(&self) -> SurfaceId {
        S
    }
    fn hit(&self) -> Option<NodeId> {
        self.hit
    }
    fn viewport(&self) -> [f32; 2] {
        self.viewport
    }
    fn scroll_pending(&self, _key: PointerKey) -> bool {
        self.scroll_pending
    }
    fn cancel_scroll(&mut self) {
        self.requests.cancel_scroll += 1;
    }
    fn cancel_context_menu(&mut self, _key: PointerKey) {
        self.requests.cancel_menu += 1;
    }
    fn take_over(&mut self, _key: PointerKey, _node: NodeId, _ts: TimestampUs) {
        self.requests.take_over += 1;
    }
}

/// A [`GestureEngineState`] driven directly (the path a web host takes), over a flat store:
/// `a` and `b` are root children, `child` is inside `a`.
pub struct Direct {
    pub engine: GestureEngineState,
    pub store: NodeStore,
    pub a: NodeId,
    pub b: NodeId,
    pub child: NodeId,
    pub out: EventBatchBuf,
    pub requests: Requests,
    pub scroll_pending: bool,
    /// The surface size the host reports.
    pub viewport: [f32; 2],
    pub log: Vec<(NodeId, u16, GestureEvent)>,
}

impl Direct {
    pub fn new() -> Self {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let (a, b, child) = (tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.set_children(a, &[child]);
        tx.commit_into(&mut ChangeSet::default());
        Self {
            engine: GestureEngineState::new(),
            store,
            a,
            b,
            child,
            out: EventBatchBuf::with_capacity(64, 1024),
            requests: Requests::default(),
            scroll_pending: false,
            viewport: [800.0, 600.0],
            log: Vec::with_capacity(256),
        }
    }

    pub fn set(&mut self, node: NodeId, g: NodeGestures) {
        let c = g.compile().expect("gestures compile");
        let mut tx = self.store.tx();
        c.write(&mut tx, node);
        tx.commit_into(&mut ChangeSet::default());
    }

    pub fn remove(&mut self, node: NodeId) {
        let mut tx = self.store.tx();
        tx.remove(node);
        tx.commit_into(&mut ChangeSet::default());
    }

    fn record(&mut self) {
        for ev in self.out.as_validated().iter() {
            if let Some(g) = GestureEvent::decode(&ev) {
                self.log
                    .push((ev.node(), ev.gesture_slot().unwrap_or(u16::MAX), g));
            }
        }
    }

    pub fn sample(
        &mut self,
        phase: PointerPhase,
        kind: PointerType,
        id: u32,
        ms: u64,
        at: [f32; 2],
        hit: Option<NodeId>,
    ) {
        let s = PointerSample {
            key: PointerKey::new(kind, id),
            phase,
            button: 0,
            buttons: u16::from(matches!(phase, PointerPhase::Down | PointerPhase::Move)),
            x: at[0],
            y: at[1],
            primary: id == 0,
            modifiers: EventFlags::EMPTY,
            timestamp: TimestampUs(ms * 1_000),
            ext: None,
        };
        self.out.clear();
        let mut host = TestHost {
            store: &self.store,
            hit,
            scroll_pending: self.scroll_pending,
            viewport: self.viewport,
            requests: &mut self.requests,
        };
        self.engine.on_pointer(&mut host, &s, &mut self.out);
        self.record();
    }

    pub fn touch(&mut self, phase: PointerPhase, id: u32, ms: u64, at: [f32; 2], hit: NodeId) {
        self.sample(phase, PointerType::Touch, id, ms, at, Some(hit));
    }

    pub fn tick(&mut self, now_ms: u64) {
        self.out.clear();
        let mut host = TestHost {
            store: &self.store,
            hit: None,
            scroll_pending: false,
            viewport: self.viewport,
            requests: &mut self.requests,
        };
        self.engine.tick(&mut host, now_ms, &mut self.out);
        self.record();
    }

    pub fn phases(&mut self, node: NodeId) -> Vec<(u16, P)> {
        std::mem::take(&mut self.log)
            .into_iter()
            .filter(|(n, ..)| *n == node)
            .map(|(_, s, e)| (s, e.common().phase))
            .collect()
    }
}
