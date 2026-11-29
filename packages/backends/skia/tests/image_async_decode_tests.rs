//! Integration tests & `CountingAlloc` peak-RAM guards (`[INV:bench-and-alloc-guards]`) for
//! Slice 1B: zero-copy streaming PNG downscale, bounded Adam7 OOM guard, quantized bucket
//! hysteresis, generation-fenced async worker pool + re-entrant wake safety, natural-dimension
//! `ImageFit` placement, `ImageSrc::EncodedBytes` re-hydration after `Critical` trim, and
//! `SkiaTableRegistry::trim_memory` propagation.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use flate2::write::ZlibEncoder;
use flate2::Compression;
use nve_backend_skia::gpu::MemoryPressureLevel;
use nve_backend_skia::image_cache::{
    compute_image_placement_scaled, decode_png_scaled, encode_rgb_png, DecodeMode, ImageCache,
    ImageLookup,
};
use nve_backend_skia::table_system::{SkiaSystemPaintCtx, SkiaTableRegistry, SkiaTableSystem};
use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore, TableSlot};
use nve_tables::tables::ImageFit;

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);
static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[inline]
fn track_live_add(bytes: usize) {
    let cur = LIVE_BYTES.fetch_add(bytes, Ordering::Relaxed) + bytes;
    let mut peak = PEAK_BYTES.load(Ordering::Relaxed);
    while cur > peak {
        match PEAK_BYTES.compare_exchange_weak(peak, cur, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => peak = actual,
        }
    }
}

#[inline]
fn track_live_sub(bytes: usize) {
    let _ = LIVE_BYTES.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
        Some(cur.saturating_sub(bytes))
    });
}

// SAFETY: Delegates directly to `std::alloc::System`; `try_with` prevents TLS teardown panics.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            track_live_add(layout.size());
        }
        // SAFETY: Forwards valid layout to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            track_live_sub(layout.size());
        }
        // SAFETY: Forwards pointer and layout previously allocated by `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            if new_size >= layout.size() {
                track_live_add(new_size - layout.size());
            } else {
                track_live_sub(layout.size() - new_size);
            }
        }
        // SAFETY: Forwards valid args to `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    LIVE_BYTES.store(0, Ordering::SeqCst);
    PEAK_BYTES.store(0, Ordering::SeqCst);
    let _ = COUNTING.try_with(|c| c.set(true));
    let out = f();
    let _ = COUNTING.try_with(|c| c.set(false));
    (
        out,
        ALLOC_COUNT.load(Ordering::SeqCst),
        PEAK_BYTES.load(Ordering::SeqCst),
    )
}

fn make_split_rgb_png(width: u32, height: u32) -> Vec<u8> {
    // Left half red (240, 20, 20), right half blue (20, 40, 240).
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        let row = &mut rgb[y * w * 3..(y + 1) * w * 3];
        for x in 0..w {
            let base = x * 3;
            if x < w / 2 {
                row[base] = 240;
                row[base + 1] = 20;
                row[base + 2] = 20;
            } else {
                row[base] = 20;
                row[base + 1] = 40;
                row[base + 2] = 240;
            }
        }
    }
    encode_rgb_png(width, height, &rgb).expect("encode split RGB PNG")
}

