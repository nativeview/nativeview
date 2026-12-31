//! End-to-end integration tests for [`ImageSkiaSystem`]:
//! - Zero-allocation warm fast path (`CountingAlloc` with positive control)
//! - `BeforeBorders` paint order (image strictly behind node borders) + tint filter
//! - In-place URI swap without pinning old decoded images
//! - Same-URI swap in-place slot overwrite (zero `Arc<DecodedImage>` pinning, constant bytes)
//! - Multi-image fast path surviving sibling inserts & `ImageCache::clear()` self-healing
//! - Skia native `Codec` non-PNG (JPEG/WebP) decode via `nativeview_image::image_decoders().register`
//! - macOS Metal GPU upload, GPU↔CPU parity, and multi-round context-loss recovery + eviction

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_image::{
    decode_encoded_bytes_scaled, DecodeMode, Image, ImageCache, ImageFit, ImageSampling, ImageSrc,
};
use nativeview_image_skia::{register_skia_image_decoder, ImagePresenterCache, ImageSkiaSystem};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

fn insert_solid(cache: &ImageCache, key: &str, rgba: [u8; 4]) {
    let mut buf = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        buf.extend_from_slice(&rgba);
    }
    cache.insert_raw_rgba(key, 16, 16, buf).expect("insert solid");
}

fn commit_single_image(
    cache: Arc<ImageCache>,
    vp: (f32, f32),
    img_size: (f32, f32),
    configure: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId),
) -> (NodeStore, SkiaBackend) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vp.0))
            .height(Length::points(vp.1));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(img_size.0))
            .height(Length::points(img_size.1));
        configure(&mut tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(cache));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: vp.0, height: vp.1, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    (store, backend)
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = ((chunk[0] as u32) << 16)
            | ((*chunk.get(1).unwrap_or(&0) as u32) << 8)
            | (*chunk.get(2).unwrap_or(&0) as u32);
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 63) as usize] as char } else { '=' });
    }
    out
}

fn make_png_data_uri(w: u32, h: u32, rgba: [u8; 4]) -> String {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        pixels.extend_from_slice(&rgba);
    }
    let info = skia_safe::ImageInfo::new(
        (w as i32, h as i32),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let img = skia_safe::images::raster_from_data(
        &info,
        skia_safe::Data::new_copy(&pixels),
        (w as usize) * 4,
    )
    .expect("raster");
    let png = img
        .encode(None, skia_safe::EncodedImageFormat::PNG, None)
        .expect("encode PNG");
    format!("data:image/png;base64,{}", encode_base64(png.as_bytes()))
}

#[test]
fn warm_image_skia_system_frame_is_zero_alloc_and_paints_before_borders() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe >= 1, "CountingAlloc positive control must observe heap allocs");

    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    insert_solid(&cache, "nv-test://red-fill", [235, 30, 30, 255]);

    let (store, backend) = commit_single_image(Arc::clone(&cache), (64.0, 64.0), (64.0, 64.0), |tx, n| {
        tx.edit::<Visual>(n)
            .border_width(6.0)
            .border_color(Rgba::rgb(20, 220, 60));
        tx.edit::<Image>(n)
            .src(Some(&ImageSrc::Url("nv-test://red-fill".to_owned())))
            .fit(ImageFit::Fill)
            .sampling(ImageSampling::Auto);
    });

    let mut surface = CpuSkiaSurface::new(64, 64).expect("cpu surface");
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("cold frame");

    let mut buf = PixelBuffer::new(64, 64);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Center is red image; outer edge (2, 32) is green border painted AFTER BeforeBorders image!
    assert_eq!(buf.get_rgb(32, 32), Some((235, 30, 30)));
    assert_eq!(buf.get_rgb(2, 32), Some((20, 220, 60)));

    surface.renderer().inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| {
        c.reset_stats();
    });

    let (_, warm_allocs) = count_allocs(|| {
        for _ in 0..20 {
            let (scene, reg) = backend.scene_paint_parts();
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("warm frame");
        }
    });
    let st = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .expect("ImagePresenterCache present");
    assert_eq!(st.image_misses, 0);
    assert_eq!(st.image_fast_hits, 20);
    assert_eq!(warm_allocs, 0, "20 warm ImageSkiaSystem frames must perform 0 Rust heap allocs");
}

