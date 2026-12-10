//! Native tests: a real `NodeStore` committed through a `WebBackend` with the
//! [`WebGestureSystem`] registered, and DOM input fed through the same [`GestureCore`] entry
//! points the `wasm32` listeners call (the DOM ancestor chain is the store's parent chain).

mod bridge;
mod scene;
mod touch;
mod trackpad;

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{
    GestureEvent, GestureSpec, NodeGestures, PanConfig, PinchConfig, RotateConfig, TapConfig,
};
use nativeview_store::{ChangeSet, NodeStore, Transaction};

use crate::trackpad::Focal;
use crate::{GestureChain, WebGestureSystem};

nativeview_test_support::install_counting_allocator!();

pub const S: SurfaceId = SurfaceId::new(1, 0);
pub use nativeview_abi::NvGesturePhase as P;

/// ```text
/// root
/// ├─ card    simultaneous(pinch, rotate, pan)
/// │  └─ button  exclusive(double tap, tap)
/// ├─ row     horizontal pan
/// └─ plain   (no gestures)
/// ```
pub struct Fx {
    pub store: NodeStore,
    pub backend: WebBackend,
    pub system: WebGestureSystem,
    pub card: NodeId,
    pub button: NodeId,
    pub row: NodeId,
    pub plain: NodeId,
    pub out: EventBatchBuf,
    changes: ChangeSet,
}

pub fn photo() -> NodeGestures {
    NodeGestures::new().gesture(GestureSpec::simultaneous([
        PinchConfig::new().into(),
        RotateConfig::new().into(),
        PanConfig::free().into(),
    ]))
}

pub fn taps() -> NodeGestures {
    NodeGestures::new().gesture(GestureSpec::exclusive([
        TapConfig::new().count(2).into(),
        TapConfig::new().into(),
    ]))
}

impl Fx {
    pub fn new() -> Self {
        let mut backend = WebBackend::new();
        let system = WebGestureSystem::new();
        backend.register_table_system(system.clone());
        let mut fx = Self {
            store: NodeStore::new(),
            backend,
            system,
            card: NodeId::NULL,
            button: NodeId::NULL,
            row: NodeId::NULL,
            plain: NodeId::NULL,
            out: EventBatchBuf::with_capacity(64, 1024),
            changes: ChangeSet::default(),
        };
        let (mut card, mut button, mut row, mut plain) = Default::default();
        fx.commit(|tx| {
            card = tx.create();
            button = tx.create();
            row = tx.create();
            plain = tx.create();
            tx.set_children(card, &[button]);
            tx.set_children(NodeId::ROOT, &[card, row, plain]);
            photo().compile().unwrap().write(tx, card);
            taps().compile().unwrap().write(tx, button);
            NodeGestures::new()
                .gesture(PanConfig::horizontal())
                .compile()
                .unwrap()
                .write(tx, row);
        });
        (fx.card, fx.button, fx.row, fx.plain) = (card, button, row, plain);
        fx.system.lock().set_viewport(800.0, 600.0);
        fx
    }

    /// Commits `f` through the backend (the system mirrors the rows it touched).
    pub fn commit(&mut self, f: impl FnOnce(&mut Transaction<'_>)) {
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut self.changes);
        self.backend
            .commit(&self.store, &self.changes)
            .expect("commit");
    }

    /// The DOM ancestor chain of `node` (its store parent chain), as the listeners collect it.
    pub fn chain(&self, node: NodeId) -> GestureChain {
        let ancestors = std::iter::successors(Some(node), |&n| self.store.parent(n));
        GestureChain::collect(self.system.lock().scene(), ancestors)
    }

    pub fn sample(
        &self,
        phase: PointerPhase,
        kind: PointerType,
        id: u32,
        ms: u64,
        at: [f32; 2],
    ) -> PointerSample {
        PointerSample {
            key: PointerKey::new(kind, id),
            phase,
            button: 0,
            buttons: u16::from(matches!(phase, PointerPhase::Down | PointerPhase::Move)),
            x: at[0],
            y: at[1],
            primary: id == 1,
            modifiers: EventFlags::EMPTY,
            timestamp: TimestampUs(ms * 1_000),
            ext: None,
        }
    }

    /// One pointer sample over `node` (`Down` resolves its chain; other phases have none).
    pub fn pointer(
        &mut self,
        phase: PointerPhase,
        kind: PointerType,
        id: u32,
        ms: u64,
        at: [f32; 2],
        node: NodeId,
    ) {
        let s = self.sample(phase, kind, id, ms, at);
        let chain = if phase == PointerPhase::Down {
            self.chain(node)
        } else {
            GestureChain::EMPTY
        };
        self.system.lock().pointer(S, &s, &chain, &mut self.out);
    }

    pub fn touch(&mut self, phase: PointerPhase, id: u32, ms: u64, at: [f32; 2], node: NodeId) {
        self.pointer(phase, PointerType::Touch, id, ms, at, node);
    }

    /// One ctrl+wheel sample over `node`; returns whether it is prevented.
    pub fn wheel(&mut self, delta_px: f32, ms: u64, at: [f32; 2], node: NodeId) -> bool {
        let chain = self.chain(node);
        let focal = Focal {
            x: at[0],
            y: at[1],
            modifiers: EventFlags::MOD_CTRL,
        };
        let ts = TimestampUs(ms * 1_000);
        let mut core = self.system.lock();
        let claimed = core.claims_wheel(&chain);
        let fed = core.wheel(S, delta_px, focal, ts, &chain, &mut self.out);
        assert_eq!(claimed, fed, "the listener's pre-check matches the core");
        fed
    }

    pub fn tick(&mut self, ms: u64) {
        self.system.lock().tick(S, ms, &mut self.out);
    }

    /// Every gesture event since the last call: `(node, slot, event)`.
    pub fn take(&mut self) -> Vec<(NodeId, u16, GestureEvent)> {
        let log = self
            .out
            .as_validated()
            .iter()
            .filter_map(|ev| {
                assert_eq!(ev.surface(), S);
                let g = GestureEvent::decode(&ev)?;
                Some((ev.node(), ev.gesture_slot().unwrap_or(u16::MAX), g))
            })
            .collect();
        self.out.clear();
        log
    }

    /// `(slot, phase)` of `node`'s events since the last call.
    pub fn phases(&mut self, node: NodeId) -> Vec<(u16, P)> {
        self.take()
            .into_iter()
            .filter(|(n, ..)| *n == node)
            .map(|(_, s, e)| (s, e.common().phase))
            .collect()
    }
}
