//! Zero-allocation verification for repeated responsive (`srcset`/`sizes`) and inline
//! `ImageSrc::EncodedBytes` draws through [`ImageSkiaSystem`].

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_image::{DecodeMode, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_image_skia::{ImagePresenterCache, ImageSkiaSystem};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::Layout;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn encode_test_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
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
    img.encode(None, skia_safe::EncodedImageFormat::PNG, None)
        .expect("encode PNG")
        .as_bytes()
        .to_vec()
}

#[test]
fn warm_responsive_and_encoded_bytes_draws_allocate_zero_bytes() {
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe >= 1, "CountingAlloc positive control must observe heap allocs");

    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    cache
        .insert_raw_rgba("https://cdn.nv.dev/hero-800.png", 16, 16, vec![220u8; 16 * 16 * 4])
        .expect("seed responsive candidate");
    let png = encode_test_png(16, 16, [40, 140, 240, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        let resp = tx.create();
        tx.edit::<Layout>(resp)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Image>(resp)
            .src(Some(&ImageSrc::Url("https://cdn.nv.dev/hero-400.png".into())))
            .srcset("https://cdn.nv.dev/hero-400.png 400w, https://cdn.nv.dev/hero-800.png 800w")
            .sizes("100vw")
            .fit(ImageFit::Cover);

        let enc = tx.create();
        tx.edit::<Layout>(enc)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Image>(enc)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png))))
            .fit(ImageFit::Contain);

        tx.set_children(NodeId::ROOT, &[resp, enc]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(cache));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new(800, 600).expect("cpu surface");
    // Cold frame populates PreparedSrcset, sync EncodedBytes decode, GPU cache, and node handles.
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("cold frame");

    surface
        .renderer()
        .inspect_direct_cache_mut::<ImagePresenterCache, _>(Image::slot(), |c| {
            c.reset_stats();
        });

    let (_, warm_allocs) = count_allocs(|| {
        for _ in 0..10 {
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
    assert_eq!(st.image_misses, 0, "both responsive and EncodedBytes nodes must stay warm");
    assert_eq!(
        st.image_fast_hits, 20,
        "2 nodes x 10 warm frames must produce 20 fast hits, got {}",
        st.image_fast_hits
    );
    assert_eq!(
        warm_allocs, 0,
        "repeated responsive + EncodedBytes Skia draws must perform 0 Rust heap allocations"
    );
}
