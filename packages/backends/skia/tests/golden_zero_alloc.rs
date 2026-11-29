//! Global-allocator (`CountingAlloc`) zero-allocation hot-path guard for
//! `nve_backend_skia::golden::diff_pixel_buffers` (`[INV:bench-and-alloc-guards]`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_abi::ColorRgba;
use nve_backend_skia::golden::{GoldenDiffConfig, MaskRegion, diff_pixel_buffers};
use nve_backend_skia::raster::PixelBuffer;

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Delegates directly to `System` while counting opted-in thread allocations.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards valid layout to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards pointer and layout previously allocated by `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards valid realloc arguments to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    let _ = COUNTING.try_with(|c| c.set(true));
    let out = f();
    let _ = COUNTING.try_with(|c| c.set(false));
    (out, ALLOC_COUNT.load(Ordering::SeqCst))
}

#[test]
fn diff_pixel_buffers_720p_yiq_aa_with_two_masks_allocates_zero_bytes() {
    // Positive control probe: prove CountingAlloc detects real heap allocations.
    let (_, probe) = count_allocs(|| black_box(vec![7u8; 128]));
    assert!(
        probe >= 1,
        "CountingAlloc positive control probe must record real allocations"
    );

    let (w, h) = (1280u32, 720u32);
    let mut expected = PixelBuffer::new_transparent_rgba(w, h);
    expected.fill_rect_rgba(0, 0, 640, 720, ColorRgba::rgba(15, 23, 42, 255));
    expected.fill_rect_rgba(640, 0, 1280, 720, ColorRgba::rgba(241, 245, 249, 255));

    let mut actual = expected.clone();
    // Introduce 1px AA edge column at x=640 + dynamic diffs inside both masked regions.
    for y in 0..h {
        actual.set_rgba(640, y, 128, 134, 146, 255);
    }
    actual.fill_rect_rgba(16, 16, 176, 48, ColorRgba::rgba(255, 120, 40, 200));
    actual.fill_rect_rgba(1100, 660, 1260, 704, ColorRgba::rgba(56, 189, 248, 180));

    let config = GoldenDiffConfig::cross_os_perceptual()
        .with_mask(MaskRegion::new(16, 16, 160, 32))
        .with_mask(MaskRegion::new(1100, 660, 160, 44));

    let (report, allocs_no_diff_buf) = count_allocs(|| {
        diff_pixel_buffers(
            black_box(&expected),
            black_box(&actual),
            black_box(&config),
            None,
        )
        .expect("720p golden diff")
    });
    assert!(
        report.passed
            && report.aa_ignored_pixels == 720
            && report.masked_pixels == 160 * 32 + 160 * 44,
        "unexpected 720p report: {report:?}"
    );
    assert_eq!(
        allocs_no_diff_buf, 0,
        "diff_pixel_buffers over 1280x720 RGBA with YiqAntiAliased + 2 MaskRegions must allocate 0 bytes"
    );

    // Pre-sized diff output buffer must also perform 0 heap allocations.
    let mut diff_out = PixelBuffer::new_transparent_rgba(w, h);
    let (report_with_buf, allocs_with_diff_buf) = count_allocs(|| {
        diff_pixel_buffers(
            black_box(&expected),
            black_box(&actual),
            black_box(&config),
            Some(&mut diff_out),
        )
        .expect("720p golden diff with pre-sized diff_out")
    });
    assert!(report_with_buf.passed);
    assert_eq!(
        allocs_with_diff_buf, 0,
        "diff_pixel_buffers with pre-sized diff_out must allocate 0 bytes"
    );
}
