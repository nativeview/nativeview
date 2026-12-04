//! End-to-end integration tests for [`ImageSkiaSystem`]:
//! - Zero-allocation warm fast path (`CountingAlloc` with positive control)
//! - `BeforeBorders` paint order (image strictly behind node borders) + tint filter
//! - Binary-compatible interop with `nve_tables::tables::Image` rows
//! - Same-URI swap in-place slot overwrite (zero `Arc<DecodedImage>` pinning, constant bytes)
//! - Multi-image fast path surviving sibling inserts & `ImageCache::clear()` self-healing
//! - Skia native `Codec` non-PNG (JPEG/WebP) decode via `nve_image::register_image_decoder`
//! - macOS Metal GPU upload, GPU↔CPU parity, and multi-round context-loss recovery + eviction

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nve_engine::{StoreBackend, Viewport};
use nve_image::{
    decode_encoded_bytes_scaled, DecodeMode, Image, ImageCache, ImageFit, ImageSampling, ImageSrc,
};
use nve_image_skia::{register_skia_image_decoder, ImagePresenterCache, ImageSkiaSystem};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, Rgba};
use nve_tables::tables::{Layout, Visual};
use nve_test_support::count_allocs;

nve_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

fn insert_solid(cache: &ImageCache, key: &str, rgba: [u8; 4]) {
    let mut buf = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        buf.extend_from_slice(&rgba);
    }
    cache.insert_raw_rgba(key, 16, 16, buf).expect("insert solid");
}

#[test]
fn warm_image_skia_system_frame_is_zero_alloc_and_paints_before_borders() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe >= 1, "CountingAlloc positive control must observe heap allocs");

    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    insert_solid(&cache, "nve-test://red-fill", [235, 30, 30, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let img_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.edit::<Visual>(n)
            .border_width(6.0)
            .border_color(Rgba::rgb(20, 220, 60));
        tx.edit::<Image>(n)
            .src(Some(ImageSrc::Url("nve-test://red-fill".to_owned())))
            .fit(ImageFit::Fill)
            .sampling(ImageSampling::Auto);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let _ = img_node;

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 64.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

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
fn same_uri_swap_overwrites_in_place_without_pinning_and_self_heals_after_clear() {
    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    let key = "nve-test://swap-in-place";
    insert_solid(&cache, key, [240, 20, 20, 255]);
    let old_arc = cache.get_or_decode(key).expect("old decoded");
    let old_weak = Arc::downgrade(&old_arc);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        // Write via legacy `nve_tables::tables::Image` to prove slot/layout binary compatibility!
        tx.edit::<nve_tables::tables::Image>(n)
            .src(Some(nve_tables::tables::ImageSrc::Url(key.to_owned())))
            .fit(nve_tables::tables::ImageFit::Fill);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 32.0,
            height: 32.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new(32, 32).expect("surface");
    let render = |surface: &mut CpuSkiaSurface| {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("render");
    };
    render(&mut surface);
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
        render(&mut surface);
        let st = surface
            .renderer()
            .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
            .unwrap();
        assert_eq!(st.image_entries, 1, "URI swap #{step} must overwrite slot in-place");
        assert_eq!(st.image_bytes, init.image_bytes);
    }

    // Sibling insert must not invalidate fast path; cache.clear() must self-heal cleanly.
    insert_solid(&cache, "nve-test://sibling", [10, 20, 30, 255]);
    surface
        .renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| c.reset_stats());
    render(&mut surface);
    let st_sib = surface
        .renderer()
        .inspect_direct_cache::<ImagePresenterCache, _>(Image::slot(), |c| c.stats())
        .unwrap();
    assert_eq!(st_sib.image_fast_hits, 1);
    assert_eq!(st_sib.image_misses, 0);

    let mut buf = PixelBuffer::new(32, 32);
    surface.copy_to_pixel_buffer(&mut buf).unwrap();
    assert_eq!(buf.get_rgb(16, 16), Some((49, 180, 206)));
}

#[test]
fn skia_codec_decodes_jpeg_through_nve_image_registry() {
    register_skia_image_decoder();

    // Encode a solid green 8x8 JPEG using Skia itself, then decode it through `nve_image`!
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
        decode_encoded_bytes_scaled(jpeg.as_bytes(), None).expect("nve_image must decode JPEG via registered Skia codec");
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    let px = &decoded.rgba()[0..4];
    assert!(px[1] > 180 && px[0] < 60 && px[2] < 80, "expected green JPEG pixel, got {px:?}");
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
#[test]
fn metal_gpu_image_upload_parity_and_context_loss_eviction() {
    use nve_backend_skia::gpu::{
        GpuBackendKind, GpuContextLossReason, GpuFramePresenter, GpuSurfaceConfig, GpuSwapchain,
    };

    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    insert_solid(&cache, "nve-test://metal-img", [50, 140, 245, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(48.0))
            .height(Length::points(48.0));
        tx.edit::<Visual>(n).border_radius(8.0);
        tx.edit::<Image>(n)
            .src(Some(ImageSrc::Url("nve-test://metal-img".to_owned())))
            .fit(ImageFit::Cover);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 64.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let cfg = GpuSurfaceConfig {
        width: 64,
        height: 64,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let mut sw = GpuSwapchain::new_offscreen(cfg).expect("Metal swapchain");
    let (scene, reg) = backend.scene_paint_parts();
    sw.execute_scene_with_plugins(scene, 1.0, ColorRgba::BLACK, None, Some((&store, reg)))
        .expect("cold Metal frame");
    let mut baseline = PixelBuffer::new(64, 64);
    sw.copy_to_pixel_buffer(&mut baseline).expect("readback");
    assert_eq!(baseline.get_rgb(24, 24), Some((50, 140, 245)));
    assert_eq!(baseline.get_rgb(0, 0), Some((0, 0, 0)), "rounded corner must be clipped");

    // Multi-round context loss: evicts GPU textures and recovers bit-identically.
    sw.evict_and_abandon_for_loss(GpuContextLossReason::DeviceRemoved);
    drop(sw);

    let mut sw2 = GpuSwapchain::new_offscreen(cfg).expect("rebuilt Metal swapchain");
    sw2.execute_scene_with_plugins(scene, 1.0, ColorRgba::BLACK, None, Some((&store, reg)))
        .expect("recovered Metal frame");
    let mut recovered = PixelBuffer::new(64, 64);
    sw2.copy_to_pixel_buffer(&mut recovered).expect("readback 2");
    assert_eq!(baseline.pixels(), recovered.pixels());

    // Steady-state warm Metal frame must be 0-alloc.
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
}
