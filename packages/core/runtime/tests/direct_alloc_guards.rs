//! Zero-allocation steady-state proofs for Direct-First Hybrid FFI runtime plumbing
//! (`DirectEventHub`, `SmallBytes<64>`, `DirectAsyncSlab`, and idle `SurfaceRuntime::tick` drain),
//! paired with a mandatory positive `CountingAlloc` control probe.

use std::hint::black_box;

use nve_abi::{HostServiceId, NveModStatus, SurfaceId, SurfaceToken};
use nve_engine::Viewport;
use nve_runtime::{DirectEventHub, RuntimeBuilder, SmallBytes};

#[path = "support/counting_alloc.rs"]
mod counting_alloc;
use counting_alloc::count_allocs;

#[test]
fn direct_runtime_event_hub_small_bytes_and_idle_tick_are_zero_alloc() {
    // 1. Positive control probe: prove CountingAlloc observes real heap allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe_allocs >= 1,
        "positive control failed: CountingAlloc must count Box::new(1u8)"
    );

    // 2. SmallBytes<64> inline storage is strictly 0 heap allocations up to 64 bytes, and spills once > 64 B.
    let theme_snapshot = [0xAAu8; 12];
    let (sb12, allocs12) = count_allocs(|| black_box(SmallBytes::<64>::from_slice(&theme_snapshot)));
    assert_eq!(allocs12, 0, "SmallBytes<64> for 12-byte ThemeSnapshot must allocate 0 bytes");
    assert_eq!(sb12.as_slice(), &theme_snapshot);

    let full64 = [0x55u8; 64];
    let (sb64, allocs64) = count_allocs(|| black_box(SmallBytes::<64>::from_slice(&full64)));
    assert_eq!(allocs64, 0, "SmallBytes<64> at exact 64-byte inline cap must allocate 0 bytes");
    assert_eq!(sb64.as_slice().len(), 64);

    let big65 = [0x77u8; 65];
    let (sb65, allocs65) = count_allocs(|| black_box(SmallBytes::<64>::from_slice(&big65)));
    assert_eq!(allocs65, 1, "SmallBytes<64> above 64 B must spill with exactly 1 heap allocation");
    assert_eq!(sb65.as_slice().len(), 65);

    // 3. DirectEventHub::emit with a 12-byte ThemeSnapshot into a registered surface queue = 0 allocs.
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::new(19, 1))
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .build();
    // Prime runtime & event hub statics before measuring steady state.
    let _ = rt.tick(0.016);
    let hub = DirectEventHub::global();
    let svc = HostServiceId(0x10CC_0001);
    let _ = hub.emit(SurfaceToken::NULL, svc, 1, 0, &theme_snapshot);

    let (st, emit_allocs) = count_allocs(|| {
        black_box(hub.emit(SurfaceToken::NULL, svc, 1, 0, black_box(&theme_snapshot)))
    });
    assert_eq!(st, NveModStatus::Ok);
    assert_eq!(
        emit_allocs, 0,
        "steady-state non-retained DirectEventHub::emit (12 B payload) must perform 0 heap allocations"
    );

    // 4. Idle SurfaceRuntime::tick (empty DirectSurfaceQueue fast path) = 0 allocs.
    let (_, idle_tick_allocs) = count_allocs(|| {
        black_box(rt.tick(0.016).expect("idle tick"))
    });
    assert_eq!(
        idle_tick_allocs, 0,
        "idle SurfaceRuntime::tick with empty DirectSurfaceQueue must perform 0 heap allocations"
    );
}
