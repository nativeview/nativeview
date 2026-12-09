//! Criterion latency of the core gesture arena (Rank 5 P5b) through `resolve_pointer`:
//!
//! - `gesture_arena/touch_tap`: a touch down + up on a pressable row inside a scroll list (arena
//!   open, close, sweep, `Press`).
//! - `gesture_arena/touch_scroll_drag_64`: a touch down, the slop decision
//!   (`scroll_chain_can_consume`, takeover, `pointercancel`) and 62 taken-over moves driving
//!   `apply_scroll_chain`, then the release.
//! - `gesture_arena/long_press`: a touch down, the deadline armed and fired by `tick_gestures`
//!   (`ContextMenu`), the release.
//!
//! All three run with zero allocations in steady state (`tests/gesture_arena.rs`).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::{EventBatchBuf, EventFlags, EventSet, InteractionEvent, SurfaceId, TimestampUs, NV_POINTER_TYPE_TOUCH};
    use nativeview_engine::Viewport;
    use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        FlexDirection, Interaction, Layout, Scroll, ScrollAxes, core_realization_order, register_core_tables,
    };

    use InteractionEvent::{PointerDown as Down, PointerMove as Move, PointerUp as Up};

    const S: SurfaceId = SurfaceId::new(1, 0);

    struct Fx {
        store: NodeStore,
        scene: LaidOutScene<TaffyStoreLayout>,
        list: NodeId,
        raw: EventBatchBuf,
        out: EventBatchBuf,
    }

    impl Fx {
        fn new() -> Self {
            register_core_tables();
            let mut store = NodeStore::new();
            store.set_realization_order(core_realization_order());
            let mut changes = ChangeSet::default();
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(600.0));
            let list = tx.create();
            tx.edit::<Layout>(list).width(Length::points(400.0)).height(Length::points(600.0)).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(list).axes(ScrollAxes::Vertical);
            let listens = [Down, Move, Up, InteractionEvent::PointerCancel, InteractionEvent::Press, InteractionEvent::ContextMenu]
                .into_iter()
                .fold(EventSet::default(), EventSet::with);
            let rows: Vec<NodeId> = (0..40)
                .map(|_| {
                    let row = tx.create();
                    tx.edit::<Layout>(row).width(Length::points(400.0)).height(Length::points(60.0)).flex_shrink(0.0);
                    tx.edit::<Interaction>(row).listeners(listens);
                    row
                })
                .collect();
            tx.set_children(list, &rows);
            tx.set_children(NodeId::ROOT, &[list]);
            tx.commit_into(&mut changes);
            let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
            scene.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 });
            scene.commit_frame(&store, &changes);
            Self { store, scene, list, raw: EventBatchBuf::with_capacity(1, 0), out: EventBatchBuf::with_capacity(16, 64) }
        }

        fn touch(&mut self, kind: InteractionEvent, ms: u64, y: f32) {
            self.raw.clear();
            self.out.clear();
            self.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(ms * 1_000), event: kind, x: 100.0, y, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
            let ev = self.raw.as_validated().get(0).expect("sample");
            black_box(self.scene.resolve_pointer(&self.store, &ev, &mut self.out));
        }
    }

    fn bench_gesture_arena(c: &mut Criterion) {
        let mut f = Fx::new();
        let mut g = c.benchmark_group("gesture_arena");
        g.bench_function("touch_tap", |b| {
            b.iter(|| {
                f.touch(Down, 0, 30.0);
                f.touch(Up, 10, 30.0);
            });
        });
        g.bench_function("touch_scroll_drag_64", |b| {
            let mut t_ms: u64 = 1_000;
            // Verify the benchmark actually drives a ScrollDrag takeover before timing.
            f.touch(Down, t_ms, 580.0);
            for i in 1..63 {
                f.touch(Move, t_ms + i, 580.0 - i as f32 * 4.0);
            }
            f.touch(Up, t_ms + 64, 332.0);
            assert!(
                f.scene.scroll_offset(f.list).1 > 0.0,
                "touch_scroll_drag_64 must actually scroll the list"
            );
            f.scene.cancel_scroll_physics(f.list);
            f.scene.set_scroll_offset_raw(f.list, 0.0, 0.0);
            t_ms += 1_000;

            b.iter(|| {
                f.touch(Down, t_ms, 580.0);
                for i in 1..63 {
                    f.touch(Move, t_ms + i, 580.0 - i as f32 * 4.0);
                }
                f.touch(Up, t_ms + 64, 332.0);
                f.scene.cancel_scroll_physics(f.list);
                f.scene.set_scroll_offset_raw(f.list, 0.0, 0.0);
                t_ms += 1_000;
            });
        });
        g.bench_function("long_press", |b| {
            b.iter(|| {
                f.touch(Down, 0, 30.0);
                f.out.clear();
                black_box(f.scene.tick_gestures(&f.store, S, 1_000, &mut f.out));
                black_box(f.scene.tick_gestures(&f.store, S, 1_500, &mut f.out));
                f.touch(Up, 600, 30.0);
            });
        });
        g.finish();
    }

    criterion_group!(benches, bench_gesture_arena);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
