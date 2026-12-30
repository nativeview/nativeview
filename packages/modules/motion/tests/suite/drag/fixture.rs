//! A `ReactiveSurface` laid out by a scene that runs the gesture engine, and a draggable card on
//! it, driven by raw touch samples like a host.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent::{PointerCancel as Cancel, PointerMove as Move, PointerUp as Up};
use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, RawPointerInput, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::Viewport;
use nativeview_gestures::install_gestures;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_motion::value::{MotionChannel, MotionValue};
use nativeview_motion::{DragConfig, MotionValues, NodeMotionExt, SpringSpec};
use nativeview_reactive::{current_scope_id, ScopeId, Signal};
use nativeview_store::Length;
use nativeview_tables::tables::{core_realization_order, Layout, Position};
use nativeview_view::{table_fn, Modifier, Node, ReactiveSurface, Show, View};

const S: SurfaceId = SurfaceId::new(1, 0);

/// A `ReactiveSurface` whose store a `LaidOutScene` (with the gesture engine) lays out.
pub struct Fx {
    pub surface: ReactiveSurface,
    scene: LaidOutScene<TaffyStoreLayout>,
    raw: EventBatchBuf,
    out: EventBatchBuf,
    frame: u64,
}

impl Fx {
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        let mut surface = ReactiveSurface::new(S, root);
        surface.store_mut().set_realization_order(core_realization_order());
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
        let _ = install_gestures(&mut scene);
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

    pub fn reconcile(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
        self.scene.commit_frame(self.surface.store(), self.surface.last_changes());
    }

    pub fn resolve(&mut self, finger: u32, kind: InteractionEvent, ms: u64, x: f32, y: f32) {
        self.raw.clear();
        self.out.clear();
        self.raw.push_pointer_raw(RawPointerInput {
            surface: S,
            timestamp: TimestampUs(ms * 1_000),
            event: kind,
            x,
            y,
            pointer_id: finger,
            buttons: u16::from(!matches!(kind, Up | Cancel)),
            pointer_type: NV_POINTER_TYPE_TOUCH,
            flags: EventFlags::EMPTY,
        });
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        let _ = self.scene.resolve_pointer(self.surface.store(), &ev, &mut self.out);
    }

    pub fn dispatch(&mut self) {
        let out = std::mem::take(&mut self.out);
        let _ = self.surface.dispatch_events(out.as_validated());
        self.out = out;
    }

    /// One sample of the first finger.
    pub fn touch(&mut self, kind: InteractionEvent, ms: u64, x: f32, y: f32) {
        self.finger(1, kind, ms, x, y);
    }

    /// One sample of `finger`.
    pub fn finger(&mut self, finger: u32, kind: InteractionEvent, ms: u64, x: f32, y: f32) {
        self.resolve(finger, kind, ms, x, y);
        self.dispatch();
        self.reconcile();
    }

    /// Drags from `from` to `to` in `steps` moves 16 ms apart; returns the end time.
    pub fn drag(&mut self, ms: u64, from: [f32; 2], to: [f32; 2], steps: u32) -> u64 {
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let at = [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t];
            self.touch(Move, ms + u64::from(s) * 16, at[0], at[1]);
        }
        ms + u64::from(steps) * 16
    }
}

/// A box at `[x, y, width, height]` in its parent.
pub fn boxed([x, y, w, h]: [f32; 4]) -> impl Modifier {
    table_fn(move |tx, n| {
        tx.edit::<Layout>(n)
            .position(Position::Absolute)
            .inset_left(Length::points(x))
            .inset_top(Length::points(y))
            .width(Length::points(w))
            .height(Length::points(h));
    })
}

pub fn bound(values: MotionValues, node: NodeId) -> Vec<(MotionChannel, u32)> {
    values.with_arena_ref(|a| a.bindings_of(node).iter().map(|b| (b.channel, b.value)).collect())
}

pub struct Card {
    pub fx: Fx,
    pub values: MotionValues,
    pub x: MotionValue<f32>,
    pub y: MotionValue<f32>,
    pub node: NodeId,
    pub shown: Signal<bool>,
}

pub fn card(config: DragConfig) -> Card {
    card_with(move |node, x, y| node.drag(config.clone(), x, y)).0
}

/// A card whose node `make` decorates; also returns the scope that owns the node.
pub fn card_with(make: impl Fn(Node, MotionValue<f32>, MotionValue<f32>) -> Node + 'static) -> (Card, ScopeId) {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let slot = Rc::new(Cell::new(NodeId::NULL));
    let shown = Rc::new(Cell::new(None));
    let scope = Rc::new(Cell::new(None));
    let (s, sh, sc) = (Rc::clone(&slot), Rc::clone(&shown), Rc::clone(&scope));
    let make = Rc::new(make);
    let fx = Fx::new(move || {
        let visible = Signal::new(true);
        sh.set(Some(visible));
        let (s, sc, make) = (Rc::clone(&s), Rc::clone(&sc), Rc::clone(&make));
        Node::new().child(Show::new(visible, move || {
            sc.set(Some(current_scope_id()));
            let slot = Rc::clone(&s);
            let node = Node::new()
                .with(boxed([0.0, 0.0, 600.0, 200.0]))
                .with(table_fn(move |_, n| slot.set(n)))
                .spring_transition(SpringSpec::snappy());
            make(node, x, y).motion_opacity(values.create(1.0))
        }))
    });
    let node = slot.get();
    let card = Card { fx, values, x, y, node, shown: shown.get().expect("mounted") };
    (card, scope.get().expect("scope"))
}
