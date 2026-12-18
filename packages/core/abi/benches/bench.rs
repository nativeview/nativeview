//! Criterion micro-benchmarks for `nativeview-abi` (fixed-point number codec and
//! `EventBatchBuf` / `ValidatedEvents` batching).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::num::{parse_f32, write_f32};
    use nativeview_abi::codec::ByteWriter;
    use nativeview_abi::sink::{DirectAsyncSender, NvModStatus};
    use nativeview_abi::{
        DragFileEntry, DragFileHandle, DragPayload, EventBatchBuf, NodeId, SurfaceId, TimestampUs,
        ValidatedEvents,
    };
    fn bench_num_codec(c: &mut Criterion) {
        let values = [0.0f32, 12.0, 0.5, -3.125, 1920.5, 0.333, 99.999, 42.25];
        let inputs = ["0", "12", "0.5", "-3.125", "1920.5", "0.333", "99.999", "42.25"];
        let mut out = String::with_capacity(128);

        c.bench_function("num_write_f32_8_values", |b| {
            b.iter(|| {
                out.clear();
                for &v in black_box(&values) {
                    write_f32(&mut out, v);
                    out.push(',');
                }
                black_box(out.len())
            });
        });

        c.bench_function("num_parse_f32_8_values", |b| {
            b.iter(|| {
                let mut sum = 0.0f32;
                for &s in black_box(&inputs) {
                    sum += parse_f32(s).expect("valid bench float literal");
                }
                black_box(sum)
            });
        });
    }

    fn bench_direct_event_conversion(c: &mut Criterion) {
        let mut buf = EventBatchBuf::with_capacity(32, 256);

        c.bench_function("event_batch_push_and_validate_32", |b| {
            b.iter(|| {
                buf.clear();
                for i in 0..32u32 {
                    buf.push_press(
                        SurfaceId::ROOT,
                        NodeId::new(i + 1, 0),
                        TimestampUs(u64::from(i) * 1000),
                        i as f32 * 10.0,
                        i as f32 * 5.0,
                    );
                }
                let raw = buf.as_raw_batch();
                // SAFETY: `buf` stays alive for this validation pass.
                let validated = unsafe { ValidatedEvents::try_from_raw(raw) }
                    .expect("valid bench event batch");
                black_box(validated.len())
            });
        });
    }

    #[inline(never)]
    fn encode_drag_payload_bench(payload: &DragPayload, out: &mut ByteWriter) -> usize {
        out.clear();
        payload.encode_bounded(out).expect("bounded encode");
        out.len()
    }

    #[inline(never)]
    fn decode_drag_payload_bench(bytes: &[u8]) -> usize {
        let decoded = DragPayload::decode_bounded(bytes).expect("bounded decode");
        decoded.files.len()
    }

    fn make_drag_payload(file_count: usize) -> DragPayload {
        let mut files = Vec::with_capacity(file_count);
        let mut uris = Vec::with_capacity(file_count);
        for i in 0..file_count {
            let path = format!("/var/tmp/nativeview-bench/assets/doc_{i:03}.png");
            uris.push(format!("file://{path}"));
            files.push(DragFileEntry {
                handle_id: DragFileHandle(i as u64 + 1),
                name: format!("doc_{i:03}.png"),
                path: Some(path),
                mime: "image/png".to_owned(),
                size_bytes: 4096 + i as u64 * 128,
            });
        }
        DragPayload {
            mime: "text/uri-list".to_owned(),
            text: None,
            uris,
            custom: Vec::new(),
            files,
        }
    }

    fn bench_drag_payload_codec(c: &mut Criterion) {
        for count in [1usize, 16, 256] {
            let payload = make_drag_payload(count);
            let encoded = payload.encode_to_vec_bounded().expect("encode");
            let mut scratch = ByteWriter::with_capacity(encoded.len() + 64);

            c.bench_function(&format!("drag_payload_encode_{count}_files"), |b| {
                b.iter(|| black_box(encode_drag_payload_bench(black_box(&payload), &mut scratch)));
            });
            c.bench_function(&format!("drag_payload_decode_{count}_files"), |b| {
                b.iter(|| black_box(decode_drag_payload_bench(black_box(&encoded))));
            });
        }
    }

    unsafe extern "C" fn noop_async_done(
        _ctx: *mut core::ffi::c_void,
        _req: u64,
        _status: i32,
        _ptr: *const u8,
        _len: usize,
    ) {
    }

    fn bench_direct_async_sender(c: &mut Criterion) {
        c.bench_function("direct_async_sender_new_send_finish", |b| {
            let payload = b"ok";
            b.iter(|| {
                let (mut sender, scope) =
                    DirectAsyncSender::new(noop_async_done, core::ptr::null_mut(), black_box(1));
                sender.send(NvModStatus::Ok.as_i32(), black_box(payload));
                black_box(scope.finish(Ok(NvModStatus::Ok.as_i32())))
            });
        });
    }

    criterion_group!(
        benches,
        bench_num_codec,
        bench_direct_event_conversion,
        bench_drag_payload_codec,
        bench_direct_async_sender
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