#[test]
fn image_tint_blends_src_in_preserving_transparency() {
    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    // 16x16 image: left half opaque white, right half fully transparent.
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for _y in 0..16 {
        for x in 0..16 {
            if x < 8 {
                rgba.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    cache
        .insert_raw_rgba("nv-test://half-alpha", 16, 16, rgba)
        .expect("insert half-alpha");

    let (store, backend) = commit_single_image(cache, (32.0, 32.0), (32.0, 32.0), |tx, n| {
        tx.edit::<Image>(n)
            .src(Some(&ImageSrc::Url("nv-test://half-alpha".to_owned())))
            .fit(ImageFit::Fill)
            .sampling(ImageSampling::Nearest)
            .tint(Some(Rgba::rgb(40, 200, 120)));
    });

    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("render tinted");
    let mut buf = PixelBuffer::new(32, 32);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(
        buf.get_rgb(6, 16),
        Some((40, 200, 120)),
        "opaque half must be tinted via BlendMode::SrcIn"
    );
    assert_eq!(
        buf.get_rgb(24, 16),
        Some((0, 0, 0)),
        "transparent half must remain uncolored background"
    );
}

#[test]
fn same_uri_swap_overwrites_in_place_without_pinning_and_self_heals_after_clear() {
    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    let key = "nv-test://swap-in-place";
    insert_solid(&cache, key, [240, 20, 20, 255]);
    let old_arc = cache.get_or_decode(key).expect("old decoded");
    let old_weak = Arc::downgrade(&old_arc);

    let (mut store, mut backend) = commit_single_image(Arc::clone(&cache), (32.0, 32.0), (32.0, 32.0), |tx, n| {
        tx.edit::<Image>(n)
            .src(Some(&ImageSrc::Url(key.to_owned())))
            .fit(ImageFit::Fill);
    });

    let mut surface = CpuSkiaSurface::new(32, 32).expect("surface");
    let render = |surface: &mut CpuSkiaSurface, backend: &SkiaBackend, store: &NodeStore| {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
            .expect("render");
    };
    render(&mut surface, &backend, &store);
    let init = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(init.image_entries, 1);

    // Swap URI: old Arc<DecodedImage> must NOT be pinned by ImagePresenterCache.
    insert_solid(&cache, key, [20, 220, 250, 255]);
    assert_eq!(Arc::strong_count(&old_arc), 1);
    drop(old_arc);
    assert!(old_weak.upgrade().is_none());

    for step in 0..50u8 {
        insert_solid(&cache, key, [step, 180, 255 - step, 255]);
        render(&mut surface, &backend, &store);
        let st = surface
            .renderer()
            .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
            .unwrap();
        assert_eq!(st.image_entries, 1, "URI swap #{step} must overwrite slot in-place");
        assert_eq!(st.image_bytes, init.image_bytes);
    }

    // Sibling insert must not invalidate fast path; cache.clear() must self-heal cleanly.
    insert_solid(&cache, "nv-test://sibling", [10, 20, 30, 255]);
    surface
        .renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| c.reset_stats());
    render(&mut surface, &backend, &store);
    let st_sib = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(st_sib.image_fast_hits, 1);
    assert_eq!(st_sib.image_misses, 0);

    let mut buf = PixelBuffer::new(32, 32);
    surface.copy_to_pixel_buffer(&mut buf).unwrap();
    assert_eq!(buf.get_rgb(16, 16), Some((49, 180, 206)));

    // Real `cache.clear()` + self-healing test using a decodable PNG data URI.
    let data_uri = make_png_data_uri(4, 4, [15, 210, 95, 255]);
    let child = store.children(NodeId::ROOT)[0];
    let mut heal_cs = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Image>(child).src(Some(&ImageSrc::Url(data_uri.clone())));
        tx.commit_into(&mut heal_cs);
    }
    backend.commit(&store, &heal_cs).expect("commit data URI");
    render(&mut surface, &backend, &store);
    surface
        .renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| c.reset_stats());
    render(&mut surface, &backend, &store);
    let pre_clear = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!((pre_clear.image_fast_hits, pre_clear.image_misses), (1, 0));

    cache.clear();
    surface
        .renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| c.reset_stats());
    render(&mut surface, &backend, &store);
    let post_clear = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(
        (post_clear.image_fast_hits, post_clear.image_misses),
        (0, 1),
        "cache.clear() must invalidate fast path and re-decode"
    );

    surface
        .renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| c.reset_stats());
    render(&mut surface, &backend, &store);
    let healed = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(
        (healed.image_fast_hits, healed.image_misses),
        (1, 0),
        "presenter cache must self-heal onto the fast path on the next frame"
    );
    surface.copy_to_pixel_buffer(&mut buf).unwrap();
    assert_eq!(buf.get_rgb(16, 16), Some((15, 210, 95)));

    // Bounded local ImageCache: oversized `slot == None` draw (renders without polluting cache),
    // CLOCK second-chance LRU retention, oversized overwrite invalidation, and `clear()`.
    let small = Arc::new(ImageCache::new(3, 64));
    small.set_decode_mode(DecodeMode::Sync);
    small.insert_raw_rgba("k1", 2, 2, vec![1u8; 16]).unwrap();
    small.insert_raw_rgba("k2", 2, 2, vec![2u8; 16]).unwrap();
    small.insert_raw_rgba("k3", 2, 2, vec![3u8; 16]).unwrap();
    let s1 = small.resolve_cached_handle("k1").unwrap();
    let s2 = small.resolve_cached_handle("k2").unwrap();
    let s3 = small.resolve_cached_handle("k3").unwrap();

    // 8x8 PNG (256 RGBA bytes > 64-byte budget) decodes with `slot == None` without evicting k1..k3.
    let huge_uri = make_png_data_uri(8, 8, [190, 45, 230, 255]);
    let (huge_slot, huge_dec) = small
        .get_or_decode_with_slot(&huge_uri)
        .expect("decode oversized png");
    assert!(huge_slot.is_none(), "oversized image must return slot=None");
    assert_eq!((huge_dec.width(), huge_dec.height()), (8, 8));
    assert_eq!(small.resolve_cached_handle("k1"), Some(s1));
    assert_eq!(small.resolve_cached_handle("k2"), Some(s2));
    assert_eq!(small.resolve_cached_handle("k3"), Some(s3));

    // Draw the oversized `slot == None` image through ImageSkiaSystem: must paint pixels while
    // leaving `ImagePresenterCache::stats().image_entries == 0`.
    let (ov_store, ov_backend) = commit_single_image(Arc::clone(&small), (16.0, 16.0), (16.0, 16.0), |tx, n| {
        tx.edit::<Image>(n)
            .src(Some(&ImageSrc::Url(huge_uri)))
            .fit(ImageFit::Fill);
    });
    let mut ov_surface = CpuSkiaSurface::new(16, 16).unwrap();
    let (ov_scene, ov_reg) = ov_backend.scene_paint_parts();
    ov_surface
        .render_scene_cached_with_plugins(ov_scene, 1.0, ColorRgba::BLACK, Some((&ov_store, ov_reg)))
        .unwrap();
    let mut ov_buf = PixelBuffer::new(16, 16);
    ov_surface.copy_to_pixel_buffer(&mut ov_buf).unwrap();
    assert_eq!(ov_buf.get_rgb(8, 8), Some((190, 45, 230)));
    let ov_st = ov_surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(ov_st.image_entries, 0, "oversized slot=None draw must not insert into presenter LRU");

    // CLOCK second-chance LRU: touch k1 ONLY via lock-free `is_handle_live`, then insert k4 ->
    // k1 MUST survive while cold k2 is evicted.
    assert!(small.is_handle_live(s1));
    small.insert_raw_rgba("k4", 2, 2, vec![4u8; 16]).unwrap();
    assert!(
        small.is_handle_live(s1),
        "hot fast-path image (k1) must survive eviction via CLOCK second-chance"
    );
    assert!(!small.is_handle_live(s2), "cold LRU image (k2) must be evicted");
    assert!(small.is_handle_live(s3));

    // Overwriting existing key k3 with an oversized image invalidates s3 while keeping s1 live.
    small.insert_raw_rgba("k3", 8, 8, vec![5u8; 256]).unwrap();
    assert!(!small.is_handle_live(s3), "oversized overwrite of k3 must invalidate s3");
    assert!(small.is_handle_live(s1));

    // `clear()` invalidates all remaining live handles.
    small.clear();
    assert!(!small.is_handle_live(s1));
}

