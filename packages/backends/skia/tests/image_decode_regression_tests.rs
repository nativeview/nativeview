//! Regression guards for Slice 1B review findings: Adam7 point-sample coverage for non-power-of-two
//! ratios, overflow-safe box-filter accumulation on huge sources, no wake/re-decode loop for
//! over-budget images, and oversized buckets converging back onto the lock-free handle fast path.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_backend_skia::gpu::MemoryPressureLevel;
use nve_backend_skia::image_cache::{
    decode_png_scaled, DecodeMode, ImageCache, ImageLookup, ManualClock, FAILED_DECODE_RETRY_MS,
};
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

const RETRY: std::time::Duration = std::time::Duration::from_millis(FAILED_DECODE_RETRY_MS as u64);

/// An async cache counting wakes, on a [`ManualClock`] (time moves only when a test advances it).
fn counting_cache(max_entries: usize, max_bytes: usize) -> (ImageCache, Arc<AtomicUsize>, Arc<ManualClock>) {
    let cache = ImageCache::new(max_entries, max_bytes);
    let clock = Arc::new(ManualClock::default());
    cache.set_manual_clock(clock.clone());
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    cache.set_wake_sink(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::SeqCst);
    })));
    cache.set_decode_mode(DecodeMode::Async);
    (cache, wakes, clock)
}

#[test]
fn over_budget_decode_wakes_once_then_converges_on_a_bucket_that_fits() {
    let (dir, uri) = temp_png("budget", &make_split_png(1024, 768, false));
    // 512×384 RGBA = 768 KiB can never fit a 64 KiB budget; 128×96 (48 KiB) can.
    let (cache, wakes, _) = counting_cache(8, 64 * 1024);
    let _ = cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert_eq!(cache.len(), 0, "the over-budget buffer is never resident");
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "one repaint to request a fitting bucket");
    cache.clear_wake_pending();

    // The repaint now knows the natural size and clamps the request to the budget.
    let _ = cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert_eq!(cache.len(), 1);
    match cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None) {
        ImageLookup::Hit { image, .. } => assert_eq!((image.width(), image.height()), (128, 96)),
        other => panic!("expected the clamped bucket to hit, got {other:?}"),
    }
    assert_eq!(cache.decode_count(), 2, "no decode loop");
    assert_eq!(cache.in_flight_count(), 0);
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generation_bump_wakes_exactly_once_and_moderate_trim_never_wakes() {
    let (cache, wakes, _) = counting_cache(8, 1024 * 1024);
    cache.trim_memory(MemoryPressureLevel::Moderate);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    cache.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "fenced decodes must be re-requested by one repaint");
    cache.clear_wake_pending();
    cache.clear();
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    cache.shutdown();
}

