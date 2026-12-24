//! Integration tests & `CountingAlloc` peak-RAM guards (`[INV:bench-and-alloc-guards]`) for
//! streaming PNG downscale, bounded Adam7 OOM guard, quantized bucket hysteresis, generation-fenced
//! async worker pool + re-entrant wake safety, natural-dimension `ImageFit` placement,
//! `ImageSrc::EncodedBytes` re-hydration after `Critical` trim, and `ImageSkiaSystem` registry
//! propagation (`trim_memory`, `set_wake_sink`).

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, MemoryPressureLevel, PixelBuffer, SkiaBackend,
    SkiaTableRegistry,
};
use nativeview_image::{
    compute_placement_scaled, decode_png_scaled, DecodeMode, Image, ImageCache, ImageFit,
    ImageLookup, ImageSrc,
};
use nativeview_image_skia::ImageSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

#[path = "support/png_fixtures.rs"]
mod png_fixtures;
use png_fixtures::make_split_png;

use nativeview_test_support::{measure_allocs, AllocStats};
nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[test]
fn streaming_png_downscale_4000x3000_peak_ram_under_256_kib() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let png_4k = make_split_png(4000, 3000, false);

    let (decoded, AllocStats { peak_live_bytes: peak_bytes, .. }) =
        measure_allocs(|| decode_png_scaled(&png_4k, Some(128)).expect("streaming 4K->128 decode"));

    assert_eq!(decoded.width(), 128);
    assert_eq!(decoded.height(), 96);
    assert_eq!(decoded.natural_width(), 4000);
    assert_eq!(decoded.natural_height(), 3000);
    assert!(!decoded.is_natural_size());
    assert_eq!(decoded.byte_len(), 128 * 96 * 4);
    assert!(
        peak_bytes <= 256 * 1024,
        "streaming 4000x3000->128x96 PNG decode peaked at {peak_bytes} B (budget <= 262144 B)"
    );

    let rgba = decoded.rgba();
    let left_off = (48 * 128 + 16) * 4;
    let right_off = (48 * 128 + 112) * 4;
    assert_eq!(&rgba[left_off..left_off + 4], &[240, 20, 20, 255]);
    assert_eq!(&rgba[right_off..right_off + 4], &[20, 40, 240, 255]);
}

#[test]
fn adam7_bounded_memory_box_filter_and_point_sample_oom_guard() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let adam7_png = make_split_png(1024, 1024, true);

    let (small, AllocStats { peak_live_bytes: small_peak, .. }) =
        measure_allocs(|| decode_png_scaled(&adam7_png, Some(128)).expect("Adam7->128"));
    assert_eq!((small.width(), small.height()), (128, 128));
    assert_eq!((small.natural_width(), small.natural_height()), (1024, 1024));
    assert!(small_peak <= 600 * 1024, "Adam7->128 peak {small_peak} B");
    assert_eq!(
        &small.rgba()[(64 * 128 + 16) * 4..(64 * 128 + 16) * 4 + 4],
        &[240, 20, 20, 255]
    );
    assert_eq!(
        &small.rgba()[(64 * 128 + 112) * 4..(64 * 128 + 112) * 4 + 4],
        &[20, 40, 240, 255]
    );

    let (medium, AllocStats { peak_live_bytes: med_peak, .. }) =
        measure_allocs(|| decode_png_scaled(&adam7_png, Some(512)).expect("Adam7->512"));
    assert_eq!((medium.width(), medium.height()), (512, 512));
    assert_eq!((medium.natural_width(), medium.natural_height()), (1024, 1024));
    assert!(
        med_peak <= 2 * 1024 * 1024,
        "Adam7->512 must stay <= 2 MiB (no 20 B/px accumulator), got {med_peak} B"
    );
    assert_eq!(
        &medium.rgba()[(256 * 512 + 32) * 4..(256 * 512 + 32) * 4 + 4],
        &[240, 20, 20, 255]
    );
    assert_eq!(
        &medium.rgba()[(256 * 512 + 480) * 4..(256 * 512 + 480) * 4 + 4],
        &[20, 40, 240, 255]
    );
}

