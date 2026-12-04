//! Criterion micro-benchmark comparing cached/lookup `ServiceSlots`, Direct C-ABI
//! (`DirectClipboardClient`), and fenced Zero-Waste Wire (`WireClipboardClient` +
//! `dispatch_clipboard_wire`) for `nativeview-clipboard`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nativeview_abi::{NvModStatus, SurfaceToken};
    use nativeview_clipboard::spec::wire::{dispatch_clipboard_wire, WireClipboardClient};
    use nativeview_clipboard::spec::ClipboardBackend as GeneratedClipboardBackend;
    use nativeview_clipboard::{
        box_clipboard_backend_host_ops, ClipboardBackend, DirectClipboardClient,
    };
    use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};

    #[derive(Default)]
    struct BenchClipboard {
        has: AtomicBool,
        writes: AtomicUsize,
    }

    impl ClipboardBackend for BenchClipboard {
        #[inline(never)]
        fn read_text(&self) -> Result<Option<String>, ServiceError> {
            Ok(None)
        }

        #[inline(never)]
        fn write_text(&self, text: &str) -> Result<(), ServiceError> {
            self.has.store(!text.is_empty(), Ordering::Relaxed);
            self.writes.fetch_add(text.len(), Ordering::Relaxed);
            Ok(())
        }

        #[inline(never)]
        fn has_text(&self) -> Result<bool, ServiceError> {
            Ok(self.has.load(Ordering::Relaxed))
        }

        #[inline(never)]
        fn clear(&self) -> Result<(), ServiceError> {
            self.has.store(false, Ordering::Relaxed);
            Ok(())
        }
    }

    struct GenAdapter(Arc<BenchClipboard>);

    impl GeneratedClipboardBackend for GenAdapter {
        fn read_text(&self) -> Result<Option<String>, NvModStatus> {
            self.0.read_text().map_err(NvModStatus::from)
        }
        fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
            self.0.write_text(text).map_err(NvModStatus::from)
        }
        fn has_text(&self) -> Result<bool, NvModStatus> {
            self.0.has_text().map_err(NvModStatus::from)
        }
        fn clear(&self) -> Result<(), NvModStatus> {
            self.0.clear().map_err(NvModStatus::from)
        }
    }

    struct FencedWireTransport(GenAdapter);

    impl ByteTransport for FencedWireTransport {
        #[inline(never)]
        fn call_sync(
            &self,
            service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            let _ = black_box(service_id);
            dispatch_clipboard_wire(&self.0, black_box(method_id), black_box(req), |reply| {
                on_reply(black_box(reply));
            })
        }

        fn call_async(
            &self,
            _service_id: u32,
            _method_id: u32,
            _req: &[u8],
            on_done: TransportDoneFn,
        ) {
            on_done(Err(TransportError::Unsupported));
        }
    }

    fn bench_clipboard(c: &mut Criterion) {
        let backend = Arc::new(BenchClipboard::default());
        backend.has.store(true, Ordering::Relaxed);

        let slots = ServiceSlotsBuilder::new()
            .set::<dyn ClipboardBackend>(backend.clone())
            .build();
        let cached = slots.get::<dyn ClipboardBackend>().expect("slot");
        let owned_ops = box_clipboard_backend_host_ops(backend.clone());
        let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireClipboardClient::new(FencedWireTransport(GenAdapter(backend.clone())));

        let mut g = c.benchmark_group("clipboard_has_text");
        g.bench_function("service_slots_cached", |b| {
            b.iter(|| black_box(cached.has_text().expect("has_text")));
        });
        g.bench_function("service_slots_lookup", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn ClipboardBackend>().expect("slot");
                black_box(svc.has_text().expect("has_text"))
            });
        });
        g.bench_function("direct_c_abi", |b| {
            b.iter(|| black_box(direct.has_text().expect("has_text")));
        });
        g.bench_function("zero_waste_wire", |b| {
            b.iter(|| black_box(wire.has_text().expect("has_text")));
        });
        g.finish();

        let mut g2 = c.benchmark_group("clipboard_write_text_sizes");
        for (label, len) in [("64b", 64usize), ("8kib", 8 * 1024), ("256kib", 256 * 1024)] {
            let payload = "x".repeat(len);
            g2.bench_function(format!("service_slots_cached_{label}"), |b| {
                b.iter(|| {
                    cached
                        .write_text(black_box(payload.as_str()))
                        .expect("write_text");
                    black_box(backend.writes.load(Ordering::Relaxed))
                });
            });
            g2.bench_function(format!("direct_c_abi_{label}"), |b| {
                b.iter(|| {
                    direct
                        .write_text(black_box(payload.as_str()))
                        .expect("write_text");
                    black_box(backend.writes.load(Ordering::Relaxed))
                });
            });
            g2.bench_function(format!("zero_waste_wire_{label}"), |b| {
                b.iter(|| {
                    wire.write_text(black_box(payload.as_str()))
                        .expect("write_text");
                    black_box(backend.writes.load(Ordering::Relaxed))
                });
            });
        }
        g2.finish();
    }

    criterion_group!(benches, bench_clipboard);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
