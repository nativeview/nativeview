//! Skia `filter` / `backdrop-filter` pixels: spec color matrices on solid colors, blur spill
//! beyond the box (and its visual bounds), drop shadows, backdrop blur inside the box only,
//! state-free restyles clearing the filter, and stacking-context creation.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{ColorMatrix, Filter, FilterList, FilterListRes};
use nativeview_tables::tables::{register_core_tables, Layout, Position, Visual};

const W: f32 = 120.0;

fn backend() -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let mut b = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    b.set_viewport(SurfaceId::ROOT, Viewport { width: W, height: W, scale_factor: 1.0 });
    b
}

/// A 40x40 box at (40, 40) filled `color` with `filter` (and an optional backdrop list) over a
/// root painted `root`.
fn scene(color: Rgba, filter: &[Filter], backdrop: &[Filter], root: Rgba) -> (NodeStore, ChangeSet, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(W)).height(Length::points(W));
    tx.edit::<Visual>(NodeId::ROOT).background(root);
    let n = tx.create();
    tx.edit::<Layout>(n)
        .position(Position::Absolute)
        .inset_left(Length::points(40.0))
        .inset_top(Length::points(40.0))
        .width(Length::points(40.0))
        .height(Length::points(40.0));
    let res = |l: &[Filter]| (!l.is_empty()).then(|| FilterListRes(FilterList::from_slice(l)));
    tx.edit::<Visual>(n)
        .background(color)
        .filter(res(filter).as_ref())
        .backdrop_filter(res(backdrop).as_ref());
    tx.set_children(NodeId::ROOT, &[n]);
    tx.commit_into(&mut changes);
    (store, changes, n)
}

fn render(filter: &[Filter], color: Rgba) -> PixelBuffer {
    let (store, changes, _) = scene(color, filter, &[], Rgba::BLACK);
    let mut b = backend();
    b.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(W as u32, W as u32);
    b.rasterize(&mut buf, ColorRgba::BLACK);
    buf
}

fn expect_matrix(filter: Filter, rgb: (u8, u8, u8)) {
    let buf = render(&[filter], Rgba::rgb(rgb.0, rgb.1, rgb.2));
    let c = |v: u8| f32::from(v) / 255.0;
    let want = filter.color_matrix().unwrap().apply([c(rgb.0), c(rgb.1), c(rgb.2), 1.0]);
    let (r, g, b) = buf.get_rgb(60, 60).unwrap();
    for (got, want) in [r, g, b].into_iter().zip(want) {
        let want = (want * 255.0).round() as i32;
        assert!((i32::from(got) - want).abs() <= 2, "{filter:?} on {rgb:?}: got {:?}, want {want}", (r, g, b));
    }
}

#[test]
fn color_functions_match_the_spec_matrices() {
    for rgb in [(220, 40, 30), (30, 140, 230), (250, 210, 60)] {
        for f in [
            Filter::Grayscale(1.0),
            Filter::Grayscale(0.5),
            Filter::Sepia(1.0),
            Filter::Invert(1.0),
            Filter::Invert(0.3),
            Filter::Saturate(2.5),
            Filter::Saturate(0.0),
            Filter::HueRotate(90.0),
            Filter::HueRotate(200.0),
            Filter::Brightness(0.5),
            Filter::Contrast(0.4),
            Filter::Matrix(ColorMatrix::sepia(0.7)),
        ] {
            expect_matrix(f, rgb);
        }
    }
}

#[test]
fn brightness_clamps_before_contrast() {
    // Browser result: brightness(2) clamps 200/255*2 -> 1, then contrast(.5) -> 0.75.
    let buf = render(&[Filter::Brightness(2.0), Filter::Contrast(0.5)], Rgba::rgb(200, 64, 0));
    let (r, g, b) = buf.get_rgb(60, 60).unwrap();
    assert!((i32::from(r) - 191).abs() <= 2 && (i32::from(g) - 128).abs() <= 2 && (i32::from(b) - 64).abs() <= 2, "{:?}", (r, g, b));
}

#[test]
fn blur_spills_beyond_the_box_and_inflates_its_bounds() {
    let buf = render(&[Filter::Blur(4.0)], Rgba::WHITE);
    let (edge, ..) = buf.get_rgb(40, 60).unwrap();
    assert!((100..160).contains(&edge), "the edge is half covered: {edge}");
    let (outside, ..) = buf.get_rgb(36, 60).unwrap();
    assert!(outside > 5 && outside < edge, "blur spills 4px outside: {outside}");
    assert_eq!(buf.get_rgb(60, 60), Some((255, 255, 255)), "the center stays white");
    assert_eq!(buf.get_rgb(20, 60), Some((0, 0, 0)), "far outside stays black");

    let (store, changes, n) = scene(Rgba::WHITE, &[Filter::Blur(4.0)], &[], Rgba::BLACK);
    let mut b = backend();
    b.commit(&store, &changes).unwrap();
    let v = b.scene().chunk_visual_bounds(n).unwrap();
    assert!(v.x <= 28.0 && v.width >= 64.0, "3 sigma of spill: {v:?}");
}