#[test]
fn skia_codec_decodes_jpeg_through_nv_image_registry() {
    register_skia_image_decoder();

    // Encode a solid green 8x8 JPEG using Skia itself, then decode it through `nativeview_image`!
    let mut rgba = Vec::with_capacity(8 * 8 * 4);
    for _ in 0..64 {
        rgba.extend_from_slice(&[20, 220, 40, 255]);
    }
    let info = skia_safe::ImageInfo::new(
        (8, 8),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Opaque,
        None,
    );
    let img = skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&rgba), 8 * 4)
        .expect("raster");
    let jpeg = img
        .encode(None, skia_safe::EncodedImageFormat::JPEG, Some(95))
        .expect("encode JPEG");

    let decoded =
        decode_encoded_bytes_scaled(jpeg.as_bytes(), None).expect("nativeview_image must decode JPEG via registered Skia codec");
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    let px = &decoded.rgba()[0..4];
    assert!(px[1] > 180 && px[0] < 60 && px[2] < 80, "expected green JPEG pixel, got {px:?}");
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
#[test]
fn metal_gpu_image_upload_parity_and_context_loss_eviction() {
    use nativeview_backend_skia::gpu::{
        GpuBackendKind, GpuContextLossReason, GpuFramePresenter, GpuSurfaceConfig, GpuSwapchain,
    };

    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    insert_solid(&cache, "nv-test://metal-img", [50, 140, 245, 255]);

    let (store, backend) = commit_single_image(Arc::clone(&cache), (64.0, 64.0), (48.0, 48.0), |tx, n| {
        tx.edit::<Visual>(n).border_radius(8.0);
        tx.edit::<Image>(n)
            .src(Some(ImageSrc::Url("nv-test://metal-img".to_owned())))
            .fit(ImageFit::Cover);
    });

    let cfg = GpuSurfaceConfig {
        width: 64,
        height: 64,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    // CPU reference render for genuine Metal-vs-CPU pixel parity comparison.
    let (scene, reg) = backend.scene_paint_parts();
    let mut cpu_ref = CpuSkiaSurface::new(64, 64).expect("cpu ref");
    cpu_ref
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("cpu ref render");
    let mut cpu_buf = PixelBuffer::new(64, 64);
    cpu_ref.copy_to_pixel_buffer(&mut cpu_buf).expect("cpu ref readback");

    let mut sw = GpuSwapchain::new_offscreen(cfg).expect("Metal swapchain");
    sw.execute_scene_with_plugins(scene, 1.0, ColorRgba::BLACK, None, Some((&store, reg)))
        .expect("cold Metal frame");
    let cold_st = sw
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .expect("ImagePresenterCache present");
    assert_eq!(cold_st.image_uploads, 1, "cold Metal frame must upload 1 GPU texture");
    assert_eq!(cold_st.image_entries, 1);

    let mut baseline = PixelBuffer::new(64, 64);
    sw.copy_to_pixel_buffer(&mut baseline).expect("readback");
    assert_eq!(baseline.get_rgb(24, 24), Some((50, 140, 245)));
    assert_eq!(baseline.get_rgb(0, 0), Some((0, 0, 0)), "rounded corner must be clipped");
    // Genuine Metal-vs-CpuSkiaSurface pixel parity: interior & unclipped exterior must match
    // bit-identically, and only the 4 rounded-corner AA fringe arcs may differ slightly.
    for y in 8..40 {
        for x in 8..40 {
            assert_eq!(
                baseline.get_rgb(x, y),
                cpu_buf.get_rgb(x, y),
                "interior pixel ({x}, {y}) diverged between Metal and CpuSkiaSurface"
            );
        }
    }
    for y in 50..64 {
        for x in 0..64 {
            assert_eq!(
                baseline.get_rgb(x, y),
                cpu_buf.get_rgb(x, y),
                "exterior pixel ({x}, {y}) diverged between Metal and CpuSkiaSurface"
            );
        }
    }
    let aa_diff_pixels = baseline
        .pixels()
        .iter()
        .zip(cpu_buf.pixels().iter())
        .filter(|&(&a, &b)| {
            let dr = ((a >> 16) as u8).abs_diff((b >> 16) as u8);
            let dg = ((a >> 8) as u8).abs_diff((b >> 8) as u8);
            let db = (a as u8).abs_diff(b as u8);
            dr.max(dg).max(db) > 2
        })
        .count();
    assert!(
        aa_diff_pixels <= 64,
        "Metal vs CpuSkiaSurface parity diverged beyond rounded-corner AA fringe: {aa_diff_pixels} / 4096 pixels"
    );

    // Multi-round context loss: each round verifies `image_entries == 0` after eviction,
    // `image_uploads == 1` on rebuild, and bit-identical recovery against `baseline`.
    sw.evict_and_abandon_for_loss(GpuContextLossReason::DeviceRemoved);
    let evicted_st = sw
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .expect("ImagePresenterCache present after eviction");
    assert_eq!(
        evicted_st.image_entries, 0,
        "evict_and_abandon_for_loss must drop all GPU image entries"
    );
    drop(sw);

    let mut last_sw = None;
    for reason in [
        GpuContextLossReason::SurfaceLost,
        GpuContextLossReason::ContextAbandoned,
        GpuContextLossReason::DeviceRemoved,
    ] {
        let mut rebuilt = GpuSwapchain::new_offscreen(cfg).expect("rebuilt Metal swapchain");
        rebuilt
            .execute_scene_with_plugins(scene, 1.0, ColorRgba::BLACK, None, Some((&store, reg)))
            .expect("recovered Metal frame");
        let st = rebuilt
            .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
            .unwrap();
        assert_eq!(st.image_uploads, 1, "{reason}: rebuilt swapchain must upload 1 GPU texture");
        assert_eq!(st.image_entries, 1);
        let mut recovered = PixelBuffer::new(64, 64);
        rebuilt.copy_to_pixel_buffer(&mut recovered).expect("recovered readback");
        assert_eq!(baseline.pixels(), recovered.pixels(), "{reason}: pixel parity mismatch");

        if reason == GpuContextLossReason::DeviceRemoved {
            last_sw = Some(rebuilt);
        } else {
            rebuilt.evict_and_abandon_for_loss(reason);
            let post = rebuilt
                .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
                .unwrap();
            assert_eq!(post.image_entries, 0, "{reason}: eviction must drop GPU image entries");
            drop(rebuilt);
        }
    }

    // Steady-state warm Metal frame must be 0-alloc.
    let mut sw2 = last_sw.expect("final swapchain");
    sw2.execute_scene_with_plugins(scene, 1.0, ColorRgba::BLACK, None, Some((&store, reg)))
        .unwrap();

    let (_, allocs) = count_allocs(|| {
        for _ in 0..10 {
            sw2.execute_scene_with_plugins(
                scene,
                1.0,
                ColorRgba::BLACK,
                None,
                Some((&store, reg)),
            )
            .unwrap();
        }
    });
    assert_eq!(allocs, 0, "10 warm Metal ImageSkiaSystem frames must allocate 0 Rust heap bytes");
    sw2.evict_and_abandon_for_loss(GpuContextLossReason::SyntheticTest);
    drop(sw2);

    // `sync_gpu_context(None)` switch on the SAME renderer: GPU-tagged images are evicted while
    // CPU-backed (`context_tag == 0`) images remain cached!
    insert_solid(&cache, "nv-test://cpu-retained-img", [230, 190, 30, 255]);
    let mut cpu_store = NodeStore::new();
    let mut cpu_cs = ChangeSet::default();
    {
        let mut tx = cpu_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        let _spacer = tx.create(); // distinct NodeId index from `store`'s GPU image node
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<Image>(n)
            .src(Some(ImageSrc::Url("nv-test://cpu-retained-img".to_owned())))
            .fit(ImageFit::Fill);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut cpu_cs);
    }
    let mut cpu_backend = SkiaBackend::new();
    cpu_backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
    cpu_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 64.0, height: 64.0, scale_factor: 1.0 },
    );
    cpu_backend.commit(&cpu_store, &cpu_cs).unwrap();
    let (cpu_scene, cpu_reg) = cpu_backend.scene_paint_parts();

    let mut sw3 = GpuSwapchain::new_offscreen(cfg).expect("Metal swapchain 3");
    let mut xrgb = vec![0u32; 64 * 64];
    // 1) Populate a CPU-backed image entry (`context_tag == 0`) on `sw3`'s renderer.
    sw3.renderer()
        .render_scene_into_xrgb8888_pixels(
            &mut xrgb,
            64,
            64,
            cpu_scene,
            1.0,
            ColorRgba::BLACK,
            nativeview_backend_skia::FramePaintLayers::default(),
            Some((&cpu_store, cpu_reg)),
        )
        .expect("CPU draw on sw3 renderer");
    let st_cpu = sw3
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(st_cpu.image_entries, 1);
    assert_eq!(st_cpu.image_uploads, 0);

    // 2) Populate a GPU-backed image entry (`context_tag != 0`) on the same renderer.
    sw3.execute_scene_with_plugins(scene, 1.0, ColorRgba::BLACK, None, Some((&store, reg)))
        .expect("GPU draw on sw3");
    let st_both = sw3
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(st_both.image_entries, 2);
    assert_eq!(st_both.image_uploads, 1);

    // 3) Render onto CPU again (`sync_gpu_context(None)`): GPU-tagged image MUST be evicted while
    //    the CPU-backed image is retained and hits the warm fast path!
    sw3.renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| c.reset_stats());
    sw3.renderer()
        .render_scene_into_xrgb8888_pixels(
            &mut xrgb,
            64,
            64,
            cpu_scene,
            1.0,
            ColorRgba::BLACK,
            nativeview_backend_skia::FramePaintLayers::default(),
            Some((&cpu_store, cpu_reg)),
        )
        .expect("GPU->CPU switch on sw3 renderer");
    let st_after = sw3
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(
        st_after.image_entries, 1,
        "sync_gpu_context(None) must evict GPU-tagged image while retaining CPU image"
    );
    assert_eq!(st_after.image_misses, 0, "retained CPU image must stay warm without re-upload");
    assert_eq!(st_after.image_hits, 1);
    assert_eq!(st_after.image_fast_hits, 1);
    sw3.evict_and_abandon_for_loss(GpuContextLossReason::SyntheticTest);
}

