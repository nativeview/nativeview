//! `CountingAlloc` guard: steady-state `nativeview-media-picker` calls make zero heap allocations.

mod support;

use std::hint::black_box;

use nativeview_media_picker::MediaPicker;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn media_picker_steady_state_is_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let (store, node) = support::store_with_row(7);
    let (sum, allocs) = count_allocs(|| {
        (0..64u32)
            .map(|_| {
                store
                    .try_row::<MediaPicker>(black_box(node))
                    .map_or(0, |row| row.picker_id().0)
            })
            .sum::<u32>()
    });
    assert_eq!(sum, 64 * 7);
    assert_eq!(
        allocs, 0,
        "`MediaPicker` row reads must make 0 heap allocations"
    );

    let (_host, ops) = support::host_ops();
    let client = support::client(&ops);
    // Warm up one call so lazy OS mutex/TLS init is excluded from the steady-state count.
    let _ = client.capabilities();
    let (ok, allocs) = count_allocs(|| {
        (0..64).all(|_| {
            black_box(&client)
                .capabilities()
                .map(|c| c.supports_photo_picker && c.supports_embedded_picker)
                .unwrap_or(false)
        })
    });
    assert!(ok);
    assert_eq!(
        allocs, 0,
        "Direct-FFI `capabilities` dispatch must make 0 heap allocations"
    );
}
