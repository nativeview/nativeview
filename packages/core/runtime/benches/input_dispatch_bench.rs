//! Criterion benchmarks for the runtime's one input funnel (`SurfaceRuntime::dispatch_events`):
//! - `input_dispatch/keys_64`: 64 plain key downs (no pointer norm, no close request).
//! - `input_dispatch/pointer_moves_64`: 64 captured pointer moves whose capture-owner norm is
//!   resolved against the laid-out scene.
//! - `input_dispatch/escape_close_request`: one unconsumed `Escape` routed to the topmost open
//!   overlay as a target-only `close`.
//!
//! Every case asserts 0 heap allocations per warm dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NV_POINTER_TYPE_MOUSE,
        SurfaceId, TimestampUs, ValidatedEvents,
    };
    use nativeview_engine::{AppFrame, RuntimeApp, Viewport};
    use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
    use nativeview_store::wire::WireEncoder;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, PointerCaptureMode,
        register_core_tables,
    };
    use nativeview_test_support::count_allocs;

    const TRACK: NodeId = NodeId::new(2, 0);
    const THUMB: NodeId = NodeId::new(3, 0);
    const DIALOG: NodeId = NodeId::new(4, 0);

    struct BenchApp {
        frame: Option<Vec<u8>>,
        buf: Vec<u8>,
        close_request: bool,
    }

    impl RuntimeApp for BenchApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            match self.frame.take() {
                Some(frame) => {
                    self.buf = frame;
                    AppFrame::Wire(&self.buf)
                }
                None => AppFrame::Clean,
            }
        }

        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            self.close_request = events.iter().any(|ev| ev.is_close_request_key_down());
            black_box(events.len());
            false
        }

        fn take_close_request(&mut self) -> bool {
            std::mem::take(&mut self.close_request)
        }
    }

    fn keyframe() -> Vec<u8> {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        for (id, w, h) in [(TRACK, 200.0, 40.0), (THUMB, 20.0, 20.0), (DIALOG, 300.0, 200.0)] {
            let _ = tx.create_at(id);
            tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h));
        }
        tx.edit::<Interaction>(TRACK)
            .listeners(EventSet::one(InteractionEvent::PointerDown).with(InteractionEvent::PointerMove))
            .capture_mode(PointerCaptureMode::OnPrimaryDown);
        tx.edit::<Overlay>(DIALOG)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        tx.set_children(TRACK, &[THUMB]);
        tx.set_children(NodeId::ROOT, &[TRACK, DIALOG]);
        tx.commit_into(&mut changes);
        let mut out = Vec::new();
        WireEncoder::default().encode(&store, &changes, &mut out);
        out
    }

    fn runtime() -> SurfaceRuntime {
        register_core_tables();
        let app = BenchApp { frame: Some(keyframe()), buf: Vec::new(), close_request: false };
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
            .app(Box::new(app))
            .build();
        let _ = rt.tick(0.0).expect("layout tick");
        rt
    }

    fn case(c: &mut Criterion, rt: &mut SurfaceRuntime, name: &str, batch: &EventBatchBuf) {
        let _ = rt.dispatch_events(batch.as_validated());
        let (_, allocs) = count_allocs(|| {
            for _ in 0..100 {
                black_box(rt.dispatch_events(batch.as_validated()).expect("dispatch"));
            }
        });
        assert_eq!(allocs, 0, "{name}: warm dispatch must not allocate");
        c.bench_function(&format!("input_dispatch/{name}"), |b| {
            b.iter(|| black_box(rt.dispatch_events(batch.as_validated()).expect("dispatch")));
        });
    }

    fn bench_input_dispatch(c: &mut Criterion) {
        let mut rt = runtime();
        let ts = TimestampUs(1);
        let mut keys = EventBatchBuf::new();
        for _ in 0..64 {
            keys.push_key_down(SurfaceId::ROOT, NodeId::ROOT, ts, "a", "KeyA", EventFlags::EMPTY, 65);
        }
        case(c, &mut rt, "keys_64", &keys);

        let mut moves = EventBatchBuf::new();
        for i in 0..64 {
            moves.push_pointer_ex(
                SurfaceId::ROOT, THUMB, ts, InteractionEvent::PointerMove, i as f32 * 3.0, 20.0, 1, 1,
                NV_POINTER_TYPE_MOUSE, EventFlags::CAPTURE,
            );
        }
        case(c, &mut rt, "pointer_moves_64", &moves);

        let mut escape = EventBatchBuf::new();
        escape.push_key_down(SurfaceId::ROOT, NodeId::ROOT, ts, "Escape", "Escape", EventFlags::EMPTY, 27);
        case(c, &mut rt, "escape_close_request", &escape);
    }

    criterion_group!(benches, bench_input_dispatch);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
