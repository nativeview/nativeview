//! Zero-allocation steady-state guards (`CountingAlloc`) for `nativeview-companion`:
//! URI scheme classification, `is_guest_active` C ABI / Rust check, and idle `SurfaceRuntime`
//! ticks on both `CompanionLauncherApp` and `DevSheetApp`.

use std::sync::Arc;

use nativeview_abi::{NvStrSlice, SurfaceId};
use nativeview_companion::c_api::{
    nv_companion_create, nv_companion_destroy, nv_companion_is_guest_active,
};
use nativeview_companion::{classify_uri_scheme, CompanionController, UriSchemeKind};
use nativeview_engine::Viewport;
use nativeview_test_support::measure_allocs;
use nv_runtime::SurfaceRuntime;

nativeview_test_support::install_counting_allocator!();

#[test]
fn uri_classify_and_guest_active_checks_are_zero_alloc() {
    // Positive control: prove CountingAlloc detects real allocations.
    let ((), ctrl) = measure_allocs(|| {
        let b = std::hint::black_box(Box::new([7u64; 8]));
        drop(b);
    });
    assert!(ctrl.allocs >= 1, "positive control must record >= 1 alloc");

    let controller = CompanionController::in_memory();
    // SAFETY: Valid empty NvStrSlice creates an in-memory handle.
    let handle = unsafe { nv_companion_create(NvStrSlice::from_str(""), 0) };
    assert!(!handle.is_null());

    let samples = [
        ("nv://home", UriSchemeKind::NvHome),
        ("nv://open?url=https%3A%2F%2Fnativeview.org", UriSchemeKind::NvOpen),
        ("nv://pair?host=127.0.0.1&quic=8091", UriSchemeKind::NvPair),
        ("https://nativeview.org/docs", UriSchemeKind::Https),
        ("http://127.0.0.1:8080/docs", UriSchemeKind::Http),
        ("file:///etc/passwd", UriSchemeKind::Unknown),
    ];

    let ((), stats) = measure_allocs(|| {
        for _ in 0..100 {
            for &(raw, expected) in &samples {
                assert_eq!(classify_uri_scheme(raw), expected);
            }
            assert!(!controller.is_guest_active());
            // SAFETY: `handle` is live for the scope of this test.
            assert_eq!(unsafe { nv_companion_is_guest_active(handle) }, 0);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "classify_uri_scheme + is_guest_active must allocate 0 times (got {stats:?})"
    );

    // SAFETY: `handle` created above, destroyed once.
    unsafe { nv_companion_destroy(handle) };
}

#[test]
fn steady_state_idle_launcher_and_dev_sheet_ticks_are_zero_alloc() {
    let controller = CompanionController::in_memory();
    let vp = Viewport {
        width: 480.0,
        height: 840.0,
        scale_factor: 2.0,
    };

    let mut primary = SurfaceRuntime::new(SurfaceId::new(1, 0), vp);
    let mut dev_sheet = SurfaceRuntime::new(SurfaceId::new(2, 0), vp);

    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    controller
        .attach_dev_sheet(Some(dev_sheet.weak_ref()))
        .expect("attach dev sheet");

    // Warm up initial mount, layout, and publish on both surfaces.
    for i in 1..=4u64 {
        let _ = primary.tick_ex(1.0 / 60.0, i * 16).expect("primary warmup");
        let _ = dev_sheet.tick_ex(1.0 / 60.0, i * 16).expect("dev warmup");
    }

    let ((), stats) = measure_allocs(|| {
        for i in 0..20u64 {
            let now = 100 + i * 16;
            let p_out = primary.tick_ex(1.0 / 60.0, now).expect("primary idle");
            let d_out = dev_sheet.tick_ex(1.0 / 60.0, now).expect("dev idle");
            assert!(!p_out.changed);
            assert!(!d_out.changed);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state idle CompanionLauncherApp + DevSheetApp ticks must allocate 0 times (got {stats:?})"
    );
    drop(Arc::clone(&controller));
}

#[test]
fn open_to_loading_frame_owner_thread_completes_without_blocking() {
    let origin = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stalled origin");
    let target = format!("http://{}/docs", origin.local_addr().expect("local addr"));
    let loading = CompanionController::new(nativeview_companion::CompanionConfig {
        allow_local_dev: true,
        ..nativeview_companion::CompanionConfig::default()
    });
    let mut surface = SurfaceRuntime::new(
        SurfaceId::new(3, 0),
        Viewport {
            width: 480.0,
            height: 840.0,
            scale_factor: 2.0,
        },
    );
    loading
        .attach_primary(surface.weak_ref())
        .expect("attach primary");
    surface.tick_ex(1.0 / 60.0, 16).expect("warmup tick");
    let ((), stats) = measure_allocs(|| {
        loading.open_url(&target).expect("open_url");
        surface.tick_ex(1.0 / 60.0, 32).expect("loading tick");
    });
    loading.go_home().expect("go_home");
    assert!(
        stats.allocs < 2048,
        "open-to-loading-frame should stay bounded on the owner thread (got {stats:?})"
    );
}
