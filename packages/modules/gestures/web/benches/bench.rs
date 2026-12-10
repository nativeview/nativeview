//! Criterion benchmarks for `nativeview-gestures-web`: the per-event work of the DOM bridge
//! (chain resolution, a two-finger pinch + rotate + pan move, a ctrl+wheel pinch sample) and a
//! row commit through `WebBackend`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
    use nativeview_engine::tracker::{PointerKey, PointerType};
    use nativeview_gestures::{GestureSpec, NodeGestures, PanConfig, PinchConfig, RotateConfig};
    use nativeview_gestures_web::trackpad::Focal;
    use nativeview_gestures_web::{GestureChain, WebGestureSystem};
    use nativeview_store::{ChangeSet, NodeStore};

    const S: SurfaceId = SurfaceId::new(1, 0);

    fn sample(phase: PointerPhase, id: u32, ms: u64, x: f32) -> PointerSample {
        PointerSample {
            key: PointerKey::new(PointerType::Touch, id),
            phase,
            button: 0,
            buttons: 1,
            x,
            y: 100.0,
            primary: id == 1,
            modifiers: EventFlags::EMPTY,
            timestamp: TimestampUs(ms * 1_000),
            ext: None,
        }
    }

    /// A card with simultaneous pinch, rotation and pan, nested four levels deep.
    fn scene() -> (NodeStore, WebBackend, WebGestureSystem, NodeId, ChangeSet) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = WebBackend::new();
        let system = WebGestureSystem::new();
        backend.register_table_system(system.clone());
        let mut tx = store.tx();
        let mut parent = NodeId::ROOT;
        for _ in 0..4 {
            let n = tx.create();
            tx.set_children(parent, &[n]);
            parent = n;
        }
        NodeGestures::new()
            .gesture(GestureSpec::simultaneous([
                PinchConfig::new().into(),
                RotateConfig::new().into(),
                PanConfig::free().into(),
            ]))
            .compile()
            .expect("graph compiles")
            .write(&mut tx, parent);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("commit");
        (store, backend, system, parent, changes)
    }

    fn chain(store: &NodeStore, system: &WebGestureSystem, node: NodeId) -> GestureChain {
        let ancestors = std::iter::successors(Some(node), |&n| store.parent(n));
        GestureChain::collect(system.lock().scene(), ancestors)
    }

    fn bench_bridge(c: &mut Criterion) {
        let (store, _backend, system, card, _) = scene();
        let mut out = EventBatchBuf::with_capacity(64, 1024);
        c.bench_function("gestures_web_chain_resolve", |b| {
            b.iter(|| black_box(chain(&store, &system, black_box(card))));
        });

        let ch = chain(&store, &system, card);
        {
            let mut core = system.lock();
            core.pointer(S, &sample(PointerPhase::Down, 1, 0, 100.0), &ch, &mut out);
            core.pointer(S, &sample(PointerPhase::Down, 2, 8, 200.0), &ch, &mut out);
        }
        let mut ms = 16u64;
        c.bench_function("gestures_web_pinch_rotate_pan_move", |b| {
            b.iter(|| {
                ms += 8;
                let x = 200.0 + (ms % 64) as f32;
                let s = sample(PointerPhase::Move, 2, ms, x);
                system.lock().pointer(S, &s, &GestureChain::EMPTY, &mut out);
                out.clear();
            });
        });

        let (wheel_store, _wheel_backend, wheel_system, wheel_card, _) = scene();
        let wch = chain(&wheel_store, &wheel_system, wheel_card);
        let focal = Focal {
            x: 50.0,
            y: 50.0,
            modifiers: EventFlags::MOD_CTRL,
        };
        let mut t = 0u64;
        c.bench_function("gestures_web_ctrl_wheel_pinch_sample", |b| {
            b.iter(|| {
                t += 4;
                let d = if t.is_multiple_of(8) { -3.0 } else { 3.0 };
                let mut core = wheel_system.lock();
                black_box(core.wheel(S, d, focal, TimestampUs(t * 1_000), &wch, &mut out));
                out.clear();
            });
        });
    }

    fn bench_commit(c: &mut Criterion) {
        let (mut store, mut backend, _system, card, mut changes) = scene();
        let pinch = NodeGestures::new()
            .gesture(PinchConfig::new())
            .compile()
            .expect("graph compiles");
        let pan = NodeGestures::new()
            .gesture(PanConfig::horizontal())
            .compile()
            .expect("graph compiles");
        let mut flip = false;
        c.bench_function("gestures_web_row_commit_and_touch_action", |b| {
            b.iter(|| {
                flip = !flip;
                let mut tx = store.tx();
                if flip { &pinch } else { &pan }.write(&mut tx, card);
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("commit");
            });
        });
    }

    criterion_group!(benches, bench_bridge, bench_commit);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
