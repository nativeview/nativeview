//! Criterion benchmarks for `nativeview-gestures`: one 120 Hz pan move (engine alone and through
//! a `LaidOutScene`), one move of a three-finger simultaneous pinch + rotation + pan, a complete
//! exclusive double-tap arbitration, and compiling + storing a node's gestures.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, NV_POINTER_TYPE_TOUCH, NodeId, RawPointerInput, SurfaceId,
        TimestampUs,
    };
    use nativeview_engine::Viewport;
    use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
    use nativeview_engine::tracker::{PointerKey, PointerType};
    use nativeview_gestures::{
        AngularBounds, AngularDetents, AngularDrag, AngularDragConfig, GestureEngineState,
        GestureHost, GestureSpec, NodeGestures, PanConfig, PinchConfig, RotateConfig, TapConfig,
        install_gestures,
    };
    use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeStore};
    use nativeview_tables::tables::{Layout, core_realization_order};

    const S: SurfaceId = SurfaceId::new(1, 0);

    struct Host<'a> {
        store: &'a NodeStore,
        hit: NodeId,
    }

    impl GestureHost for Host<'_> {
        fn store(&self) -> &NodeStore {
            self.store
        }
        fn surface(&self) -> SurfaceId {
            S
        }
        fn hit(&self) -> Option<NodeId> {
            Some(self.hit)
        }
        fn viewport(&self) -> [f32; 2] {
            [800.0, 600.0]
        }
        fn scroll_pending(&self, _: PointerKey) -> bool {
            false
        }
        fn cancel_scroll(&mut self) {}
        fn cancel_context_menu(&mut self, _: PointerKey) {}
        fn take_over(&mut self, _: PointerKey, _: NodeId, _: TimestampUs) {}
    }

    struct Engine {
        engine: GestureEngineState,
        store: NodeStore,
        node: NodeId,
        out: EventBatchBuf,
    }

    impl Engine {
        fn new(g: NodeGestures) -> Self {
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            g.compile().expect("compiles").write(&mut tx, node);
            tx.commit_into(&mut ChangeSet::default());
            Self {
                engine: GestureEngineState::new(),
                store,
                node,
                out: EventBatchBuf::with_capacity(64, 1024),
            }
        }

        fn touch(&mut self, phase: PointerPhase, id: u32, ms: u64, x: f32, y: f32) {
            let s = PointerSample {
                key: PointerKey::new(PointerType::Touch, id),
                phase,
                button: 0,
                buttons: 1,
                x,
                y,
                primary: id == 0,
                modifiers: EventFlags::EMPTY,
                timestamp: TimestampUs(ms * 1_000),
                ext: None,
            };
            self.out.clear();
            self.engine.on_pointer(
                &mut Host {
                    store: &self.store,
                    hit: self.node,
                },
                &s,
                &mut self.out,
            );
        }

        fn tick(&mut self, now_ms: u64) {
            self.out.clear();
            self.engine.tick(
                &mut Host {
                    store: &self.store,
                    hit: self.node,
                },
                now_ms,
                &mut self.out,
            );
        }
    }

    fn photo() -> NodeGestures {
        NodeGestures::new().gesture(GestureSpec::simultaneous([
            GestureSpec::pinch(PinchConfig::new()),
            GestureSpec::rotate(RotateConfig::new()),
            GestureSpec::pan(PanConfig::free()),
        ]))
    }

    fn bench_pan(c: &mut Criterion) {
        let mut e = Engine::new(NodeGestures::new().gesture(PanConfig::free()));
        e.touch(PointerPhase::Down, 0, 0, 100.0, 100.0);
        e.touch(PointerPhase::Move, 0, 8, 130.0, 100.0);
        let mut t = 8u64;
        c.bench_function("gesture_pan_move_120hz", |b| {
            b.iter(|| {
                t += 8;
                let x = if t.is_multiple_of(16) { 140.0 } else { 130.0 };
                e.touch(PointerPhase::Move, 0, t, black_box(x), 100.0);
                black_box(e.out.len())
            });
        });
    }

    fn bench_pan_scene(c: &mut Criterion) {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        let canvas = tx.create();
        tx.edit::<Layout>(canvas)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        tx.set_children(NodeId::ROOT, &[canvas]);
        GestureSpec::pan(PanConfig::free())
            .compile()
            .expect("compiles")
            .write(&mut tx, canvas);
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        });
        scene.commit_frame(&store, &changes);
        let _ = install_gestures(&mut scene);
        let (mut raw, mut out) = (
            EventBatchBuf::with_capacity(1, 0),
            EventBatchBuf::with_capacity(64, 1024),
        );
        let mut send = |scene: &mut LaidOutScene<TaffyStoreLayout>, event, ms: u64, x: f32| {
            raw.clear();
            out.clear();
            let input = RawPointerInput {
                surface: S,
                timestamp: TimestampUs(ms * 1_000),
                event,
                x,
                y: 300.0,
                pointer_id: 0,
                buttons: 1,
                pointer_type: NV_POINTER_TYPE_TOUCH,
                flags: EventFlags::EMPTY,
            };
            raw.push_pointer_raw(input);
            let ev = raw.as_validated().get(0).expect("one sample");
            black_box(scene.resolve_pointer(&store, &ev, &mut out));
        };
        use nativeview_abi::InteractionEvent::{PointerDown, PointerMove};
        send(&mut scene, PointerDown, 0, 100.0);
        send(&mut scene, PointerMove, 8, 140.0);
        let mut t = 8u64;
        c.bench_function("gesture_pan_move_120hz_scene", |b| {
            b.iter(|| {
                t += 8;
                send(
                    &mut scene,
                    PointerMove,
                    t,
                    if t.is_multiple_of(16) { 150.0 } else { 140.0 },
                );
            });
        });
    }

    fn bench_transform(c: &mut Criterion) {
        let mut e = Engine::new(photo());
        e.touch(PointerPhase::Down, 0, 0, 300.0, 300.0);
        e.touch(PointerPhase::Down, 1, 1, 500.0, 300.0);
        e.touch(PointerPhase::Move, 0, 10, 270.0, 290.0);
        e.touch(PointerPhase::Move, 1, 11, 530.0, 310.0);
        e.touch(PointerPhase::Down, 2, 12, 400.0, 450.0);
        let mut t = 12u64;
        c.bench_function("gesture_simultaneous_pinch_rotate_pan", |b| {
            b.iter(|| {
                t += 8;
                let id = (t / 8 % 3) as u32;
                let wobble = if t.is_multiple_of(16) { 4.0 } else { -4.0 };
                let (x, y) = [(270.0, 290.0), (530.0, 310.0), (400.0, 450.0)][id as usize];
                e.touch(PointerPhase::Move, id, t, black_box(x + wobble), y + wobble);
                black_box(e.out.len())
            });
        });
    }

    fn bench_double_tap(c: &mut Criterion) {
        let mut e = Engine::new(NodeGestures::new().gesture(GestureSpec::exclusive([
            GestureSpec::tap(TapConfig::new().count(2)),
            GestureSpec::tap(TapConfig::new()),
        ])));
        let mut t = 0u64;
        c.bench_function("gesture_exclusive_double_tap_arbitration", |b| {
            b.iter(|| {
                t += 1_000;
                e.touch(PointerPhase::Down, 0, t, 100.0, 100.0);
                e.touch(PointerPhase::Up, 0, t + 40, 100.0, 100.0);
                e.touch(PointerPhase::Down, 0, t + 120, 102.0, 101.0);
                e.touch(PointerPhase::Up, 0, t + 160, 102.0, 101.0);
                e.tick(t + 200);
                black_box(e.out.len())
            });
        });
    }

    fn bench_compile(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());
        c.bench_function("gesture_graph_compile_and_sync", |b| {
            b.iter(|| {
                let g = photo()
                    .gesture(GestureSpec::exclusive([
                        GestureSpec::tap(TapConfig::new().count(2)),
                        GestureSpec::tap(TapConfig::new()),
                    ]))
                    .compile()
                    .expect("compiles");
                let mut tx = store.tx();
                black_box(&g).write(&mut tx, node);
                tx.commit_into(&mut ChangeSet::default());
            });
        });
    }

    fn bench_angular_drag(c: &mut Criterion) {
        let cfg = AngularDragConfig::new()
            .bounds(AngularBounds::unbounded())
            .detents(Some(AngularDetents::every_deg(15.0)));
        let mut drag = AngularDrag::new(cfg);
        drag.pointer_down(180.0, 100.0, 200.0, 200.0, 0);
        let mut t = 0u64;
        let mut theta = 0.0f32;
        c.bench_function("gesture_angular_drag_move_120hz", |b| {
            b.iter(|| {
                t += 8;
                theta += 0.08;
                let (sin, cos) = theta.sin_cos();
                let x = 100.0 + 70.0 * cos;
                let y = 100.0 + 70.0 * sin;
                let s = drag.pointer_move(black_box(x), black_box(y), 200.0, 200.0, t);
                black_box(s.angle_rad)
            });
        });

        let mut spinner = AngularDrag::new(cfg);
        spinner.pointer_down(180.0, 100.0, 200.0, 200.0, 0);
        for i in 1..=8u64 {
            let a = (i as f32) * 0.25;
            let (sin, cos) = a.sin_cos();
            spinner.pointer_move(100.0 + 70.0 * cos, 100.0 + 70.0 * sin, 200.0, 200.0, i * 8);
        }
        spinner.pointer_up(72);
        c.bench_function("gesture_angular_drag_step_inertia", |b| {
            b.iter(|| {
                let mut copy = spinner;
                let s = copy.step(black_box(1.0 / 120.0));
                black_box(s.angle_rad)
            });
        });
    }

    criterion_group!(
        benches,
        bench_pan,
        bench_pan_scene,
        bench_transform,
        bench_double_tap,
        bench_compile,
        bench_angular_drag
    );
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
