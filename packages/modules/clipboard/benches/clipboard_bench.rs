//! Criterion micro-benchmark comparing ServiceSlots, Direct C-ABI (`DirectClipboardClient`),
//! and Zero-Waste Wire (`WireClipboardClient` + `dispatch_clipboard_wire`) for `nve-clipboard`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nve_abi::{NveModStatus, SurfaceToken};
    use nve_clipboard::generated::wire::{dispatch_clipboard_wire, WireClipboardClient};
    use nve_clipboard::generated::ClipboardBackend as GeneratedClipboardBackend;
    use nve_clipboard::{
        box_clipboard_backend_host_ops, ClipboardBackend, DirectClipboardClient,
    };
    use nve_host_services::{ServiceError, ServiceSlotsBuilder};

    #[derive(Default)]
    struct BenchClipboard {
        has: AtomicBool,
        writes: AtomicUsize,
    }

    impl ClipboardBackend for BenchClipboard {
        #[inline]
        fn read_text(&self) -> Result<Option<String>, ServiceError> {
            Ok(None)
        }

        #[inline]
        fn write_text(&self, text: &str) -> Result<(), ServiceError> {
            self.has.store(!text.is_empty(), Ordering::Relaxed);
            self.writes.fetch_add(text.len(), Ordering::Relaxed);
            Ok(())
        }

        #[inline]
        fn has_text(&self) -> Result<bool, ServiceError> {
            Ok(self.has.load(Ordering::Relaxed))
        }

        #[inline]
        fn clear(&self) -> Result<(), ServiceError> {
            self.has.store(false, Ordering::Relaxed);
            Ok(())
        }
    }

    struct GenAdapter(Arc<BenchClipboard>);

    impl GeneratedClipboardBackend for GenAdapter {
        #[inline]
        fn read_text(&self) -> Result<Option<String>, NveModStatus> {
            self.0.read_text().map_err(NveModStatus::from)
        }
        #[inline]
        fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
            self.0.write_text(text).map_err(NveModStatus::from)
        }
        #[inline]
        fn has_text(&self) -> Result<bool, NveModStatus> {
            self.0.has_text().map_err(NveModStatus::from)
        }
        #[inline]
        fn clear(&self) -> Result<(), NveModStatus> {
            self.0.clear().map_err(NveModStatus::from)
        }
    }

    struct InlineWireTransport(GenAdapter);

    impl ByteTransport for InlineWireTransport {
        #[inline]
        fn call_sync(
            &self,
            _service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            dispatch_clipboard_wire(&self.0, method_id, req, on_reply)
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
        let owned_ops = box_clipboard_backend_host_ops(backend.clone());
        let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
            .expect("valid host ops");
        let wire = WireClipboardClient::new(InlineWireTransport(GenAdapter(backend)));

        let mut g = c.benchmark_group("clipboard_has_text");
        g.bench_function("service_slots", |b| {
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

        let mut g2 = c.benchmark_group("clipboard_write_text");
        g2.bench_function("service_slots", |b| {
            b.iter(|| {
                let svc = slots.get::<dyn ClipboardBackend>().expect("slot");
                svc.write_text(black_box("hello-nve")).expect("write_text")
            });
        });
        g2.bench_function("direct_c_abi", |b| {
            b.iter(|| direct.write_text(black_box("hello-nve")).expect("write_text"));
        });
        g2.bench_function("zero_waste_wire", |b| {
            b.iter(|| wire.write_text(black_box("hello-nve")).expect("write_text"));
        });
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