fn crc32_ieee(tag: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Builds a valid RFC 2083 Adam7 interlaced 24-bit RGB PNG with red left half / blue right half.
fn make_adam7_split_png(width: u32, height: u32) -> Vec<u8> {
    const PASSES: [(u32, u32, u32, u32); 7] = [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    for &(xs, ys, xstep, ystep) in &PASSES {
        if xs >= width || ys >= height {
            continue;
        }
        let pw = (width - xs).div_ceil(xstep);
        let ph = (height - ys).div_ceil(ystep);
        let mut row = vec![0u8; (pw as usize) * 3];
        for _py in 0..ph {
            for px in 0..pw {
                let sx = xs + px * xstep;
                let base = (px as usize) * 3;
                if sx < width / 2 {
                    row[base] = 240;
                    row[base + 1] = 20;
                    row[base + 2] = 20;
                } else {
                    row[base] = 20;
                    row[base + 1] = 40;
                    row[base + 2] = 240;
                }
            }
            encoder.write_all(&[0u8]).expect("write Adam7 filter byte");
            encoder.write_all(&row).expect("write Adam7 scanline");
        }
    }
    let idat = encoder.finish().expect("finish Adam7 zlib stream");

    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let push_chunk = |dst: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]| {
        dst.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        dst.extend_from_slice(tag);
        dst.extend_from_slice(payload);
        dst.extend_from_slice(&crc32_ieee(tag, payload).to_be_bytes());
    };
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // RGB
    ihdr[12] = 1; // Adam7 interlace
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &idat);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn streaming_png_downscale_4000x3000_peak_ram_under_256_kib() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let png_4k = make_split_rgb_png(4000, 3000);

    let (decoded, _allocs, peak_bytes) =
        measure_allocs(|| decode_png_scaled(&png_4k, Some(128)).expect("streaming 4K->128 decode"));

    assert_eq!(decoded.width(), 128);
    assert_eq!(decoded.height(), 96);
    assert_eq!(decoded.natural_width(), 4000);
    assert_eq!(decoded.natural_height(), 3000);
    assert!(!decoded.is_natural_size());
    assert_eq!(decoded.byte_len(), 128 * 96 * 4);
    eprintln!(
        "[peak-ram] 4000x3000 -> 128x96 streaming PNG decode: peak_bytes = {} B ({:.1} KiB), output = {} B",
        peak_bytes,
        peak_bytes as f64 / 1024.0,
        decoded.byte_len()
    );
    assert!(
        peak_bytes <= 256 * 1024,
        "streaming 4000x3000->128x96 PNG decode peaked at {peak_bytes} B (budget <= 262144 B)"
    );

    // Verify box-filtered color accuracy (left = red, right = blue).
    let rgba = decoded.rgba();
    let left_off = (48 * 128 + 16) * 4;
    let right_off = (48 * 128 + 112) * 4;
    assert_eq!(&rgba[left_off..left_off + 4], &[240, 20, 20, 255]);
    assert_eq!(&rgba[right_off..right_off + 4], &[20, 40, 240, 255]);
}

#[test]
fn adam7_bounded_memory_box_filter_and_point_sample_oom_guard() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let adam7_png = make_adam7_split_png(1024, 1024);

    // <= 256x256 downscale uses bounded box-filter accumulator (<= 1.25 MiB).
    let (small, _, small_peak) =
        measure_allocs(|| decode_png_scaled(&adam7_png, Some(128)).expect("Adam7->128"));
    assert_eq!((small.width(), small.height()), (128, 128));
    assert_eq!((small.natural_width(), small.natural_height()), (1024, 1024));
    assert!(small_peak <= 600 * 1024, "Adam7->128 peak {small_peak} B");
    assert_eq!(&small.rgba()[(64 * 128 + 16) * 4..(64 * 128 + 16) * 4 + 4], &[240, 20, 20, 255]);
    assert_eq!(&small.rgba()[(64 * 128 + 112) * 4..(64 * 128 + 112) * 4 + 4], &[20, 40, 240, 255]);

    // > 256x256 downscale uses exact-center point sampling directly into RGBA (never 5*u32/px OOM).
    let (medium, _, med_peak) =
        measure_allocs(|| decode_png_scaled(&adam7_png, Some(512)).expect("Adam7->512"));
    assert_eq!((medium.width(), medium.height()), (512, 512));
    assert_eq!((medium.natural_width(), medium.natural_height()), (1024, 1024));
    assert!(
        med_peak <= 2 * 1024 * 1024,
        "Adam7->512 must stay <= 2 MiB (no 20 B/px accumulator), got {med_peak} B"
    );
    assert_eq!(&medium.rgba()[(256 * 512 + 32) * 4..(256 * 512 + 32) * 4 + 4], &[240, 20, 20, 255]);
    assert_eq!(&medium.rgba()[(256 * 512 + 480) * 4..(256 * 512 + 480) * 4 + 4], &[20, 40, 240, 255]);
}

