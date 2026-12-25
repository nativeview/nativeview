//! Positive-controlled zero-allocation steady-state guards for `nativeview-updater`.
//!
//! Invariant scope: throttled progress checks, idle cooldown checks, phase queries, and idle
//! `cancel_download` Direct-FFI wire dispatches allocate zero heap bytes in steady state.
//! Emitted `update_progress` events (rate-limited to `<= 10 Hz` / `PROGRESS_MIN_INTERVAL_MS = 100ms`
//! or `>= 64 KiB` deltas) intentionally allocate once per emitted event to own `update_id: String`
//! across the async event queue boundary.

use std::sync::Arc;

use nativeview_codec::{ByteSink, ByteWriter};
use nativeview_test_support::count_allocs;
use nativeview_updater::spec::wire::dispatch_updater_wire;
use nativeview_updater::{
    DirectUpdaterEngine, NV_MOD_UPDATER_METHOD_CANCEL_DOWNLOAD, ProgressThrottle,
    UpdateCheckOptions, UpdatePhase, UpdaterHybrid, UpdaterRouter,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn throttled_progress_and_idle_checks_allocate_zero_bytes() {
    // Positive control: verify CountingAlloc observes heap allocations.
    let (_, probe) = count_allocs(|| {
        let boxed = Box::new([7u8; 64]);
        std::hint::black_box(&boxed);
    });
    assert!(
        probe > 0,
        "CountingAlloc positive control must observe heap allocations"
    );

    let router = Arc::new(UpdaterRouter::builder().build());
    let mut engine = DirectUpdaterEngine::new(
        router,
        std::env::temp_dir().join("nv_updater_zero_alloc"),
        "1.0.0",
    );

    // Prime the first progress emission and first check timestamp outside the zero-alloc region.
    assert!(engine.record_download_progress_at(
        "upd-1",
        1024,
        Some(1_000_000),
        false,
        1_000,
        false
    ));
    let opts = UpdateCheckOptions {
        channel: None,
        force: false,
        include_ota: true,
        include_native: true,
        allow_prerelease: false,
    };
    assert!(engine.check_sync_at(&opts, 5_000, 1_700_000_000).unwrap().is_none());

    // 1. ProgressThrottle pure hot path: 100 throttled updates allocate 0 bytes.
    let mut throttle = ProgressThrottle::new(0);
    assert!(throttle.should_emit_at(1_000, 1_024, false));
    let (throttled_emits, throttle_allocs) = count_allocs(|| {
        let mut emits = 0usize;
        for step in 1..=100u64 {
            // Within 100ms interval and < 65536 byte delta -> throttled.
            if throttle.should_emit_at(1_000 + (step % 50), 1_024 + step * 128, false) {
                emits += 1;
            }
        }
        emits
    });
    assert_eq!(throttled_emits, 0);
    assert_eq!(
        throttle_allocs, 0,
        "throttled ProgressThrottle evaluations must allocate 0 bytes"
    );

    // 2. DirectUpdaterEngine::record_download_progress_at when throttled allocates 0 bytes.
    let (engine_emits, progress_allocs) = count_allocs(|| {
        let mut emits = 0usize;
        for step in 1..=64u64 {
            if engine.record_download_progress_at(
                "upd-1",
                1024 + step * 256,
                Some(1_000_000),
                true,
                1_000 + step, // < 100ms elapsed and delta <= 16 KiB < 64 KiB
                false,
            ) {
                emits += 1;
            }
        }
        emits
    });
    assert_eq!(engine_emits, 0);
    assert_eq!(
        progress_allocs, 0,
        "throttled DirectUpdaterEngine progress updates must allocate 0 bytes"
    );

    // 3. Idle cooldown checks & phase queries allocate 0 bytes.
    let (idle_ok, idle_allocs) = count_allocs(|| {
        let mut ok_count = 0usize;
        for i in 0..64u64 {
            assert!(engine.is_check_cooled_down(5_000 + i * 100, false));
            assert_eq!(engine.current_phase(), UpdatePhase::UpToDate);
            let res = engine.check_sync_at(&opts, 5_000 + i * 100, 1_700_000_000);
            if matches!(res, Ok(None)) {
                ok_count += 1;
            }
            engine.cancel_download("upd-idle").unwrap();
        }
        ok_count
    });
    assert_eq!(idle_ok, 64);
    assert_eq!(
        idle_allocs, 0,
        "idle cooldown checks and idle cancel_download must allocate 0 bytes"
    );

    // 4. Direct-FFI wire dispatch for idle cancel_download allocates 0 bytes.
    let mut req = ByteWriter::new();
    req.put_str("upd-idle").unwrap();
    let wire_req = req.as_slice().to_vec();
    let (_, wire_allocs) = count_allocs(|| {
        for _ in 0..32 {
            let mut reply_len = 0usize;
            dispatch_updater_wire(
                &mut engine,
                NV_MOD_UPDATER_METHOD_CANCEL_DOWNLOAD,
                &wire_req,
                |reply| reply_len += reply.len(),
            )
            .unwrap();
            assert_eq!(reply_len, 0);
        }
    });
    assert_eq!(
        wire_allocs, 0,
        "idle cancel_download wire dispatch must allocate 0 bytes"
    );
}
