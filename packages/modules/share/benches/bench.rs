//! Criterion benchmarks for `nativeview-share`:
//! - Zero-alloc payload & URL validation (`validate_share_payload`, `validate_share_url`)
//! - `can_share` across `ServiceSlots` and Direct C-ABI

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_host_services::ServiceSlotsBuilder;
    use nativeview_share::{
        box_share_host_ops, validate_share_payload, validate_share_url, DirectShareClient,
        MemoryShare, ShareBackend, SharePayload, ShareService,
    };

    fn bench_share(c: &mut Criterion) {
        let payload = SharePayload::text("Release 1.0 is ready to download.")
            .with_title("Share Release")
            .with_subject("NativeView 1.0")
            .with_url("https://nativeview.org/releases/1.0")
            .with_file_path("/tmp/release-notes.pdf");

        let mut g_val = c.benchmark_group("share_validate");
        g_val.bench_function("validate_payload_zero_alloc", |b| {
            b.iter(|| assert!(black_box(validate_share_payload(black_box(&payload))).is_ok()));
        });
        g_val.bench_function("validate_url_zero_alloc", |b| {
            b.iter(|| {
                assert!(black_box(validate_share_url(black_box(
                    "https://nativeview.org/releases/1.0"
                )))
                .is_ok())
            });
        });
        g_val.finish();

        let mem = Arc::new(MemoryShare::new());
        let slots = ServiceSlotsBuilder::new()
            .set::<ShareService>(Arc::new(ShareService::new(Arc::clone(&mem))))
            .build();
        let svc = slots.get::<ShareService>().expect("slot");
        let owned = box_share_host_ops(Arc::clone(&mem));
        let direct = DirectShareClient::from_owned_ops(&owned, SurfaceToken::NULL)
            .expect("valid host ops");

        let mut g_ops = c.benchmark_group("share_dispatch");
        g_ops.bench_function("can_share_service_slots", |b| {
            b.iter(|| black_box(svc.can_share().expect("can_share")));
        });
        g_ops.bench_function("can_share_direct_c_abi", |b| {
            b.iter(|| black_box(direct.can_share().expect("can_share")));
        });
        g_ops.finish();
    }

    criterion_group!(benches, bench_share);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
