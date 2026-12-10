//! Zero-allocation steady-state guards for `nativeview-splash`:
//! - `validate_splash_exit` and `validate_splash_metrics` perform 0 heap allocations on both valid
//!   and error paths.
//! - `state()` and `metrics()` across `ServiceSlots` and `DirectSplashClient` perform 0 heap
//!   allocations.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::SurfaceToken;
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_splash::{
    box_splash_host_ops, validate_splash_exit, validate_splash_metrics, DirectSplashClient,
    MemorySplash, SplashBackend, SplashExit, SplashExitKind, SplashMetrics, SplashService,
    SplashState,
};
use nativeview_test_support::{count_allocs, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn validation_state_and_metrics_hot_paths_are_zero_alloc() {
    let valid_instant = SplashExit::instant();
    let valid_fade = SplashExit::fade(240);
    let valid_scale = SplashExit::scale_fade(240, 1.08);
    let bad_exit = SplashExit {
        kind: SplashExitKind::ScaleFade,
        duration_ms: 240,
        scale_x1000: 100,
    };
    let valid_metrics = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 135.0,
        icon_y: 340.0,
        icon_width: 120.0,
        icon_height: 120.0,
        viewport_width: 390.0,
        viewport_height: 844.0,
    };
    let bad_metrics = SplashMetrics {
        icon_width: f32::NAN,
        ..valid_metrics
    };

    let ((), val_allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            assert!(black_box(validate_splash_exit(black_box(&valid_instant))).is_ok());
            assert!(black_box(validate_splash_exit(black_box(&valid_fade))).is_ok());
            assert!(black_box(validate_splash_exit(black_box(&valid_scale))).is_ok());
            assert!(black_box(validate_splash_exit(black_box(&bad_exit))).is_err());
            assert!(black_box(validate_splash_metrics(black_box(&valid_metrics))).is_ok());
            assert!(black_box(validate_splash_metrics(black_box(&bad_metrics))).is_err());
        }
    });
    assert_eq!(
        val_allocs, 0,
        "splash exit & metrics validation must perform 0 heap allocations"
    );

    let mem = Arc::new(MemorySplash::with_metrics(valid_metrics));
    let slots = ServiceSlotsBuilder::new()
        .set::<SplashService>(Arc::new(SplashService::new(Arc::clone(&mem))))
        .build();
    let svc = slots.get::<SplashService>().expect("SLOT_SPLASH");
    let owned = box_splash_host_ops(Arc::clone(&mem));
    let direct =
        DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid host ops");

    // Warm up once outside counting window.
    assert_eq!(svc.state().unwrap(), SplashState::Visible);
    assert_eq!(direct.state().unwrap(), SplashState::Visible);
    assert_eq!(svc.metrics().unwrap(), valid_metrics);
    assert_eq!(direct.metrics().unwrap(), valid_metrics);

    let ((), dispatch_allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            assert_eq!(black_box(svc.state().unwrap()), SplashState::Visible);
            assert_eq!(black_box(direct.state().unwrap()), SplashState::Visible);
            assert_eq!(black_box(svc.metrics().unwrap()), valid_metrics);
            assert_eq!(black_box(direct.metrics().unwrap()), valid_metrics);
        }
    });
    assert_eq!(
        dispatch_allocs, 0,
        "steady-state ServiceSlots/Direct state() and metrics() dispatch must perform 0 heap allocations"
    );
}
