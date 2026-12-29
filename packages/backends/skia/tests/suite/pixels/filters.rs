//! Skia `filter` / `backdrop-filter` pixels: spec color matrices on solid colors, blur spill
//! beyond the box (and its visual bounds), drop shadows, backdrop blur inside the box only,
//! state-free restyles clearing the filter, and stacking-context creation.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PaintOp, PixelBuffer, SkiaBackend};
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
    let want = filter.color_matrix().expect("color matrix").apply([c(rgb.0), c(rgb.1), c(rgb.2), 1.0]);
    let (r, g, b) = buf.get_rgb(60, 60).expect("pixel (60, 60)");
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

#[test]
fn filter_and_backdrop_filter_display_list_matches_retained_scene_and_pixels() {
    let (store, changes, _) = scene(
        Rgba::new(220, 40, 30, 180),
        &[Filter::Blur(3.0), Filter::Grayscale(0.8)],
        &[Filter::Invert(1.0)],
        Rgba::WHITE,
    );
    let mut b = backend();
    b.commit(&store, &changes).expect("commit");

    // Pixel-for-pixel parity between retained scene replay and DisplayList replay, plus
    // stage-hash ImageFilter cache verification on a shared CpuSkiaSurface.
    let mut surf_scene = CpuSkiaSurface::new(W as u32, W as u32).expect("cpu surface");
    let mut buf_scene = PixelBuffer::new(W as u32, W as u32);
    let mut buf_dl = PixelBuffer::new(W as u32, W as u32);

    surf_scene
        .render_scene_cached_with_plugins(b.scene(), 1.0, ColorRgba::BLACK, None)
        .expect("retained scene render");
    surf_scene.copy_to_pixel_buffer(&mut buf_scene).expect("retained scene pixel copy");

    let dl = b.materialize_display_list();
    assert!(
        dl.ops.iter().any(|op| matches!(op, PaintOp::PaintBackdropFilter { .. })),
        "DisplayList must materialize PaintBackdropFilter op"
    );
    assert!(
        dl.ops.iter().any(|op| matches!(op, PaintOp::PushFilter(_))),
        "DisplayList must materialize PushFilter op"
    );
    assert!(
        dl.ops.iter().any(|op| matches!(op, PaintOp::PopFilter)),
        "DisplayList must materialize PopFilter op"
    );

    surf_scene
        .render_cached_with_plugins(dl, 1.0, ColorRgba::BLACK, None)
        .expect("display list render");
    surf_scene.copy_to_pixel_buffer(&mut buf_dl).expect("display list pixel copy");

    assert_eq!(
        buf_scene.pixels(),
        buf_dl.pixels(),
        "DisplayList filter/backdrop-filter pixels must match retained scene replay identically"
    );
    let stats = surf_scene.cache_stats();
    assert_eq!(stats.image_filter_misses, 2, "cold pass builds 1 content + 1 backdrop filter");
    assert_eq!(stats.image_filter_hits, 2, "DisplayList pass hits both cached ImageFilters");
    assert_eq!(stats.image_filter_entries, 2);
}

#[test]
fn backdrop_filter_respects_node_opacity_without_leaking_past_ancestor_isolation() {
    register_core_tables();
    // 1. Node with `opacity: 0.5` + `backdrop-filter: invert(1)` + opaque red foreground over white:
    //    backdrop + foreground MUST composite atomically under a single 0.5 opacity (no double-opacity).
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(W)).height(Length::points(W));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        let inv = FilterListRes(FilterList::from_slice(&[Filter::Invert(1.0)]));
        tx.edit::<Visual>(child)
            .opacity(0.5)
            .backdrop_filter(Some(&inv));
        let fg = tx.create();
        tx.edit::<Layout>(fg)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(55.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(fg).background(Rgba::rgb(255, 0, 0));
        tx.set_children(child, &[fg]);
        tx.set_children(NodeId::ROOT, &[child]);
        tx.commit_into(&mut changes);
    }
    let mut b = backend();
    b.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(W as u32, W as u32);
    b.rasterize(&mut buf, ColorRgba::BLACK);
    // Left half (no fg): invert(white)=black at 0.5 over white -> ~128 gray.
    let (r, g, b_ch) = buf.get_rgb(40, 60).unwrap();
    assert!(
        (115..=145).contains(&r) && (115..=145).contains(&g) && (115..=145).contains(&b_ch),
        "expected ~50% gray from 0.5-opacity invert(1) over white, got {:?}",
        (r, g, b_ch)
    );
    // Right half (opaque red fg inside 0.5-opacity backdrop group): 0.5*red + 0.5*white = ~(255, 128, 128).
    let (rr, rg, rb) = buf.get_rgb(80, 60).unwrap();
    assert!(
        rr >= 240 && (115..=145).contains(&rg) && (115..=145).contains(&rb),
        "expected atomic 0.5-opacity red+white ~(255,128,128) (no double opacity), got {:?}",
        (rr, rg, rb)
    );
    // Overflowing portion of `fg` outside `child` (x=108 > 20+80=100) MUST stay unclipped
    // under `overflow: visible` while still composited at child's 0.5 opacity!
    let (or, og, ob) = buf.get_rgb(108, 60).unwrap();
    assert!(
        or >= 240 && (115..=145).contains(&og) && (115..=145).contains(&ob),
        "overflow:visible child must not be clipped by opacity+backdrop fusion, got {:?}",
        (or, og, ob)
    );
    // DisplayList replay must match retained replay pixel-for-pixel.
    let dl = b.materialize_display_list();
    let mut surf = CpuSkiaSurface::new(W as u32, W as u32).expect("cpu surface");
    let mut buf_dl = PixelBuffer::new(W as u32, W as u32);
    surf.render_cached_with_plugins(dl, 1.0, ColorRgba::BLACK, None).expect("dl render");
    surf.copy_to_pixel_buffer(&mut buf_dl).expect("dl pixel copy");
    assert_eq!(buf.pixels(), buf_dl.pixels(), "DisplayList vs retained parity for opacity+backdrop+fg");

    // 2. Isolated ancestor (`opacity: 0.5`, no own paint) wrapping a child with `backdrop-filter: invert(1)`
    //    and `opacity: 1.0`: child MUST NOT consume ancestor's opacity or leak past ancestor's Backdrop Root.
    let (mut store2, mut changes2) = (NodeStore::new(), ChangeSet::default());
    {
        let mut tx = store2.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(W)).height(Length::points(W));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let iso = tx.create();
        tx.edit::<Layout>(iso)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(iso).opacity(0.5);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        let inv = FilterListRes(FilterList::from_slice(&[Filter::Invert(1.0)]));
        tx.edit::<Visual>(child).backdrop_filter(Some(&inv));
        tx.set_children(iso, &[child]);
        tx.set_children(NodeId::ROOT, &[iso]);
        tx.commit_into(&mut changes2);
    }
    let mut b2 = backend();
    b2.commit(&store2, &changes2).expect("commit2");
    let mut buf2 = PixelBuffer::new(W as u32, W as u32);
    b2.rasterize(&mut buf2, ColorRgba::BLACK);
    // Ancestor isolation layer is empty transparent -> invert(transparent) stays transparent -> white root shows through!
    let (ir, ig, ib) = buf2.get_rgb(60, 60).unwrap();
    assert!(
        ir >= 245 && ig >= 245 && ib >= 245,
        "child backdrop-filter must NOT leak past isolated ancestor Backdrop Root to white root, got {:?}",
        (ir, ig, ib)
    );
}