#[test]
fn undecodable_source_is_never_re_decoded_within_a_generation() {
    let dir = std::env::temp_dir().join(format!("nve_img_regress_corrupt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("corrupt.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\nnot really a png at all").expect("write");
    let uri = format!("file://{}", path.display());
    let (cache, _, clock) = counting_cache(8, 1024 * 1024);
    let _ = cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None);
    cache.drain_workers();
    for _ in 0..5 {
        clock.advance(RETRY / 10); // still inside the backoff (5 × RETRY/10 < RETRY)
        assert!(matches!(
            cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
            ImageLookup::Failed
        ));
        assert_eq!(cache.in_flight_count(), 0, "a known failure is never enqueued again");
    }
    // A new generation forgets failures (the source may have been fixed).
    cache.trim_memory(MemoryPressureLevel::Critical);
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Pending { .. }
    ));
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_source_is_retried_after_the_backoff_and_loads_once_fixed() {
    let dir = std::env::temp_dir().join(format!("nve_img_regress_retry_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("late.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\npartially written").expect("write");
    let uri = format!("file://{}", path.display());
    let (cache, _, clock) = counting_cache(8, 1024 * 1024);
    let _ = cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Failed
    ));
    // The writer finishes; after the backoff the transient failure is retried and the image loads.
    std::fs::write(&path, make_split_png(128, 128, false)).expect("finish file");
    clock.advance(RETRY - std::time::Duration::from_nanos(1));
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Failed
    ));
    clock.advance(std::time::Duration::from_nanos(1));
    let _ = cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Hit { .. }
    ));
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn requests_before_dimensions_are_known_share_one_decode() {
    let (dir, uri) = temp_png("unknown_dims", &make_split_png(4000, 3000, false));
    let (cache, _, _) = counting_cache(16, 64 * 1024 * 1024);
    // Different boxes quantize to different aspect-blind guesses; they must coalesce. Workers are
    // held so the first decode cannot finish (and reveal dimensions) before the second request.
    cache.hold_workers(true);
    let _ = cache.lookup_or_enqueue_async(&uri, 200.0, 400.0, ImageFit::Contain, || None);
    let _ = cache.lookup_or_enqueue_async(&uri, 600.0, 300.0, ImageFit::Contain, || None);
    assert_eq!(cache.in_flight_count(), 1);
    cache.hold_workers(false);
    cache.drain_workers();
    assert_eq!(cache.decode_count(), 1);
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inline_bytes_reveal_natural_size_before_any_decode() {
    let png = make_split_png(1024, 768, false);
    let (cache, _, _) = counting_cache(16, 64 * 1024 * 1024);
    let key = "nve-res://enc/inline-test";
    let _ = cache.lookup_or_enqueue_async(key, 200.0, 400.0, ImageFit::Contain, || Some(&png[..]));
    assert_eq!(cache.peek_cached_dimensions(key), Some((1024, 768)));
    cache.drain_workers();
    match cache.lookup_or_enqueue_async(key, 200.0, 400.0, ImageFit::Contain, || Some(&png[..])) {
        ImageLookup::Hit { exact, image, .. } => {
            assert!(exact, "the aspect-aware bucket was decoded directly");
            assert_eq!(image.width(), 256);
        }
        other => panic!("expected an exact hit, got {other:?}"),
    }
    assert_eq!(cache.decode_count(), 1);
    cache.shutdown();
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

#[test]
fn drain_returns_only_after_every_wake_was_delivered() {
    let (dir, uri) = temp_png("wake_order", &make_split_png(256, 256, false));
    let cache = Arc::new(ImageCache::new(8, 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Async);
    // Inside the sink the job has already released its key (a repaint re-requests instead of
    // joining a finished job) but is still active (so `drain_workers` cannot return before it).
    let at_wake = Arc::new(std::sync::Mutex::new(None));
    let (weak, seen) = (Arc::downgrade(&cache), Arc::clone(&at_wake));
    cache.set_wake_sink(Some(Arc::new(move || {
        if let Some(cache) = weak.upgrade() {
            *seen.lock().unwrap() = Some((cache.in_flight_count(), cache.active_decode_count()));
        }
    })));
    let _ = cache.lookup_or_enqueue_async(&uri, 128.0, 128.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert_eq!(*at_wake.lock().unwrap(), Some((0, 1)), "(in-flight keys, active jobs) at wake time");
    assert_eq!(cache.active_decode_count(), 0);
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[should_panic(expected = "held workers")]
fn draining_held_workers_panics_instead_of_hanging() {
    let (dir, uri) = temp_png("held_drain", &make_split_png(64, 64, false));
    let (cache, _, _) = counting_cache(8, 1024 * 1024);
    cache.hold_workers(true);
    let _ = cache.lookup_or_enqueue_async(&uri, 32.0, 32.0, ImageFit::Contain, || None);
    let _ = std::fs::remove_dir_all(&dir);
    cache.drain_workers();
}

#[test]
#[should_panic(expected = "held workers")]
fn holding_workers_while_one_decodes_and_another_is_queued_panics_on_drain() {
    let (dir, a) = temp_png("held_active_a", &make_split_png(2048, 1536, false));
    let (_, b) = temp_png("held_active_b", &make_split_png(64, 64, false));
    let (cache, _, _) = counting_cache(8, 64 * 1024 * 1024);
    let _ = cache.lookup_or_enqueue_async(&a, 512.0, 384.0, ImageFit::Contain, || None);
    cache.hold_workers(true);
    let _ = cache.lookup_or_enqueue_async(&b, 32.0, 32.0, ImageFit::Contain, || None);
    let _ = std::fs::remove_dir_all(&dir);
    cache.drain_workers();
}

#[test]
fn a_failed_decode_wakes_then_wakes_again_when_its_backoff_ends() {
    let dir = std::env::temp_dir().join(format!("nve_img_regress_fail_wake_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("late.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\nnot yet").expect("write");
    let uri = format!("file://{}", path.display());
    let (cache, wakes, clock) = counting_cache(8, 1024 * 1024);
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Pending { .. }
    ));
    cache.drain_workers();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the failure repaints the pending placeholder");
    cache.clear_wake_pending();
    // The repaint sees the failure, which schedules the retry wake for the end of the backoff.
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Failed
    ));
    std::fs::write(&path, make_split_png(128, 128, false)).expect("finish file");
    clock.advance(RETRY - std::time::Duration::from_nanos(1));
    cache.drain_workers();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "no wake inside the backoff");
    clock.advance(std::time::Duration::from_nanos(1));
    cache.drain_workers();
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "the backoff end repaints without any other redraw");
    cache.clear_wake_pending();
    let _ = cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None);
    cache.drain_workers();
    assert!(matches!(
        cache.lookup_or_enqueue_async(&uri, 64.0, 64.0, ImageFit::Contain, || None),
        ImageLookup::Hit { .. }
    ));
    assert_eq!(wakes.load(Ordering::SeqCst), 3);
    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