#[test]
fn decode_failure_emits_custom_error_event_once_and_recovers_on_valid_src() {
    use nativeview_abi::EventBatchBuf;
    use nativeview_backend_skia::PixelBuffer;

    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    insert_solid(&cache, "nv-test://valid-after-error", [40, 200, 120, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let img_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(48.0))
            .height(Length::points(48.0));
        tx.edit::<Image>(n)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(b"not-a-valid-image".as_slice()))))
            .fit(ImageFit::Cover);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 64.0, height: 64.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut buf = PixelBuffer::new(64, 64);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);

    let mut drained = EventBatchBuf::new();
    backend.drain_events(&mut drained);
    let err_count = drained
        .as_validated()
        .iter()
        .filter(|e| e.node() == img_node && e.custom_name() == "error")
        .count();
    assert_eq!(err_count, 1, "decode failure must emit exactly one custom \"error\" event");

    // Re-rasterizing the same failed source must NOT spam duplicate error events.
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
    drained.clear();
    backend.drain_events(&mut drained);
    assert!(drained.events().is_empty(), "same failed src must not duplicate error events");

    // Switching to a valid source paints pixels and clears the reported-error guard.
    let mut changes2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Image>(img_node)
            .src(Some(&ImageSrc::Url("nv-test://valid-after-error".to_owned())));
        tx.commit_into(&mut changes2);
    }
    backend.commit(&store, &changes2).expect("commit valid");
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
    drained.clear();
    backend.drain_events(&mut drained);
    assert!(drained.events().is_empty());
    assert_eq!(buf.get_rgb(24, 24), Some((40, 200, 120)));
}
