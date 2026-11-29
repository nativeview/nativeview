//! Regression guards for Slice 1B review findings: Adam7 point-sample coverage for non-power-of-two
//! ratios, overflow-safe box-filter accumulation on huge sources, no wake/re-decode loop for
//! over-budget images, and oversized buckets converging back onto the lock-free handle fast path.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_backend_skia::image_cache::{decode_png_scaled, DecodeMode, ImageCache, ImageLookup};
use nve_tables::tables::ImageFit;

#[path = "support/png_fixtures.rs"]
mod png_fixtures;
use png_fixtures::{make_split_png, SPLIT_BLUE, SPLIT_RED};

fn temp_png(tag: &str, png: &[u8]) -> (std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("nve_img_regress_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("img.png");
    std::fs::write(&path, png).expect("write temp PNG");
    let uri = format!("file://{}", path.display());
    (dir, uri)
}

#[test]
fn adam7_point_sampled_non_power_of_two_downscales_leave_no_transparent_pixels() {
    // `> 256²` targets take the point-sample path; these ratios previously dropped 26–41% of rows.
    for (w, h, max_edge) in [(600, 600, 512), (700, 500, 384), (1000, 900, 768)] {
        let img = decode_png_scaled(&make_split_png(w, h, true), Some(max_edge)).expect("Adam7");
        let transparent = img.rgba().as_chunks::<4>().0.iter().filter(|px| px[3] == 0).count();
        assert_eq!(transparent, 0, "{w}x{h}->{max_edge}: {transparent} unsampled pixels");
        let row = (img.height() / 2 * img.width()) as usize * 4;
        assert_eq!(&img.rgba()[row..row + 3], &SPLIT_RED);
        let last = row + (img.width() as usize - 1) * 4;
        assert_eq!(&img.rgba()[last..last + 3], &SPLIT_BLUE);
    }
}

#[test]
fn box_filter_sums_beyond_u32_decode_exact_average_without_overflow() {
    // 4200² -> 1×1 sums 17.6 M px per channel (> u32::MAX / 255), for both scan orders.
    for adam7 in [false, true] {
        let img = decode_png_scaled(&make_split_png(4200, 4200, adam7), Some(1)).expect("decode");
        assert_eq!((img.width(), img.height()), (1, 1));
        assert_eq!(img.rgba(), &[130, 30, 130, 255], "adam7={adam7}");
    }
}

#[test]
fn over_budget_async_decode_never_wakes_or_reports_resident() {
    let (dir, uri) = temp_png("budget", &make_split_png(1024, 768, false));
    // 512×384 RGBA = 768 KiB can never fit a 64 KiB budget.
    let cache = ImageCache::new(8, 64 * 1024);
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    cache.set_wake_sink(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::SeqCst);
    })));
    cache.set_decode_mode(DecodeMode::Async);
    let _ = cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert_eq!(cache.decode_count(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "rejected insert must not wake a repaint");
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.in_flight_count(), 0);
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_bucket_serves_placeholder_then_converges_to_fast_path_handle() {
    let (dir, uri) = temp_png("oversized", &make_split_png(1024, 768, false));
    let cache = ImageCache::new(16, 32 * 1024 * 1024);
    cache.set_wake_sink(Some(Arc::new(|| {})));
    cache.set_decode_mode(DecodeMode::Async);
    let _ = cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None);
    cache.drain_workers();

    // Shrinking 512 -> 64 (> 2× hysteresis) draws the 512 bucket now and schedules a 64 decode.
    match cache.lookup_or_enqueue_async(&uri, 64.0, 48.0, ImageFit::Contain, || None) {
        ImageLookup::Pending { placeholder } => {
            let (h, img) = placeholder.expect("oversized bucket drawn as placeholder");
            assert_eq!(h.expect("placeholder handle").bucket_px(), 512);
            assert_eq!(img.width(), 512);
        }
        other => panic!("expected Pending with oversized placeholder, got {other:?}"),
    }
    cache.drain_workers();
    assert_eq!(cache.decode_count(), 2);

    let handle = match cache.lookup_or_enqueue_async(&uri, 64.0, 48.0, ImageFit::Contain, || None) {
        ImageLookup::Hit { handle, exact, .. } => {
            assert!(exact);
            handle.expect("right-sized handle")
        }
        other => panic!("expected right-sized Hit, got {other:?}"),
    };
    assert_eq!(handle.bucket_px(), 64);
    assert!(cache.is_handle_live(handle) && handle.satisfies(64), "lock-free fast path again");
    assert_eq!(cache.decode_count(), 2, "no further decodes once converged");
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
