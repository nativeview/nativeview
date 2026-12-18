//! Pixel-verified Skia tests for unified `BoxShape` / `Visual::border_shape`:
//! - 180° check-badge cutout card (badge, clearance gap, concave-safe 3px border, zero bleed,
//!   DisplayList parity, hit-testing, and warm zero-alloc replay)
//! - Mixed `CornerKind` (`Scoop`, `Bevel`, `Notch`, `Squircle`), custom rounded polygon, and
//!   regular hexagon
//! - Gradient fill, outer & inset shadow (including translucent box interior cutout), positive
//!   `outline-offset` focus ring around concave cutout, semi-transparent border (no double-blend),
//!   and `overflow: clip` child clipping inside concave cutouts.

use core::f32::consts::{FRAC_1_SQRT_2, SQRT_2};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::shape::{BoxShapeExt, Cutout};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, Corner, CornerSpec, pct, px};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, Layout, Overflow, Position, Visual,
    register_core_tables,
};
use nativeview_test_support::count_allocs;

pub(super) fn make_backend(vw: f32, vh: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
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

#[inline]
pub(super) fn rgb(pb: &PixelBuffer, x: u32, y: u32) -> (u8, u8, u8) {
    pb.get_rgb(x, y).unwrap_or((0, 0, 0))
}

#[inline]
pub(super) fn close_rgb(actual: (u8, u8, u8), expected: (u8, u8, u8), tol: u8) -> bool {
    actual.0.abs_diff(expected.0) <= tol
        && actual.1.abs_diff(expected.1) <= tol
        && actual.2.abs_diff(expected.2) <= tol
}

#[test]
fn check_badge_180_cutout_card_pixels_parity_hit_test_and_zero_alloc() {
    register_core_tables();
    let bg = (12u8, 16u8, 28u8);
    let card_bg = (24u8, 34u8, 54u8);
    let border_col = (37u8, 137u8, 255u8);
    let badge_col = (56u8, 189u8, 248u8);
    let (vw, vh) = (240.0f32, 160.0f32);
    let (card_x, card_y, card_w, card_h) = (24.0f32, 24.0f32, 192.0f32, 112.0f32);

    let r = 16.0f32; // diameter/2 (12) + gap (4)
    let c = r * SQRT_2;
    let badge_d = 24.0f32;
    let card_shape = BoxShape::rect(16.0)
        .cutout(Corner::TopLeft, Cutout::circle(badge_d).gap(4.0).hug_deg(180.0));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, badge) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh))
            .position(Position::Relative);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(bg.0, bg.1, bg.2));

        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(card_x))
            .inset_top(Length::points(card_y))
            .width(Length::points(card_w))
            .height(Length::points(card_h));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(card_bg.0, card_bg.1, card_bg.2))
            .border_width(3.0)
            .border_color(Rgba::rgb(border_col.0, border_col.1, border_col.2))
            .border_shape(Some(&BoxShapeRes(card_shape.clone())));

        let badge = tx.create();
        tx.edit::<Layout>(badge)
            .position(Position::Absolute)
            .inset_left(Length::points(card_x + c - badge_d * 0.5))
            .inset_top(Length::points(card_y + c - badge_d * 0.5))
            .width(Length::points(badge_d))
            .height(Length::points(badge_d));
        tx.edit::<Visual>(badge)
            .background(Rgba::rgb(badge_col.0, badge_col.1, badge_col.2))
            .border_shape(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), px(12.0)))));

        tx.set_children(NodeId::ROOT, &[card, badge]);
        tx.commit_into(&mut changes);
        (card, badge)
    };

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");

    let mut pb = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut pb, ColorRgba::rgb(bg.0, bg.1, bg.2));

    // Optional PNG dump for visual inspection when requested via env var.
    if let Ok(path) = std::env::var("NV_DUMP_CHECK_CARD_PNG") {
        let img = crate::golden_support::rgba(&pb);
        let bytes = nativeview_golden::encode_png(img.view()).expect("encode png");
        std::fs::write(&path, bytes).expect("write check card png");
    }

    let cx = card_x + c;
    let cy = card_y + c;

    // 1. Badge center is badge color (not card bg).
    assert_eq!(rgb(&pb, cx.round() as u32, cy.round() as u32), badge_col, "badge center");

    // 2. Along the 180° concave arc (angles -35°..=+125° around badge center):
    //    - dist = 14.0 (middle of 4px gap between badge r=12 and cutout r=16): canvas bg (no bleed!)
    //    - dist = 17.5 (middle of 3px inner border [16..19]): bright blue border
    //    - dist = 24.0 (card interior): dark card bg
    for deg in (-35i32..=125).step_by(10) {
        let rad = (deg as f32).to_radians();
        let (s, cs) = rad.sin_cos();

        let gx = (cx + 14.0 * cs).round() as u32;
        let gy = (cy + 14.0 * s).round() as u32;
        assert!(
            close_rgb(rgb(&pb, gx, gy), bg, 4),
            "gap at deg={deg} ({gx},{gy}) must stay canvas bg {bg:?}, got {:?}",
            rgb(&pb, gx, gy)
        );

        let bx = (cx + 17.5 * cs).round() as u32;
        let by = (cy + 17.5 * s).round() as u32;
        assert!(
            close_rgb(rgb(&pb, bx, by), border_col, 16),
            "concave border at deg={deg} ({bx},{by}) must match border {border_col:?}, got {:?}",
            rgb(&pb, bx, by)
        );

        let ix = (cx + 24.0 * cs).round() as u32;
        let iy = (cy + 24.0 * s).round() as u32;
        assert!(
            close_rgb(rgb(&pb, ix, iy), card_bg, 4),
            "card interior at deg={deg} ({ix},{iy}) must match card bg {card_bg:?}, got {:?}",
            rgb(&pb, ix, iy)
        );
    }

    // 3. Zero border bleed outside outer_path on straight edges and top-left cavity corner.
    assert_eq!(rgb(&pb, card_x as u32 + 100, card_y as u32 - 2), bg, "above top edge");
    assert_eq!(rgb(&pb, card_x as u32 + 100, card_y as u32 + 1), border_col, "inside top border");
    assert_eq!(rgb(&pb, card_x as u32 + 2, card_y as u32 + 2), bg, "top-left cutout exterior");
    assert_eq!(rgb(&pb, card_x as u32 + 100, card_y as u32 + 60), card_bg, "card center");

    // 4. Flat DisplayList rendering parity against retained CompositorScene replay.
    let dl = backend.materialize_display_list().clone();
    let mut dl_surface = CpuSkiaSurface::new(vw as u32, vh as u32).expect("dl surface");
    dl_surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::rgb(bg.0, bg.1, bg.2), None)
        .expect("render dl");
    let mut dl_pb = PixelBuffer::new(vw as u32, vh as u32);
    dl_surface.copy_to_pixel_buffer(&mut dl_pb).expect("readback dl");
    assert_eq!(
        pb.to_rgba8(),
        dl_pb.to_rgba8(),
        "DisplayList path must match retained CompositorScene pixel-for-pixel"
    );

    // 5. Skia hit-testing respects `point_in_border_shape` on the concave cutout & circular badge.
    assert_eq!(backend.hit_test_any(&store, cx, cy), Some(badge), "badge center hits badge");
    let gap_x = cx + 14.0 * FRAC_1_SQRT_2;
    let gap_y = cy + 14.0 * FRAC_1_SQRT_2;
    assert_eq!(
        backend.hit_test_any(&store, gap_x, gap_y),
        Some(NodeId::ROOT),
        "4px gap inside card AABB must miss card and hit ROOT"
    );
    assert_eq!(
        backend.hit_test_any(&store, card_x + 100.0, card_y + 60.0),
        Some(card),
        "card body hits card"
    );

    // 6. Warm steady-state replay on persistent CpuSkiaSurface allocates 0 Rust heap bytes.
    let mut surface = CpuSkiaSurface::new(vw as u32, vh as u32).expect("cpu surface");
    {
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                ColorRgba::rgb(bg.0, bg.1, bg.2),
                Some((&store, registry)),
            )
            .expect("warmup");
    }
    let (res, allocs) = count_allocs(|| {
        let (scene, registry) = backend.scene_paint_parts();
        surface.render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::rgb(bg.0, bg.1, bg.2),
            Some((&store, registry)),
        )
    });
    res.expect("warm replay");
    assert_eq!(allocs, 0, "warm Skia BoxShape replay must allocate 0 Rust heap bytes");
}