#[test]
fn quantization_hysteresis_zero_resize_thrash_and_placeholder_upgrade() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nv_img_skia_hyst_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("photo_1024x768.png");
    std::fs::write(&path, make_split_png(1024, 768, false)).expect("write temp PNG");
    let uri = nativeview_resources::file_uri_for_path(&path.to_string_lossy(), cfg!(windows));

    let cache = ImageCache::new(32, 32 * 1024 * 1024);
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    cache.set_wake_sink(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::SeqCst);
    })));
    cache.set_decode_mode(DecodeMode::Async);

    match cache.lookup_or_enqueue_async(&uri, 100.0, 75.0, ImageFit::Contain, || None) {
        ImageLookup::Pending { placeholder } => assert!(placeholder.is_none()),
        other => panic!("expected Pending on cold async miss, got {other:?}"),
    }
    cache.drain_workers();
    assert_eq!(cache.decode_count(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    let handle_128 = match cache.lookup_or_enqueue_async(&uri, 100.0, 75.0, ImageFit::Contain, || None)
    {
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

    let (ok, AllocStats { allocs, .. }) = measure_allocs(|| {
        let mut live = true;
        for _ in 0..128 {
            live &= black_box(cache.is_handle_live(handle_128) && handle_128.satisfies(128));
        }
        live
    });
    assert!(ok);
    assert_eq!(allocs, 0, "lock-free is_handle_live + satisfies must allocate 0 times");

    for step in 0..20 {
        let w = 100.0 + (step as f32) * (28.0 / 19.0);
        let h = w * 0.75;
        match cache.lookup_or_enqueue_async(&uri, w, h, ImageFit::Contain, || None) {
            ImageLookup::Hit { .. } => {}
            other => panic!("expected hysteresis Hit at step {step} ({w}x{h}), got {other:?}"),
        }
    }
    assert_eq!(cache.decode_count(), 1);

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
    let dir = std::env::temp_dir().join(format!("nv_img_skia_gen_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let png = make_split_png(512, 384, false);
    let mut uris = Vec::with_capacity(64);
    for i in 0..64 {
        let p = dir.join(format!("img_{i}.png"));
        std::fs::write(&p, &png).expect("write temp PNG");
        uris.push(nativeview_resources::file_uri_for_path(&p.to_string_lossy(), cfg!(windows)));
    }

    let cache = Arc::new(ImageCache::new(128, 64 * 1024 * 1024));
    let reentrant_ref = Arc::clone(&cache);
    cache.set_wake_sink(Some(Arc::new(move || {
        let _ = reentrant_ref.len();
        reentrant_ref.trim_memory(MemoryPressureLevel::Moderate);
    })));

    for uri in &uris {
        let _ = cache.advance_frame_epoch();
        let _ = cache.lookup_or_enqueue_async(uri, 128.0, 96.0, ImageFit::Contain, || None);
    }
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
    let sd = compute_placement_scaled(0.0, 0.0, 500.0, 400.0, 4000, 3000, 128, 96, ImageFit::ScaleDown)
        .expect("ScaleDown placement");
    assert!((sd.dst_w - 500.0).abs() < 0.01);
    assert!((sd.dst_h - 375.0).abs() < 0.01);
    assert!((sd.src_w - 128.0).abs() < 0.01);
    assert!((sd.src_h - 96.0).abs() < 0.01);

    let none = compute_placement_scaled(0.0, 0.0, 500.0, 400.0, 4000, 3000, 128, 96, ImageFit::None)
        .expect("None placement");
    assert!((none.dst_w - 500.0).abs() < 0.01);
    assert!((none.dst_h - 400.0).abs() < 0.01);
    assert!((none.src_w - 16.0).abs() < 0.1, "expected 500/4000*128=16, got {}", none.src_w);
    assert!((none.src_h - 12.8).abs() < 0.1, "expected 400/3000*96=12.8, got {}", none.src_h);

    let icon_png = make_split_png(128, 128, false);
    let cache = ImageCache::new(16, 4 * 1024 * 1024);
    cache.set_decode_mode(DecodeMode::Sync);
    match cache.lookup_or_enqueue_for_draw("icon://128", 32.0, 32.0, ImageFit::Contain, || {
        Some(&icon_png)
    }) {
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
fn registry_wake_sink_and_trim_propagate_into_image_skia_system() {
    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    cache.insert_raw_rgba("k://a", 8, 8, vec![200u8; 8 * 8 * 4]).unwrap();
    assert_eq!(cache.len(), 1);

    let wakes = Arc::new(AtomicUsize::new(0));
    let w_cb = Arc::clone(&wakes);
    let mut reg = SkiaTableRegistry::new();
    reg.register(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
    reg.set_wake_sink(Some(Arc::new(move || {
        w_cb.fetch_add(1, Ordering::SeqCst);
    })));
    reg.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(cache.len(), 0);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    reg.clear_wake_pending();
    cache.clear();
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
}

#[test]
fn encoded_bytes_rehydrates_bit_identically_after_critical_trim() {
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_tables::tables::{Layout, Visual};

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let local_cache = Arc::new(ImageCache::new(32, 16 * 1024 * 1024));
    local_cache.set_decode_mode(DecodeMode::Sync);

    let png_bytes = make_split_png(64, 64, false);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba(0xFF00_0000));
        let img_node = tx.create();
        tx.set_children(NodeId::ROOT, &[img_node]);
        tx.edit::<Layout>(img_node)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.set_resource::<Image, ImageSrc>(
            img_node,
            Image::SRC,
            Some(&ImageSrc::EncodedBytes(png_bytes.into())),
        );
        tx.edit::<Image>(img_node).fit(ImageFit::Fill);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&local_cache)));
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
    surface
        .render_scene_cached_with_overlays(
            backend.scene(),
            1.0,
            ColorRgba::BLACK,
            Default::default(),
            Some((&store, backend.table_registry())),
        )
        .expect("frame 1");
    let mut frame1 = PixelBuffer::new(64, 64);
    surface.copy_to_pixel_buffer(&mut frame1).expect("readback 1");

    let px_rgb = |buf: &PixelBuffer, x: usize, y: usize| -> (u8, u8, u8) {
        let w = buf.pixels()[y * 64 + x];
        (((w >> 16) & 0xFF) as u8, ((w >> 8) & 0xFF) as u8, (w & 0xFF) as u8)
    };
    let p_left = px_rgb(&frame1, 16, 32);
    let p_right = px_rgb(&frame1, 48, 32);
    assert!(p_left.0 > 200 && p_left.2 < 50, "expected red left pixel, got {p_left:?}");
    assert!(p_right.2 > 200 && p_right.0 < 50, "expected blue right pixel, got {p_right:?}");

    backend.table_registry().trim_memory(MemoryPressureLevel::Critical);
    surface.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(local_cache.len(), 0);

    surface
        .render_scene_cached_with_overlays(
            backend.scene(),
            1.0,
            ColorRgba::BLACK,
            Default::default(),
            Some((&store, backend.table_registry())),
        )
        .expect("frame 2");
    let mut frame2 = PixelBuffer::new(64, 64);
    surface.copy_to_pixel_buffer(&mut frame2).expect("readback 2");
    assert_eq!(
        frame1.pixels(),
        frame2.pixels(),
        "EncodedBytes image must re-hydrate bit-identically from NodeStore after Critical trim"
    );
}