#[test]
fn quantization_hysteresis_zero_resize_thrash_and_placeholder_upgrade() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nve_slice1b_hyst_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("photo_1024x768.png");
    std::fs::write(&path, make_split_rgb_png(1024, 768)).expect("write temp PNG");
    let uri = format!("file://{}", path.display());

    let cache = ImageCache::new(32, 32 * 1024 * 1024);
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    cache.set_wake_sink(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::SeqCst);
    })));
    cache.set_decode_mode(DecodeMode::Async);

    // Cold async miss -> Pending with no placeholder.
    match cache.lookup_or_enqueue_async(&uri, 100.0, 75.0, ImageFit::Contain, || None) {
        ImageLookup::Pending { placeholder } => assert!(placeholder.is_none()),
        other => panic!("expected Pending on cold async miss, got {other:?}"),
    }
    cache.drain_workers();
    assert_eq!(cache.decode_count(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    // Warm hit returns 128x96 bucket with natural_width=1024.
    let handle_128 = match cache.lookup_or_enqueue_async(&uri, 100.0, 75.0, ImageFit::Contain, || None) {
        ImageLookup::Hit { handle, image, exact } => {
            assert!(exact);
            assert_eq!((image.width(), image.height()), (128, 96));
            assert_eq!((image.natural_width(), image.natural_height()), (1024, 768));
            let h = handle.expect("cached slot handle");
            assert_eq!(h.bucket_px(), 128);
            assert!(!h.is_natural_size());
            h
        }
        other => panic!("expected warm Hit, got {other:?}"),
    };

    // Lock-free handle fast path allocates 0 times.
    let (ok, allocs, _) = measure_allocs(|| {
        let mut live = true;
        for _ in 0..128 {
            live &= black_box(cache.is_handle_live(handle_128) && handle_128.satisfies(128));
        }
        live
    });
    assert!(ok);
    assert_eq!(allocs, 0, "lock-free is_handle_live + satisfies must allocate 0 times");

    // Sweep target size from 100 -> 128 across 20 frames -> decode_count stays 1 (zero thrash).
    for step in 0..20 {
        let w = 100.0 + (step as f32) * (28.0 / 19.0);
        let h = w * 0.75;
        match cache.lookup_or_enqueue_async(&uri, w, h, ImageFit::Contain, || None) {
            ImageLookup::Hit { .. } => {}
            other => panic!("expected hysteresis Hit at step {step} ({w}x{h}), got {other:?}"),
        }
    }
    assert_eq!(cache.decode_count(), 1);

    // Upgrade 128 -> 512: immediately returns 128 placeholder + schedules 512 upgrade.
    cache.clear_wake_pending();
    match cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None) {
        ImageLookup::Pending { placeholder } => {
            let (ph_handle, ph_img) = placeholder.expect("128px placeholder must be returned immediately");
            assert_eq!(ph_handle.expect("placeholder slot handle").bucket_px(), 128);
            assert_eq!((ph_img.width(), ph_img.height()), (128, 96));
        }
        other => panic!("expected Pending with 128 placeholder, got {other:?}"),
    }
    cache.drain_workers();
    assert_eq!(cache.decode_count(), 2);
    assert_eq!(wakes.load(Ordering::SeqCst), 2);

    // Upgraded hit returns 512x384 sharp bucket.
    match cache.lookup_or_enqueue_async(&uri, 512.0, 384.0, ImageFit::Contain, || None) {
        ImageLookup::Hit { handle, image, exact } => {
            assert!(exact);
            assert_eq!(handle.expect("upgraded slot handle").bucket_px(), 512);
            assert_eq!((image.width(), image.height()), (512, 384));
        }
        other => panic!("expected upgraded 512 Hit, got {other:?}"),
    }

    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generation_fence_cancellation_and_reentrant_wake_never_deadlock() {
    let dir = std::env::temp_dir().join(format!("nve_slice1b_gen_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let png = make_split_rgb_png(512, 384);
    let mut uris = Vec::with_capacity(64);
    for i in 0..64 {
        let p = dir.join(format!("img_{i}.png"));
        std::fs::write(&p, &png).expect("write temp PNG");
        uris.push(format!("file://{}", p.display()));
    }

    let cache = Arc::new(ImageCache::new(128, 64 * 1024 * 1024));
    let reentrant_ref = Arc::clone(&cache);
    // Re-entrant wake callback calling cache methods proves wake fires strictly outside all locks.
    cache.set_wake_sink(Some(Arc::new(move || {
        let _ = reentrant_ref.len();
        reentrant_ref.trim_memory(MemoryPressureLevel::Moderate);
    })));

    for uri in &uris {
        let _ = cache.advance_frame_epoch();
        let _ = cache.lookup_or_enqueue_async(uri, 128.0, 96.0, ImageFit::Contain, || None);
    }
    // Critical trim mid-flight bumps generation and discards all queued work.
    let gen_before = cache.generation();
    cache.trim_memory(MemoryPressureLevel::Critical);
    assert!(cache.generation() != gen_before);
    cache.drain_workers();

    assert_eq!(cache.len(), 0, "stale in-flight decodes must not repopulate after Critical trim");
    assert_eq!(cache.total_bytes(), 0);
    assert_eq!(cache.in_flight_count(), 0);

    cache.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn natural_dimension_placement_scaled_and_small_icon_skip() {
    // 4000x3000 natural decoded at 128x96 drawn into 500x400 box:
    // - ScaleDown evaluates 4000 > 500 => Contain (500x375), NOT unscaled 128x96!
    let box_rect = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: 500.0,
        height: 400.0,
    };
    let sd = compute_image_placement_scaled(box_rect, 4000, 3000, 128, 96, ImageFit::ScaleDown)
        .expect("ScaleDown placement");
    assert!((sd.dst_w - 500.0).abs() < 0.01);
    assert!((sd.dst_h - 375.0).abs() < 0.01);
    assert!((sd.src_w - 128.0).abs() < 0.01);
    assert!((sd.src_h - 96.0).abs() < 0.01);

    // - ImageFit::None clips center 500x400 of natural 4000x3000 and maps src into 128x96 coords.
    let none = compute_image_placement_scaled(box_rect, 4000, 3000, 128, 96, ImageFit::None)
        .expect("None placement");
    assert!((none.dst_w - 500.0).abs() < 0.01);
    assert!((none.dst_h - 400.0).abs() < 0.01);
    assert!((none.src_w - 16.0).abs() < 0.1, "expected 500/4000*128=16, got {}", none.src_w);
    assert!((none.src_h - 12.8).abs() < 0.1, "expected 400/3000*96=12.8, got {}", none.src_h);

    // Small UI icon (<= 256px) skips downscaling completely even for 32x32 target.
    let icon_png = make_split_rgb_png(128, 128);
    let cache = ImageCache::new(16, 4 * 1024 * 1024);
    cache.set_decode_mode(DecodeMode::Sync);
    match cache.lookup_or_enqueue_for_draw("icon://128", 32.0, 32.0, ImageFit::Contain, || Some(&icon_png)) {
        ImageLookup::Hit { handle, image, .. } => {
            assert_eq!((image.width(), image.height()), (128, 128));
            assert!(image.is_natural_size());
            let h = handle.expect("icon slot handle");
            assert!(h.is_natural_size());
            assert!(h.satisfies(512));
        }
        other => panic!("expected sync icon Hit, got {other:?}"),
    }
}

#[test]
fn table_registry_trim_memory_propagates_to_plugins() {
    struct SpyPlugin {
        seen: Arc<Mutex<Vec<MemoryPressureLevel>>>,
    }
    impl SkiaTableSystem for SpyPlugin {
        fn slot(&self) -> TableSlot {
            TableSlot(42)
        }
        fn paint_node(&self, _: &mut SkiaSystemPaintCtx<'_>, _: &NodeStore, _: NodeId) {}
        fn trim_memory(&self, level: MemoryPressureLevel) {
            self.seen.lock().unwrap_or_else(|e| e.into_inner()).push(level);
        }
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut reg = SkiaTableRegistry::new();
    reg.register(SpyPlugin {
        seen: Arc::clone(&seen),
    });
    reg.trim_memory(MemoryPressureLevel::Moderate);
    reg.trim_memory(MemoryPressureLevel::Background);
    reg.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(
        *seen.lock().unwrap_or_else(|e| e.into_inner()),
        vec![
            MemoryPressureLevel::Moderate,
            MemoryPressureLevel::Background,
            MemoryPressureLevel::Critical,
        ]
    );
}

#[cfg(feature = "skia")]
#[test]
fn encoded_bytes_rehydrates_bit_identically_after_critical_trim() {
    use nve_abi::{ColorRgba, EventBatchBuf, SurfaceId};
    use nve_backend_skia::gpu::CpuSkiaSurface;
    use nve_backend_skia::raster::PixelBuffer;
    use nve_backend_skia::{GpuSurfaceBackend, SkiaBackend};
    use nve_engine::{StoreBackend, Viewport};
    use nve_store::{ChangeSet, Length, Rgba};
    use nve_tables::tables::{Image, ImageSrc, Layout, Visual};

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let shared = ImageCache::shared();
    let prev_mode = shared.decode_mode();
    shared.set_decode_mode(DecodeMode::Sync);

    let png_bytes = make_split_rgb_png(64, 64);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba(0xFF00_0000));
        let img_node = tx.create();
        tx.set_children(NodeId::ROOT, &[img_node]);
        tx.edit::<Layout>(img_node)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.set_resource::<Image, ImageSrc>(
            img_node,
            Image::SRC,
            Some(ImageSrc::EncodedBytes(png_bytes.into())),
        );
        tx.edit::<Image>(img_node).fit(ImageFit::Fill);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::from_raw_or_null(1),
        Viewport {
            width: 64.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit scene");

    let mut surface = CpuSkiaSurface::new(64, 64).expect("CPU Skia surface");
    let mut events = EventBatchBuf::new();
    surface
        .render_scene_cached_with_overlays(
            backend.scene(),
            1.0,
            ColorRgba::BLACK,
            Default::default(),
            Some((&store, backend.table_registry(), &mut events)),
        )
        .expect("frame 1");
    let mut frame1 = PixelBuffer::new(64, 64);
    surface.copy_to_pixel_buffer(&mut frame1).expect("readback 1");

    // Verify red left / blue right pixels actually painted from EncodedBytes (`PixelBuffer` packs `0x00RRGGBB`).
    let px_rgb = |buf: &PixelBuffer, x: usize, y: usize| -> (u8, u8, u8) {
        let w = buf.pixels()[y * 64 + x];
        (((w >> 16) & 0xFF) as u8, ((w >> 8) & 0xFF) as u8, (w & 0xFF) as u8)
    };
    let p_left = px_rgb(&frame1, 16, 32);
    let p_right = px_rgb(&frame1, 48, 32);
    assert!(p_left.0 > 200 && p_left.2 < 50, "expected red left pixel, got {p_left:?}");
    assert!(p_right.2 > 200 && p_right.0 < 50, "expected blue right pixel, got {p_right:?}");

    // Critical trim purges BOTH ImageCache AND SkiaRendererCaches completely.
    shared.trim_memory(MemoryPressureLevel::Critical);
    surface.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(shared.len(), 0);

    // Frame 2 re-renders the exact same cached scene without mutating chunks -> seamless re-hydration!
    surface
        .render_scene_cached_with_overlays(
            backend.scene(),
            1.0,
            ColorRgba::BLACK,
            Default::default(),
            Some((&store, backend.table_registry(), &mut events)),
        )
        .expect("frame 2");
    let mut frame2 = PixelBuffer::new(64, 64);
    surface.copy_to_pixel_buffer(&mut frame2).expect("readback 2");
    assert_eq!(
        frame1.pixels(),
        frame2.pixels(),
        "EncodedBytes image must re-hydrate bit-identically from NodeStore after Critical trim"
    );

    shared.set_decode_mode(prev_mode);
}
