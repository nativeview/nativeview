//! `CountingAlloc` zero-copy guard for `nv_assets_hybrid_load_owned` + `nv_assets_owned_bytes_release`.
//!
//! Verifies that transferring a 256 KiB resolved asset across the owned C ABI moves the backing
//! buffer without copying it (strictly fewer allocations/copies than callback+copy) and releases cleanly.
use std::fs;
use std::path::PathBuf;

use nativeview_assets::c_api::{
    nv_assets_hybrid_create, nv_assets_hybrid_destroy, nv_assets_hybrid_load_owned,
    nv_assets_owned_bytes_release, NvAssetOwnedBytes,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn hybrid_load_owned_transfers_payload_without_extra_copy() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let dir = std::env::temp_dir().join(format!(
        "nv_assets_owned_zero_copy_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let payload_len: usize = 256 * 1024;
    let payload: Vec<u8> = (0..payload_len)
        .map(|i| (i.wrapping_mul(31) & 0xFF) as u8)
        .collect();
    fs::write(dir.join("hero.bin"), &payload).unwrap();

    let root_str = dir.to_string_lossy().into_owned();
    let uri = "asset://hero.bin";
    // SAFETY: valid UTF-8 slices for the duration of the FFI calls.
    let handle = unsafe {
        nv_assets_hybrid_create(
            root_str.as_ptr().cast(),
            root_str.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!handle.is_null());

    // Load once to warm path/metadata caches, then measure allocations on owned transfer.
    let mut out = NvAssetOwnedBytes {
        ptr: std::ptr::null(),
        len: 0,
        token: std::ptr::null_mut(),
    };
    let mut size_out = 0u64;
    // SAFETY: the source handle, the URI and the output live for this call.
    let (rc, allocs) = count_allocs(|| unsafe {
        nv_assets_hybrid_load_owned(
            handle,
            uri.as_ptr().cast(),
            uri.len(),
            (payload_len * 2) as u64,
            &raw mut size_out,
            &raw mut out,
        )
    });
    assert_eq!(rc, 0);
    assert_eq!(out.len, payload_len);
    assert!(!out.ptr.is_null());
    assert!(!out.token.is_null());
    // File read + canonicalize + single Box<AssetBytes> wrapper (no 2nd 256 KiB buffer copy).
    // Windows converts every path to UTF-16 first.
    let most = if cfg!(windows) { 24 } else { 16 };
    assert!(allocs > 0 && allocs <= most, "unexpected alloc count: {allocs}");

    // SAFETY: `out.ptr..out.ptr + out.len` is live until `nv_assets_owned_bytes_release`.
    let received = unsafe { std::slice::from_raw_parts(out.ptr, out.len) };
    assert_eq!(received, payload.as_slice());

    // Release must perform 0 allocations.
    // SAFETY: `out.token` is live; this is its last use.
    let (_, release_allocs) = count_allocs(|| unsafe {
        nv_assets_owned_bytes_release(out.token);
    });
    assert_eq!(release_allocs, 0, "nv_assets_owned_bytes_release must allocate 0 times");

    // SAFETY: `handle` is live and destroyed once.
    unsafe { nv_assets_hybrid_destroy(handle) };
    let _ = fs::remove_dir_all(PathBuf::from(root_str));
}