#[test]
fn mixed_corner_kinds_custom_polygon_and_regular_hexagon_render_accurately() {
    register_core_tables();
    let bg = (0u8, 0u8, 0u8);
    let (vw, vh) = (360.0f32, 120.0f32);

    let mixed_shape = BoxShape::corners(
        CornerSpec::scoop(20.0),
        CornerSpec::bevel(20.0),
        CornerSpec::notch(20.0),
        CornerSpec::squircle(20.0),
    );
    let custom_poly = BoxShape::polygon([
        (pct(50.0), px(0.0)),
        (pct(100.0), pct(38.0)),
        (pct(82.0), pct(100.0)),
        (pct(18.0), pct(100.0)),
        (px(0.0), pct(38.0)),
    ])
    .round(10.0);
    let hex_shape = BoxShape::regular_polygon(6, 8.0);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh))
            .position(Position::Relative);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        let a = tx.create();
        tx.edit::<Layout>(a)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(a)
            .background(Rgba::rgb(240, 80, 80))
            .border_width(2.0)
            .border_color(Rgba::WHITE)
            .border_shape(Some(&BoxShapeRes(mixed_shape)));

        let b = tx.create();
        tx.edit::<Layout>(b)
            .position(Position::Absolute)
            .inset_left(Length::points(130.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(b)
            .background(Rgba::rgb(60, 200, 120))
            .border_shape(Some(&BoxShapeRes(custom_poly)));

        let c = tx.create();
        tx.edit::<Layout>(c)
            .position(Position::Absolute)
            .inset_left(Length::points(250.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(c)
            .background(Rgba::rgb(80, 140, 250))
            .border_shape(Some(&BoxShapeRes(hex_shape)));

        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let mut pb = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut pb, ColorRgba::BLACK);

    // Box A at (10, 10) 100x100: TL Scoop, TR Bevel, BR Notch, BL Squircle.
    assert_eq!(rgb(&pb, 60, 60), (240, 80, 80), "mixed box center");
    // TL Scoop (r=20): (10+8, 10+8) is inside scoop cavity -> bg; (10+24, 10+24) -> fill.
    assert_eq!(rgb(&pb, 18, 18), bg, "TL scoop cavity");
    assert_eq!(rgb(&pb, 34, 34), (240, 80, 80), "TL scoop interior");
    // TR Bevel (r=20): (10+96, 10+4) outside bevel diagonal -> bg; (10+84, 10+16) -> fill.
    assert_eq!(rgb(&pb, 106, 14), bg, "TR bevel exterior");
    assert_eq!(rgb(&pb, 94, 26), (240, 80, 80), "TR bevel interior");
    // BR Notch (20x20 square cutout): (10+90, 10+90) is bg, while (10+75, 10+90) & (10+90, 10+75) are fill!
    assert_eq!(rgb(&pb, 100, 100), bg, "BR notch cutout");
    assert_eq!(rgb(&pb, 85, 100), (240, 80, 80), "BR notch left arm");
    assert_eq!(rgb(&pb, 100, 85), (240, 80, 80), "BR notch top arm");
    // BL Squircle (r=20): (10+2, 10+98) is bg; (10+20, 10+80) is fill.
    assert_eq!(rgb(&pb, 12, 108), bg, "BL squircle corner exterior");
    assert_eq!(rgb(&pb, 30, 90), (240, 80, 80), "BL squircle interior");

    // Box B: rounded pentagon at (130, 10) 100x100.
    assert_eq!(rgb(&pb, 180, 60), (60, 200, 120), "pentagon center");
    assert_eq!(rgb(&pb, 134, 14), bg, "pentagon TL AABB corner clipped");
    assert_eq!(rgb(&pb, 226, 14), bg, "pentagon TR AABB corner clipped");

    // Box C: regular hexagon at (250, 10) 100x100.
    assert_eq!(rgb(&pb, 300, 60), (80, 140, 250), "hexagon center");
    assert_eq!(rgb(&pb, 254, 14), bg, "hexagon TL AABB corner clipped");
    assert_eq!(rgb(&pb, 346, 106), bg, "hexagon BR AABB corner clipped");
}

#[test]
fn gradient_shadows_outline_semi_transparent_border_and_child_clip_on_shaped_boxes() {
    register_core_tables();
    let bg = (10u8, 10u8, 14u8);
    let (vw, vh) = (440.0f32, 260.0f32);

    let hex = BoxShape::regular_polygon(6, 8.0);
    let cutout_shape = BoxShape::rect(14.0)
        .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    let r_cut = 16.0f32;
    let c_cut = r_cut * SQRT_2;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh))
            .position(Position::Relative);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(bg.0, bg.1, bg.2));

        // 1. Gradient-filled regular hexagon at (20, 20) 90x90.
        let grad_hex = tx.create();
        tx.edit::<Layout>(grad_hex)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(90.0))
            .height(Length::points(90.0));
        tx.edit::<Visual>(grad_hex)
            .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
                90.0,
                [
                    GradientStop::new(0.0, ColorRgba::rgb(255, 20, 20)),
                    GradientStop::new(1.0, ColorRgba::rgb(20, 40, 255)),
                ],
            ))))
            .border_shape(Some(&BoxShapeRes(hex.clone())));

        // 2. Outer drop shadow on translucent shaped card at (140, 20) 90x90.
        //    Translucent blue fill + red drop shadow: shadow must appear outside shifted right/bottom
        //    AND must NOT bleed underneath the translucent card interior!
        let outer_shadow_box = tx.create();
        tx.edit::<Layout>(outer_shadow_box)
            .position(Position::Absolute)
            .inset_left(Length::points(140.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(90.0))
            .height(Length::points(90.0));
        tx.edit::<Visual>(outer_shadow_box)
            .background(Rgba::new(20, 40, 200, 128))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(10.0, 10.0, 4.0, Rgba::rgb(255, 0, 0)),
            ])))
            .border_shape(Some(&BoxShapeRes(BoxShape::bevel(16.0))));

        // 3. Inset shadow on shaped box at (270, 20) 90x90 with 3px border.
        let inset_shadow_box = tx.create();
        tx.edit::<Layout>(inset_shadow_box)
            .position(Position::Absolute)
            .inset_left(Length::points(270.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(90.0))
            .height(Length::points(90.0));
        tx.edit::<Visual>(inset_shadow_box)
            .background(Rgba::rgb(30, 30, 36))
            .border_width(3.0)
            .border_color(Rgba::rgb(200, 200, 200))
            .box_shadows(Some(&BoxShadows::new([
                BoxShadow::new(8.0, 8.0, 4.0, Rgba::rgb(0, 255, 0)).inset(),
            ])))
            .border_shape(Some(&BoxShapeRes(BoxShape::squircle(18.0))));

        // 4. Positive `outline-offset` focus ring on 180° cutout card at (24, 140) 140x96.
        let outline_card = tx.create();
        tx.edit::<Layout>(outline_card)
            .position(Position::Absolute)
            .inset_left(Length::points(24.0))
            .inset_top(Length::points(140.0))
            .width(Length::points(140.0))
            .height(Length::points(96.0));
        tx.edit::<Visual>(outline_card)
            .background(Rgba::rgb(30, 42, 66))
            .outline_width(3.0)
            .outline_offset(4.0)
            .outline_color(Rgba::rgb(250, 204, 21))
            .border_shape(Some(&BoxShapeRes(cutout_shape.clone())));

        // 5. Child `overflow: clip` inside concave cutout + semi-transparent inner border at (210, 140) 140x96.
        let clip_card = tx.create();
        tx.edit::<Layout>(clip_card)
            .position(Position::Absolute)
            .inset_left(Length::points(210.0))
            .inset_top(Length::points(140.0))
            .width(Length::points(140.0))
            .height(Length::points(96.0));
        tx.edit::<Visual>(clip_card)
            .background(Rgba::rgb(20, 20, 30))
            .border_width(4.0)
            .border_color(Rgba::new(255, 255, 255, 128))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .border_shape(Some(&BoxShapeRes(cutout_shape)));
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(140.0))
            .height(Length::points(96.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(236, 72, 153));
        tx.set_children(clip_card, &[child]);

        tx.set_children(
            NodeId::ROOT,
            &[grad_hex, outer_shadow_box, inset_shadow_box, outline_card, clip_card],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let mut pb = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut pb, ColorRgba::rgb(bg.0, bg.1, bg.2));

    // 1. Gradient hexagon: left side reddish, right side bluish, AABB corner untouched.
    let left_px = rgb(&pb, 38, 65);
    let right_px = rgb(&pb, 92, 65);
    assert!(left_px.0 > 160 && left_px.2 < 100, "left hex should be red-dominant, got {left_px:?}");
    assert!(right_px.2 > 160 && right_px.0 < 100, "right hex should be blue-dominant, got {right_px:?}");
    assert_eq!(rgb(&pb, 22, 22), bg, "gradient must clip to hexagon AABB corner");

    // 2. Outer drop shadow on translucent beveled box:
    //    - Outside bottom-right shift at (235, 70): bright red shadow!
    //    - Inside translucent box at (185, 65): blended blue over dark bg, red channel stays low (< 40)!
    let sh_out = rgb(&pb, 235, 70);
    assert!(sh_out.0 > 120, "outer drop shadow must appear outside right edge, got {sh_out:?}");
    // Blurred halo (sigma = 2) just past the shifted right edge x = 240: partial red coverage,
    // proving the blur mask filter ran; ~3 sigma further out it fades back to canvas bg.
    let halo = rgb(&pb, 241, 70);
    assert!(
        (25..200).contains(&halo.0) && halo.0 < sh_out.0,
        "outer shadow must blur past the shifted edge (partial red halo), got {halo:?}"
    );
    let halo_tail = rgb(&pb, 247, 70);
    assert!(close_rgb(halo_tail, bg, 12), "halo must fade out to bg, got {halo_tail:?}");
    let box_in = rgb(&pb, 185, 65);
    assert!(
        box_in.0 < 40 && box_in.2 > 80,
        "outer shadow must be clipped out under translucent box interior, got {box_in:?}"
    );

    // 3. Inset shadow on squircle box at (270, 20) 90x90:
    //    - Inside top-left inner border at (278, 30): green inset shadow visible!
    //    - Outside box at (266, 65): zero bleed!
    //    - Far bottom-right interior at (345, 95): dark card fill (no green)!
    let in_sh = rgb(&pb, 276, 40);
    assert!(in_sh.1 > 100, "inset shadow must glow inside top-left edge, got {in_sh:?}");
    // Falloff past the shifted hole edge (x = 270 + 3 + 8 = 281): blurred partial green.
    let falloff = rgb(&pb, 282, 65);
    assert!(
        (45..200).contains(&falloff.1) && falloff.1 < in_sh.1,
        "inset shadow must blur past the shifted hole edge, got {falloff:?}"
    );
    assert_eq!(rgb(&pb, 266, 65), bg, "inset shadow must never bleed outside box");
    let far_in = rgb(&pb, 340, 95);
    assert!(far_in.1 < 50, "far interior should stay unshadowed, got {far_in:?}");

    // 4. Positive `outline-offset` (4px gap, 3px yellow ring) on 180° cutout card at (24, 140):
    let yellow = (250u8, 204u8, 21u8);
    // Top straight edge: card top is y=140 -> gap [136..140), yellow outline [133..136).
    assert_eq!(rgb(&pb, 100, 138), bg, "4px outline-offset gap above top edge");
    assert!(close_rgb(rgb(&pb, 100, 134), yellow, 8), "yellow focus ring above top edge");
    // Concave cutout concentric outline: badge center at (24 + c_cut, 140 + c_cut).
    // Card edge is at dist=16, 4px gap at dist=14, yellow outline at dist=10.5 (inset=-7..-4).
    let ocx = 24.0 + c_cut;
    let ocy = 140.0 + c_cut;
    let gap_p = rgb(
        &pb,
        (ocx + 14.0 * FRAC_1_SQRT_2).round() as u32,
        (ocy + 14.0 * FRAC_1_SQRT_2).round() as u32,
    );
    let ring_p = rgb(
        &pb,
        (ocx + 10.5 * FRAC_1_SQRT_2).round() as u32,
        (ocy + 10.5 * FRAC_1_SQRT_2).round() as u32,
    );
    assert!(close_rgb(gap_p, bg, 8), "outline gap inside concave cutout must be bg, got {gap_p:?}");
    assert!(
        close_rgb(ring_p, yellow, 24),
        "outline ring must wrap concentrically inside concave cutout, got {ring_p:?}"
    );

    // 5. Child `overflow: clip` inside 180° cutout at (210, 140) + semi-transparent white border:
    let ccx = 210.0 + c_cut;
    let ccy = 140.0 + c_cut;
    // Inside cutout cavity (dist = 12): must be canvas bg (magenta child clipped away!).
    let cav_p = rgb(
        &pb,
        (ccx + 12.0 * FRAC_1_SQRT_2).round() as u32,
        (ccy + 12.0 * FRAC_1_SQRT_2).round() as u32,
    );
    assert_eq!(cav_p, bg, "overflow: clip must clip child out of concave cutout cavity");
    // Deep inside card: magenta child fills interior!
    assert_eq!(rgb(&pb, 290, 190), (236, 72, 153), "child paints inside shaped card");
    // Semi-transparent white border (alpha = 128) blended exactly once over the dark card bg
    // (20, 20, 30) -> (138, 138, 143), on the straight top edge and the concave cutout arc. A
    // double blend gives ~(196, 196, 199); a child not clipped at `inset = border_width` gives a
    // magenta-tinted ~(246, 164, 204).
    let once = (138u8, 138u8, 143u8);
    let straight_border = rgb(&pb, 290, 142);
    let concave_border = rgb(
        &pb,
        (ccx + 18.0 * FRAC_1_SQRT_2).round() as u32,
        (ccy + 18.0 * FRAC_1_SQRT_2).round() as u32,
    );
    assert!(close_rgb(straight_border, once, 6), "straight border, got {straight_border:?}");
    assert!(close_rgb(concave_border, once, 10), "concave border, got {concave_border:?}");
}