#[test]
fn drop_shadow_paints_under_the_box() {
    let shadow = Filter::DropShadow { x: 10.0, y: 0.0, blur: 0.0, spread: 0.0, color: Rgba::rgb(0, 255, 0) };
    let buf = render(&[shadow], Rgba::rgb(255, 0, 0));
    assert_eq!(buf.get_rgb(60, 60), Some((255, 0, 0)), "the box stays on top");
    assert_eq!(buf.get_rgb(85, 60), Some((0, 255, 0)), "the shadow shows 10px to the right");
    assert_eq!(buf.get_rgb(35, 60), Some((0, 0, 0)), "no shadow on the left");
}

#[test]
fn backdrop_filter_changes_only_pixels_inside_the_box() {
    // A transparent box with backdrop invert over a white root: inside turns black.
    let (store, changes, _) = scene(Rgba::TRANSPARENT, &[], &[Filter::Invert(1.0)], Rgba::WHITE);
    let mut b = backend();
    b.commit(&store, &changes).unwrap();
    let mut buf = PixelBuffer::new(W as u32, W as u32);
    b.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(60, 60), Some((0, 0, 0)), "inverted backdrop");
    assert_eq!(buf.get_rgb(30, 60), Some((255, 255, 255)), "outside untouched");
    // The node's own background paints over the filtered backdrop.
    let (store, changes, _) = scene(Rgba::new(255, 0, 0, 128), &[], &[Filter::Invert(1.0)], Rgba::WHITE);
    let mut b = backend();
    b.commit(&store, &changes).unwrap();
    b.rasterize(&mut buf, ColorRgba::BLACK);
    let (r, g, _) = buf.get_rgb(60, 60).unwrap();
    assert!(r > 120 && g < 10, "translucent red over black: {:?}", buf.get_rgb(60, 60));
}

#[test]
fn removing_the_filter_restores_plain_paint() {
    let (mut store, mut changes, n) = scene(Rgba::rgb(220, 40, 30), &[Filter::Grayscale(1.0)], &[], Rgba::BLACK);
    let mut b = backend();
    b.commit(&store, &changes).unwrap();
    let mut buf = PixelBuffer::new(W as u32, W as u32);
    b.rasterize(&mut buf, ColorRgba::BLACK);
    let (r, g, _) = buf.get_rgb(60, 60).unwrap();
    assert!((i32::from(r) - i32::from(g)).abs() <= 2, "gray first");
    let mut tx = store.tx();
    tx.edit::<Visual>(n).filter(None);
    tx.commit_into(&mut changes);
    b.commit(&store, &changes).unwrap();
    b.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(60, 60), Some((220, 40, 30)));
}

#[test]
fn dilate_grows_and_erode_shrinks_the_box() {
    let dilated = render(&[Filter::Dilate { x: 5.0, y: 5.0 }], Rgba::WHITE);
    assert_eq!(dilated.get_rgb(37, 60), Some((255, 255, 255)), "dilate covers 3px outside");
    assert_eq!(dilated.get_rgb(33, 60), Some((0, 0, 0)), "but not 7px outside");
    let eroded = render(&[Filter::Erode { x: 5.0, y: 5.0 }], Rgba::WHITE);
    assert_eq!(eroded.get_rgb(42, 60), Some((0, 0, 0)), "erode removes 2px inside the edge");
    assert_eq!(eroded.get_rgb(60, 60), Some((255, 255, 255)));
}

#[test]
fn directional_blur_spreads_along_its_angle_only() {
    // Vertical: spill above/below the box, hard edges left/right.
    let v = render(&[Filter::DirectionalBlur { angle: 90.0, blur: 4.0 }], Rgba::WHITE);
    let (above, ..) = v.get_rgb(60, 36).unwrap();
    assert!(above > 5, "vertical spill above the box: {above}");
    assert_eq!(v.get_rgb(36, 60), Some((0, 0, 0)), "no horizontal spill");
    assert_eq!(v.get_rgb(44, 60), Some((255, 255, 255)), "left edge stays hard");
    // Horizontal: the reverse.
    let h = render(&[Filter::DirectionalBlur { angle: 0.0, blur: 4.0 }], Rgba::WHITE);
    let (left, ..) = h.get_rgb(36, 60).unwrap();
    assert!(left > 5, "horizontal spill: {left}");
    assert_eq!(h.get_rgb(60, 36), Some((0, 0, 0)), "no vertical spill");
}

#[test]
fn spread_shadow_draws_a_sticker_outline_under_the_box() {
    let sticker = Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 6.0, color: Rgba::rgb(0, 255, 0) };
    let buf = render(&[sticker], Rgba::rgb(255, 0, 0));
    assert_eq!(buf.get_rgb(60, 60), Some((255, 0, 0)), "the box stays on top");
    assert_eq!(buf.get_rgb(36, 60), Some((0, 255, 0)), "a 6px outline around it");
    assert_eq!(buf.get_rgb(32, 60), Some((0, 0, 0)), "nothing beyond the spread");
}
