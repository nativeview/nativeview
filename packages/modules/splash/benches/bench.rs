//! Criterion benchmarks for `nativeview-splash`:
//! - `validate_splash_exit` & `validate_splash_metrics` (zero-alloc)
//! - `state()` and `metrics()` dispatch across `ServiceSlots` and Direct C-ABI

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_host_services::ServiceSlotsBuilder;
    use nativeview_splash::{
        box_splash_host_ops, validate_splash_exit, validate_splash_metrics, DirectSplashClient,
        MemorySplash, SplashBackend as _, SplashExit, SplashMetrics, SplashService,
    };

    fn bench_splash(c: &mut Criterion) {
        let exit = SplashExit::scale_fade(240, 1.08);
        let metrics = SplashMetrics {
            visible: true,
            has_icon_rect: true,
            icon_x: 135.0,
            icon_y: 340.0,
            icon_width: 120.0,
            icon_height: 120.0,
            viewport_width: 390.0,
            viewport_height: 844.0,
        };

        let mut g_val = c.benchmark_group("splash_validate");
        g_val.bench_function("validate_exit_scale_fade", |b| {
            b.iter(|| assert!(black_box(validate_splash_exit(black_box(&exit))).is_ok()));
        });
        g_val.bench_function("validate_metrics", |b| {
            b.iter(|| assert!(black_box(validate_splash_metrics(black_box(&metrics))).is_ok()));
        });
        g_val.finish();

        let mem = Arc::new(MemorySplash::with_metrics(metrics));
        let slots = ServiceSlotsBuilder::new()
            .set::<SplashService>(Arc::new(SplashService::new(Arc::clone(&mem))))
            .build();
        let svc = slots.get::<SplashService>().expect("SLOT_SPLASH");
        let owned = box_splash_host_ops(Arc::clone(&mem));
        let direct =
            DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("host ops");

        let mut g_ops = c.benchmark_group("splash_dispatch");
        g_ops.bench_function("state_service_slots", |b| {
            b.iter(|| black_box(svc.state().expect("state")));
        });
        g_ops.bench_function("state_direct_c_abi", |b| {
            b.iter(|| black_box(direct.state().expect("state")));
        });
        g_ops.bench_function("metrics_service_slots", |b| {
            b.iter(|| black_box(svc.metrics().expect("metrics")));
        });
        g_ops.bench_function("metrics_direct_c_abi", |b| {
            b.iter(|| black_box(direct.metrics().expect("metrics")));
        });
        g_ops.finish();
    }

    criterion_group!(benches, bench_splash);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
