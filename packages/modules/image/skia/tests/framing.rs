//! Skia pixels of `nv.image` framing: view box crops, object position, transparent area past
//! the image, and decode targets for zoomed-in view boxes.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_image::{
    DecodeMode, Framing, Image, ImageCache, ImageFit, ImageSampling, ImageSrc, ObjectPosition,
    ViewBox,
};
use nativeview_image_skia::ImageSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

const RED: (u8, u8, u8) = (220, 30, 30);
const GREEN: (u8, u8, u8) = (30, 200, 60);
const BLUE: (u8, u8, u8) = (40, 60, 230);
const WHITE: (u8, u8, u8) = (255, 255, 255);
const BLACK: (u8, u8, u8) = (0, 0, 0);

/// 16x16 quadrants: red top-left, green top-right, blue bottom-left, white bottom-right.
fn quadrants() -> Arc<ImageCache> {
    let cache = Arc::new(ImageCache::new(8, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let (r, g, b) = match (x < 8, y < 8) {
                (true, true) => RED,
                (false, true) => GREEN,
                (true, false) => BLUE,
                (false, false) => WHITE,
            };
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    cache.insert_raw_rgba("nv-test://quadrants", 16, 16, rgba).expect("insert quadrants");
    cache
}

/// Renders the quadrants image into a `(w, h)` box (the whole viewport) under `framing`.
fn render(w: f32, h: f32, framing: Framing) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(w)).height(Length::points(h));
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(w)).height(Length::points(h));
        tx.edit::<Image>(n)
            .src(Some(&ImageSrc::Url("nv-test://quadrants".to_owned())))
            .sampling(ImageSampling::Nearest)
            .framing(framing);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(quadrants()));
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: w, height: h, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new(w as u32, h as u32).expect("cpu surface");
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("render");
    let mut buf = PixelBuffer::new(w as u32, h as u32);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn view_box_cover_shows_only_the_framed_quadrant() {
    let buf = render(32.0, 32.0, Framing::new(ImageFit::Cover).with_view_box(ViewBox::grid_cell(2, 2, 1, 1)));
    for (x, y) in [(1, 1), (30, 1), (1, 30), (16, 16), (30, 30)] {
        assert_eq!(buf.get_rgb(x, y), Some(WHITE), "({x}, {y})");
    }
}

#[test]
fn position_aligns_a_contained_image() {
    let left = render(64.0, 32.0, Framing::new(ImageFit::Contain).with_position(ObjectPosition::LEFT));
    assert_eq!(left.get_rgb(4, 4), Some(RED));
    assert_eq!(left.get_rgb(28, 28), Some(WHITE));
    assert_eq!(left.get_rgb(48, 16), Some(BLACK), "free space right of a left-aligned image");
    let right = render(64.0, 32.0, Framing::new(ImageFit::Contain).with_position(ObjectPosition::RIGHT));
    assert_eq!(right.get_rgb(16, 16), Some(BLACK));
    assert_eq!(right.get_rgb(36, 4), Some(RED));
}

#[test]
fn contained_view_box_never_leaks_pixels_outside_the_crop() {
    // Top half (red | green), contained in a square and pinned to the bottom edge.
    let buf = render(
        32.0,
        32.0,
        Framing::new(ImageFit::Contain)
            .with_view_box(ViewBox::new(0.0, 0.0, 1.0, 0.5))
            .with_position(ObjectPosition::BOTTOM),
    );
    assert_eq!(buf.get_rgb(8, 4), Some(BLACK), "blue bottom half must not show above the crop");
    assert_eq!(buf.get_rgb(8, 24), Some(RED));
    assert_eq!(buf.get_rgb(24, 24), Some(GREEN));
}

#[test]
fn view_box_past_the_image_stays_transparent() {
    // Twice the image width starting half an image to the left: the image fills the middle half.
    let buf = render(32.0, 32.0, Framing::new(ImageFit::Fill).with_view_box(ViewBox::new(-0.5, 0.0, 2.0, 1.0)));
    assert_eq!(buf.get_rgb(4, 4), Some(BLACK));
    assert_eq!(buf.get_rgb(10, 4), Some(RED));
    assert_eq!(buf.get_rgb(20, 28), Some(WHITE));
    assert_eq!(buf.get_rgb(28, 28), Some(BLACK));
}

#[test]
fn empty_view_box_draws_nothing() {
    let buf = render(32.0, 32.0, Framing::new(ImageFit::Cover).with_view_box(ViewBox::new(0.0, 0.0, 0.0, 1.0)));
    assert_eq!(buf.get_rgb(16, 16), Some(BLACK));
}
