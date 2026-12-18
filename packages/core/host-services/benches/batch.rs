//! Criterion micro-benchmarks for canonical `NvHostEventBatch` encoding, validation,
//! `FfiHostServices::ingest_batch`, and zero-alloc synchronous `HostCallbackBridge` round-trips.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, BatchSize, Criterion};
    use nativeview_abi::{
        encode_single_push_into, NvHostEventBatchBuilder, NvHostEventBatchRef, NvHostStatus,
    };
    use nativeview_host_services::{
        CompletionSink, FfiHostServices, HandlerReply, HostCallbackBridge, HostServiceHandler,
        HostServiceProvider, HostServiceRegistry, ResponseBuf, ServiceError, TypedEventBus,
    };

    const BENCH_SVC_ECHO: u32 = 0x1001;
    const BENCH_SVC_PUSH: u32 = 0x1002;

    struct InlineEchoHandler;

    impl HostServiceHandler for InlineEchoHandler {
        fn service_id(&self) -> u32 {
            BENCH_SVC_ECHO
        }

        fn handle(
            &self,
            _method_id: u32,
            _request_id: u64,
            request: &[u8],
            _done: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            Ok(HandlerReply::Ready(ResponseBuf::from_slice_or_vec(request)))
        }
    }

    fn bench_host_event_batch(c: &mut Criterion) {
        let theme_bytes = [1u8, 0, 0, 0, 0xFF, 0x7A, 0x00, 0x00, 0xE8, 0x03, 0xC8, 0x00];

        c.bench_function("host_batch_encode_decode_single_push_stack", |b| {
            let mut stack = [0u8; 56];
            b.iter(|| {
                let slice = encode_single_push_into(
                    &mut stack,
                    BENCH_SVC_PUSH,
                    1,
                    black_box(&theme_bytes),
                )
                .expect("encode stack push");
                let parsed = NvHostEventBatchRef::parse(black_box(slice)).expect("parse");
                let rec = parsed.iter().next().expect("one record");
                black_box((rec.service_id, rec.payload.len()))
            });
        });

        let mut builder = NvHostEventBatchBuilder::with_capacity(512);
        for i in 0..8u64 {
            builder
                .push_response(BENCH_SVC_ECHO, 1, i + 1, NvHostStatus::Ok, b"ok-payload")
                .expect("push response");
        }
        builder
            .push_push(BENCH_SVC_PUSH, 1, &theme_bytes)
            .expect("push theme");
        builder
            .push_channel(7, true, b"channel-msg")
            .expect("push channel");
        let sample_batch = builder.into_bytes();

        c.bench_function("host_batch_parse_10_records", |b| {
            b.iter(|| {
                let parsed =
                    NvHostEventBatchRef::parse(black_box(&sample_batch)).expect("parse batch");
                let mut total_payload = 0usize;
                for rec in parsed.iter() {
                    total_payload += rec.payload.len();
                }
                black_box(total_payload)
            });
        });

        let reg = HostServiceRegistry::new().with_handler(InlineEchoHandler);
        let bridge = HostCallbackBridge::new(reg);
        let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
        let req = b"sync-bridge-payload";

        c.bench_function("host_sync_bridge_roundtrip_zero_alloc", |b| {
            b.iter(|| {
                let resp = ffi
                    .invoke_sync(BENCH_SVC_ECHO, 1, black_box(req))
                    .expect("sync bridge invoke");
                black_box(resp.len())
            });
        });

        let req_1kb = [0xABu8; 1024];
        c.bench_function("host_sync_bridge_roundtrip_1kb", |b| {
            b.iter(|| {
                let resp = ffi
                    .invoke_sync(BENCH_SVC_ECHO, 1, black_box(&req_1kb))
                    .expect("sync bridge invoke 1kb");
                black_box(resp.len())
            });
        });

        // `FfiHostServices::ingest_batch` across 10 mixed records (8 responses + 1 push + 1 channel)
        // draining the typed bus each iteration so queue length stays constant.
        let ingest_ffi = FfiHostServices::new();
        c.bench_function("host_batch_ingest_10_records", |b| {
            b.iter(|| {
                let stats = ingest_ffi
                    .ingest_batch(black_box(&sample_batch))
                    .expect("ingest batch");
                let drained = ingest_ffi.typed_events().poll_all();
                black_box((stats.total(), drained.len()))
            });
        });

        // Zero-alloc `ingest_batch` path: synchronous push handler + unsubscribed channel bus.
        let borrowed_ffi = FfiHostServices::new();
        borrowed_ffi.set_sync_push_handler(Some(Arc::new(|_svc, _ev, bytes| {
            black_box(bytes.len());
            true
        })));
        let silent_bus = Arc::new(std::sync::Mutex::new(nativeview_interop::NvChannelBus::new()));
        borrowed_ffi.attach_channel_bus(silent_bus);
        let mut borrowed_builder = NvHostEventBatchBuilder::with_capacity(512);
        for i in 0..8u64 {
            borrowed_builder
                .push_response(BENCH_SVC_ECHO, 1, i + 1, NvHostStatus::Ok, b"ok-payload")
                .expect("push response");
        }
        borrowed_builder
            .push_push(BENCH_SVC_PUSH, 1, &theme_bytes)
            .expect("push theme");
        borrowed_builder
            .push_channel(1, false, b"channel-msg")
            .expect("push channel");
        let borrowed_batch = borrowed_builder.into_bytes();
        c.bench_function("host_batch_ingest_10_records_borrowed", |b| {
            b.iter(|| {
                let stats = borrowed_ffi
                    .ingest_batch(black_box(&borrowed_batch))
                    .expect("ingest borrowed batch");
                black_box(stats.total())
            });
        });

        // `FfiHostServices::poll_host_events` draining a 4 KiB `HostPushEvent` (measures deep clone vs Arc unwrap).
        let poll_ffi = FfiHostServices::new();
        c.bench_function("host_poll_host_events_4kb", |b| {
            b.iter_batched(
                || {
                    poll_ffi.push_host_event(BENCH_SVC_PUSH, 1, vec![0x5Au8; 4096]);
                },
                |()| {
                    let events = poll_ffi.poll_host_events();
                    black_box(events.len())
                },
                BatchSize::SmallInput,
            );
        });

        let mut poll_out = Vec::with_capacity(4);
        c.bench_function("host_poll_host_events_into_4kb", |b| {
            b.iter_batched(
                || {
                    poll_ffi.push_host_event(BENCH_SVC_PUSH, 1, vec![0x5Au8; 4096]);
                },
                |()| {
                    poll_out.clear();
                    let n = poll_ffi.poll_host_events_into(&mut poll_out);
                    black_box(n)
                },
                BatchSize::SmallInput,
            );
        });

        // `TypedEventBus` publish_arc with 2 subscribers + selective drain while non-matching events stay queued.
        let bus = TypedEventBus::new();
        let _sub1 = bus.subscribe::<u64, _>(false, |v| {
            black_box(*v);
        });
        let _sub2 = bus.subscribe::<u64, _>(false, |v| {
            black_box(*v);
        });
        for i in 0..4u32 {
            bus.publish(i);
        }
        let shared_ev = Arc::new(42u64);
        c.bench_function("typed_event_bus_publish_arc_and_drain_matching", |b| {
            b.iter(|| {
                let notified = bus.publish_arc(Arc::clone(&shared_ev), false);
                let drained = bus.drain_typed_where::<u64, _>(|v| *v == 42);
                black_box((notified, drained.len()))
            });
        });

        // `CompletionSink` direct completion with 2 registered direct completers.
        let direct_sink = CompletionSink::new();
        let _tok1 = direct_sink.add_direct_completer(Arc::new(|_id, _st, buf| Some(buf)));
        let _tok2 = direct_sink.add_direct_completer(Arc::new(|_id, _st, buf| {
            black_box(buf.len);
            // SAFETY: Claimed by this direct completer; release immediately.
            unsafe { buf.release_now() };
            None
        }));
        let direct_id = (1u64 << 62) | 7;
        c.bench_function("completion_sink_complete_direct_multi", |b| {
            b.iter(|| {
                let _ = direct_sink.register_in_flight(direct_id, BENCH_SVC_ECHO, 1);
                let ok = direct_sink.complete_ok(direct_id, Vec::new());
                black_box(ok)
            });
        });

        // `CompletionSink::drain_batch_into` reusing a pre-allocated `NvHostEventBatchBuilder`.
        let sink = CompletionSink::new();
        let mut reuse_builder = NvHostEventBatchBuilder::with_capacity(512);
        c.bench_function("host_sink_drain_batch_into_10_records", |b| {
            b.iter(|| {
                for i in 0..8u64 {
                    let _ = sink.register_in_flight(i + 1, BENCH_SVC_ECHO, 1);
                    let _ = sink.complete_ok(i + 1, b"ok-payload".to_vec());
                }
                sink.push_event(BENCH_SVC_PUSH, 1, theme_bytes.to_vec());
                sink.push_channel(7, true, b"channel-msg".to_vec());
                reuse_builder.clear();
                let written = sink
                    .drain_batch_into(&mut reuse_builder)
                    .expect("drain batch into");
                black_box((written, reuse_builder.as_bytes().len()))
            });
        });
    }

    criterion_group!(benches, bench_host_event_batch);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
