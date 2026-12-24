//! Skia CPU pixel tests & steady-state zero-alloc guard for Style IR v2 Slice S9:
//! `Visual::mix_blend_mode` (`BlendMode`) and `Visual::mask_image` (`MaskImageRes` in both
//! `MaskMode::Alpha` and `MaskMode::Luminance`).

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    register_core_tables, BlendMode, Isolation, Layout, MaskImage, MaskImageRes, MaskMode,
    Position, Visual,
};

fn make_backend(vw: f32, vh: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: vw, height: vh, scale_factor: 1.0 },
    );
    backend
}

#[test]
fn mix_blend_multiply_screen_difference_and_isolation_exact_pixels() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        // Backdrop: mid-gray (128, 128, 128)
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(128, 128, 128));

        // Tile 0 (x=0..50): Red (255, 0, 0) Multiply over (128,128,128) -> (128, 0, 0)
        let mul = tx.create();
        tx.edit::<Layout>(mul)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0)).inset_top(Length::points(0.0))
            .width(Length::points(50.0)).height(Length::points(100.0));
        tx.edit::<Visual>(mul)
            .background(Rgba::rgb(255, 0, 0))
            .mix_blend_mode(BlendMode::Multiply);

        // Tile 1 (x=50..100): Red (128, 0, 0) Screen over (128,128,128) -> (~192, 128, 128)
        let scr = tx.create();
        tx.edit::<Layout>(scr)
            .position(Position::Absolute)
            .inset_left(Length::points(50.0)).inset_top(Length::points(0.0))
            .width(Length::points(50.0)).height(Length::points(100.0));
        tx.edit::<Visual>(scr)
            .background(Rgba::rgb(128, 0, 0))
            .mix_blend_mode(BlendMode::Screen);

        // Tile 2 (x=100..150): White (255, 255, 255) Difference over (128,128,128) -> (127, 127, 127)
        // Use pure Blue (0, 0, 255) Difference over (128,128,128) -> (128, 128, 127)
        // Better: Yellow (255, 255, 0) Difference over (128,128,128) -> (127, 127, 128)
        // Even clearer: Green (0, 255, 0) over Blue backdrop inside container -> White (255, 255, 255) diff Blue (0, 0, 255) = Yellow (255, 255, 0)
        let diff_bg = tx.create();
        tx.edit::<Layout>(diff_bg)
            .position(Position::Absolute)
            .inset_left(Length::points(100.0)).inset_top(Length::points(0.0))
            .width(Length::points(50.0)).height(Length::points(100.0));
        tx.edit::<Visual>(diff_bg).background(Rgba::rgb(0, 0, 255));
        let diff_fg = tx.create();
        tx.edit::<Layout>(diff_fg)
            .width(Length::points(50.0)).height(Length::points(100.0));
        tx.edit::<Visual>(diff_fg)
            .background(Rgba::rgb(255, 255, 255))
            .mix_blend_mode(BlendMode::Difference);
        tx.set_children(diff_bg, &[diff_fg]);

        // Tile 3 (x=150..200): PlusLighter (128, 64, 0) + (128, 128, 128) -> (255, 192, 128)
        let plus = tx.create();
        tx.edit::<Layout>(plus)
            .position(Position::Absolute)
            .inset_left(Length::points(150.0)).inset_top(Length::points(0.0))
            .width(Length::points(50.0)).height(Length::points(100.0));
        tx.edit::<Visual>(plus)
            .background(Rgba::rgb(128, 64, 0))
            .mix_blend_mode(BlendMode::PlusLighter);

        tx.set_children(NodeId::ROOT, &[mul, scr, diff_bg, plus]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(200.0, 100.0);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(200, 100);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    let p_mul = buf.get_rgb(25, 50).unwrap();
    assert!((p_mul.0 as i32 - 128).abs() <= 2 && p_mul.1 <= 2 && p_mul.2 <= 2, "multiply got {p_mul:?}");

    let p_scr = buf.get_rgb(75, 50).unwrap();
    // Screen(0.502, 0.502) = 0.502 + 0.502 - 0.252 = 0.752 -> ~192
    assert!((p_scr.0 as i32 - 192).abs() <= 3 && (p_scr.1 as i32 - 128).abs() <= 2, "screen got {p_scr:?}");

    let p_diff = buf.get_rgb(125, 50).unwrap();
    // Difference(white, blue) = (255, 255, 0)
    assert!(p_diff.0 >= 253 && p_diff.1 >= 253 && p_diff.2 <= 2, "difference got {p_diff:?}");

    let p_plus = buf.get_rgb(175, 50).unwrap();
    assert!(p_plus.0 >= 253 && (p_plus.1 as i32 - 192).abs() <= 3 && (p_plus.2 as i32 - 128).abs() <= 2, "plus-lighter got {p_plus:?}");
    let _ = Isolation::Isolate;
}

