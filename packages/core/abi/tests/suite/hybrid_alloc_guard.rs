//! Allocation guard for the hybrid runtime: buffers handed to a null out-pointer are released,
//! never leaked; empty or impossible buffers and carrier decoding allocate nothing; and a hostile
//! declared length cannot make a decoder reserve memory in bulk.
use nativeview_abi::BinWriter;
use nativeview_abi::hybrid::{
    NvHybridOwnedBytes, NvHybridStatus, decode_array, decode_bin_arg, decode_bool, fail,
    nv_hybrid_alloc_bytes, nv_hybrid_free_bytes, store_bytes,
};

use nativeview_test_support::{AllocStats, measure_allocs};

#[test]
fn null_out_pointers_release_owned_buffers() {
    let ((), AllocStats { live_bytes: leaked, .. }) = measure_allocs(|| {
        // SAFETY: A null out-pointer is allowed; the message is dropped, not handed out.
        let status = unsafe {
            fail(
                std::ptr::null_mut(),
                NvHybridStatus::InvalidArg,
                "x".repeat(4096),
            )
        };
        assert_eq!(status, NvHybridStatus::InvalidArg as i32);
    });
    assert_eq!(leaked, 0);
    let ((), AllocStats { live_bytes: leaked, .. }) = measure_allocs(|| {
        // SAFETY: A null out-pointer is allowed; the buffer comes from `from_vec`.
        unsafe {
            store_bytes(
                std::ptr::null_mut(),
                NvHybridOwnedBytes::from_vec(vec![7; 4096]),
            )
        };
    });
    assert_eq!(leaked, 0);
    let ((), AllocStats { live_bytes: leaked, .. }) = measure_allocs(|| {
        let buf = NvHybridOwnedBytes::from_vec(Vec::with_capacity(256));
        assert!(buf.ptr.is_null(), "an empty vector crosses as `EMPTY`");
    });
    assert_eq!(leaked, 0, "its capacity is released, not handed out");
}

#[test]
fn empty_impossible_and_carrier_work_allocates_nothing() {
    let ((), AllocStats { live_bytes: leaked, allocs, .. }) = measure_allocs(|| {
        for buf in [
            nv_hybrid_alloc_bytes(0),
            nv_hybrid_alloc_bytes(usize::MAX),
        ] {
            assert!(buf.ptr.is_null());
            // SAFETY: `EMPTY` is always releasable.
            unsafe { nv_hybrid_free_bytes(buf) };
        }
    });
    assert_eq!((leaked, allocs), (0, 0));

    let mut grid = [[1u8; 33]; 2];
    grid[0][7] = 0;
    let (decoded, AllocStats { allocs, .. }) =
        measure_allocs(|| decode_array(grid, |row| decode_array(row, decode_bool)));
    assert_eq!(allocs, 0);
    assert_eq!(decoded.map(|g| g[0][7]), Ok(false));

    let ((), AllocStats { live_bytes: leaked, allocs, .. }) = measure_allocs(|| {
        let buf = nv_hybrid_alloc_bytes(1024);
        // SAFETY: Allocated by `nv_hybrid_alloc_bytes`, released once.
        unsafe { nv_hybrid_free_bytes(buf) };
    });
    assert_eq!((leaked, allocs), (0, 1));
}

#[test]
fn a_hostile_declared_length_cannot_reserve_in_bulk() {
    // 50 000 one-byte `Null`s: a 250 KB input claiming 50 000 elements of 4 KiB (200 MB).
    let mut w = BinWriter::new();
    w.array(|a| (0..50_000).for_each(|_| a.item().null()));
    let hostile = w.finish().expect("encodes");

    let (decoded, AllocStats { largest, .. }) =
        measure_allocs(|| decode_bin_arg::<Vec<[u8; 4096]>>(&hostile));
    assert!(decoded.is_err());
    assert!(largest <= 64 * 1024, "reserved {largest} bytes up front");

    let (decoded, AllocStats { largest, .. }) =
        measure_allocs(|| decode_bin_arg::<Vec<Vec<String>>>(&hostile));
    assert!(decoded.is_err());
    assert!(largest <= 64 * 1024, "reserved {largest} bytes up front");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn direct_async_copy_bridge_is_zero_alloc_for_empty_and_single_alloc_owned_buf_for_payload() {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use nativeview_abi::{
        direct_async_copy_after_start, direct_async_copy_create, direct_async_copy_trampoline,
        direct_async_release_buf, HostRequestId, NvOwnedBuf,
    };

    static RECEIVED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn on_done(
        _ctx: *mut c_void,
        _req_id: HostRequestId,
        _status: i32,
        buf: NvOwnedBuf,
    ) {
        RECEIVED.fetch_add(1, Ordering::SeqCst);
        unsafe { direct_async_release_buf(buf) };
    }

    RECEIVED.store(0, Ordering::SeqCst);
    // 1. Empty payload round-trip uses the lock-free inline pool: 0 heap allocations, 0 leaks.
    let ((), AllocStats { allocs, live_bytes, .. }) = measure_allocs(|| {
        for i in 1..=32u64 {
            let b = unsafe { direct_async_copy_create(Some(on_done), std::ptr::null_mut()) };
            assert!(!b.is_null());
            unsafe { direct_async_copy_trampoline(b, i, 0, std::ptr::null(), 0) };
            assert_eq!(unsafe { direct_async_copy_after_start(b, 0) }, 0);
        }
    });
    assert_eq!(RECEIVED.load(Ordering::SeqCst), 32);
    assert_eq!((allocs, live_bytes), (0, 0), "empty direct_async_copy must allocate 0 bytes");

    // 2. Non-empty payload allocates exactly 1 NvSharedBytes per call (0 bridge Box alloc, 0 leaks).
    let payload = [0x5Au8; 128];
    let ((), AllocStats { allocs, live_bytes, .. }) = measure_allocs(|| {
        for i in 1..=16u64 {
            let b = unsafe { direct_async_copy_create(Some(on_done), std::ptr::null_mut()) };
            assert!(!b.is_null());
            unsafe {
                direct_async_copy_trampoline(b, i, 0, payload.as_ptr(), payload.len());
            }
            assert_eq!(unsafe { direct_async_copy_after_start(b, 0) }, 0);
        }
    });
    assert_eq!(RECEIVED.load(Ordering::SeqCst), 48);
    assert_eq!((allocs, live_bytes), (16, 0), "16 non-empty calls must do exactly 16 NvSharedBytes allocs and 0 leaks");
}
