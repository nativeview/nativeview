//! Allocation guard for the hybrid runtime: buffers handed to a null out-pointer are released,
//! never leaked; empty or impossible buffers and carrier decoding allocate nothing; and a hostile
//! declared length cannot make a decoder reserve memory in bulk.
#![cfg(feature = "wire")]


use nativeview_abi::BinWriter;
use nativeview_abi::hybrid::{
    NvHybridOwnedBytes, NvHybridStatus, decode_array, decode_bin_arg, decode_bool, fail,
    nv_hybrid_alloc_bytes, nv_hybrid_free_bytes, store_bytes,
};

use nativeview_test_support::{AllocStats, measure_allocs};
nativeview_test_support::install_counting_allocator!();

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