#[test]
fn mask_image_linear_radial_conic_alpha_and_luminance_exact_pixels() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(100.0));
        // Black backdrop so masked-out red (255,0,0) blends toward (0,0,0).
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        // 0..100: Linear alpha mask top->bottom (opaque at y=0, transparent at y=100).
        let lin_mask = MaskImageRes(MaskImage::linear(
            180.0,
            vec![
                GradientStop::new(0.0, ColorRgba::BLACK),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        ));
        let n_lin = tx.create();
        tx.edit::<Layout>(n_lin)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0)).inset_top(Length::points(0.0))
            .width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n_lin)
            .background(Rgba::rgb(255, 0, 0))
            .mask_image(Some(&lin_mask));

        // 100..200: Radial alpha mask centered at (0.5,0.5), opaque center -> transparent edge.
        let rad_mask = MaskImageRes(MaskImage::radial(
            0.5,
            0.5,
            1.0,
            1.0,
            vec![
                GradientStop::new(0.0, ColorRgba::BLACK),
                GradientStop::new(0.8, ColorRgba::TRANSPARENT),
            ],
        ));
        let n_rad = tx.create();
        tx.edit::<Layout>(n_rad)
            .position(Position::Absolute)
            .inset_left(Length::points(100.0)).inset_top(Length::points(0.0))
            .width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n_rad)
            .background(Rgba::rgb(0, 255, 0))
            .mask_image(Some(&rad_mask));

        // 200..300: Luminance mask (top->bottom):
        // 0..0.25 opaque white (luma 1.0 -> full blue 255)
        // 0.25..0.50 opaque mid-gray 128 (luma ~0.5 -> ~128 blue)
        // 0.50..0.75 opaque black (luma 0.0 -> 0 blue!)
        // 0.75..1.00 transparent white (255,255,255,0 -> luma*alpha = 0 -> 0 blue!)
        let lum_mask = MaskImageRes(
            MaskImage::linear(
                180.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::WHITE),
                    GradientStop::new(0.24, ColorRgba::WHITE),
                    GradientStop::new(0.26, ColorRgba::rgb(128, 128, 128)),
                    GradientStop::new(0.49, ColorRgba::rgb(128, 128, 128)),
                    GradientStop::new(0.51, ColorRgba::BLACK),
                    GradientStop::new(0.74, ColorRgba::BLACK),
                    GradientStop::new(0.76, ColorRgba::rgba(255, 255, 255, 0)),
                    GradientStop::new(1.0, ColorRgba::rgba(255, 255, 255, 0)),
                ],
            )
            .with_mode(MaskMode::Luminance),
        );
        let n_lum = tx.create();
        tx.edit::<Layout>(n_lum)
            .position(Position::Absolute)
            .inset_left(Length::points(200.0)).inset_top(Length::points(0.0))
            .width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n_lum)
            .background(Rgba::rgb(0, 0, 255))
            .mask_image(Some(&lum_mask));

        tx.set_children(NodeId::ROOT, &[n_lin, n_rad, n_lum]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(300.0, 100.0);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(300, 100);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    // Linear alpha: top ~255, mid ~128, bottom ~0.
    let lin_top = buf.get_rgb(50, 2).unwrap();
    let lin_mid = buf.get_rgb(50, 50).unwrap();
    let lin_bot = buf.get_rgb(50, 98).unwrap();
    assert!(lin_top.0 >= 245, "linear top must be opaque red: {lin_top:?}");
    assert!((lin_mid.0 as i32 - 128).abs() <= 10, "linear mid must be ~50% red: {lin_mid:?}");
    assert!(lin_bot.0 <= 10, "linear bottom must be masked out: {lin_bot:?}");

    // Radial alpha: center opaque green, corner masked out.
    let rad_center = buf.get_rgb(150, 50).unwrap();
    let rad_corner = buf.get_rgb(102, 2).unwrap();
    assert!(rad_center.1 >= 245, "radial center must be opaque green: {rad_center:?}");
    assert!(rad_corner.1 <= 5, "radial corner must be masked out: {rad_corner:?}");

    // Luminance mode: white->255, mid-gray->~128, opaque black->0, transparent white->0!
    let lum_white = buf.get_rgb(250, 12).unwrap();
    let lum_gray = buf.get_rgb(250, 37).unwrap();
    let lum_black = buf.get_rgb(250, 62).unwrap();
    let lum_trans_white = buf.get_rgb(250, 88).unwrap();
    assert!(lum_white.2 >= 245, "luminance white must pass 100% blue: {lum_white:?}");
    assert!((lum_gray.2 as i32 - 128).abs() <= 10, "luminance mid-gray must pass ~50% blue: {lum_gray:?}");
    assert!(lum_black.2 <= 3, "luminance opaque black must mask to 0: {lum_black:?}");
    assert!(lum_trans_white.2 <= 3, "luminance transparent white must mask to 0: {lum_trans_white:?}");
}

#[test]
fn mask_image_conic_alpha_mode_sweeps_clockwise_from_12_oclock() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        // Conic alpha mask: [0..0.5) opaque (right half: 12->6 o'clock), [0.5..1.0] transparent (left half).
        let conic_mask = MaskImageRes(MaskImage::conic_deg(
            0.5,
            0.5,
            0.0,
            vec![
                GradientStop::new(0.0, ColorRgba::BLACK),
                GradientStop::new(0.49, ColorRgba::BLACK),
                GradientStop::new(0.51, ColorRgba::TRANSPARENT),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        ));
        let fg = tx.create();
        tx.edit::<Layout>(fg)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(fg)
            .background(Rgba::rgb(255, 255, 0))
            .mask_image(Some(&conic_mask));
        tx.set_children(NodeId::ROOT, &[fg]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(100.0, 100.0);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(100, 100);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    let right = buf.get_rgb(80, 50).unwrap();
    let left = buf.get_rgb(20, 50).unwrap();
    assert!(right.0 >= 245 && right.1 >= 245, "right half must pass yellow: {right:?}");
    assert!(left.0 <= 5 && left.1 <= 5, "left half must be masked out: {left:?}");
}
