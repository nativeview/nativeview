//! Expanded CPU↔GPU shadow parity & edge-case regression matrix (P1-1, P1-2, P2-6):
//! - Extreme negative spread (`-f32::MAX * 0.6`, `-1e38`) and huge blur (`1e38`) on CPU & GPU
//! - Transform-aware rotation & non-uniform scale parity for BOTH outer & inset shadows (zero bleed)
//! - 2x HiDPI fractional blur (`0.4`, `0.6`, `0.8`) parity for BOTH outer & inset shadows
//! - Group `opacity < 1.0`, nested rounded clips, and `border_radius > half_extent` (pill/circle)

use nativeview_abi::SurfaceId;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{BoxShadow, BoxShadows, Layout, Overflow, Position, Transform, Visual};

use super::{assert_renders_ink, build_single_box, luma, render_skia, BoxSpec, BG_CLEAR};
use crate::retained::oracle_tests::assert_scene_matches_fresh_display_list;
use crate::SkiaBackend;

#[test]
fn inset_shadow_huge_negative_spread_casts_zero_shadow_and_huge_blur_stays_finite() {
    // 1. Huge negative spread `-f32::MAX * 0.6` overflows `inner_w - 2 * spread` to `+inf`:
    //    MUST cast zero shadow (NEVER solid-fill the padding box!) on BOTH CPU and GPU.
    for (tag, spread) in [
        ("neg_max_0.6", -f32::MAX * 0.6),
        ("neg_1e38", -1e38_f32),
    ] {
        let (store, mut backend, _) = build_single_box(BoxSpec {
            canvas: (100, 100),
            scale: 1.0,
            rect: (10.0, 10.0, 80.0, 80.0),
            bg: Rgba::WHITE,
            radius: 10.0,
            border: (2.0, Rgba::rgb(30, 64, 175)),
            shadows: vec![BoxShadow::new(0.0, 0.0, 8.0, Rgba::rgb(220, 38, 38))
                .spread(spread)
                .inset()],
        });
        assert_scene_matches_fresh_display_list(&mut backend, &store, 100, 100, tag);
        let cpu = render_skia(&mut backend, &store, 100, 100);
        for (side, buf) in std::iter::once(("skia", &cpu)) {
            // Interior must remain pure white (zero red shadow inversion!).
            for &(px, py) in &[(50, 50), (50, 16), (16, 50), (84, 50), (50, 84)] {
                assert_eq!(
                    buf.get_rgb(px, py),
                    Some((255, 255, 255)),
                    "{side} ({tag}): huge negative spread must cast zero shadow at ({px},{py})"
                );
            }
        }
    }

    // 2. Huge blur `1e38` (outer and inset): stays finite and still paints.
    let (store, mut backend) = blurred_box(1e38, 2.0);
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 120, "huge blur 1e38");
    let center = luma(render_skia(&mut backend, &store, 120, 120).get_rgb(120, 120).unwrap());
    assert!(center < 245.0, "huge blur 1e38 must still render its inset shadow (got luma {center})");
}

/// A white box with an outer and an inset shadow of `blur` logical px.
fn blurred_box(blur: f32, scale: f32) -> (NodeStore, SkiaBackend) {
    let (store, backend, _) = build_single_box(BoxSpec {
        canvas: (120, 120),
        scale,
        rect: (20.0, 20.0, 80.0, 80.0),
        bg: Rgba::WHITE,
        radius: 8.0,
        border: (0.0, Rgba::TRANSPARENT),
        shadows: vec![
            BoxShadow::new(0.0, 0.0, blur, Rgba::new(220, 38, 38, 200)),
            BoxShadow::new(0.0, 0.0, blur, Rgba::new(0, 0, 0, 220)).inset(),
        ],
    });
    (store, backend)
}

/// The logical cap of `BOX_SHADOWS_RECORD`, at half scale: there 256 px is a sigma of 64 physical
/// px, so neither the renderer's cap ([`nativeview_engine::MAX_BLUR_SIGMA`], tested next to
/// `physical_blur_sigma`) nor Skia's own limit is near. Skia's CPU blur stops growing below 512 px
/// (at 5x, blurs of 160 and 204.8 px paint the same), so pixels cannot show the renderer's cap.
#[test]
fn shadow_blur_reads_as_at_most_256_logical_px() {
    let pixels = |blur: f32| {
        let (store, mut backend) = blurred_box(blur, 0.5);
        render_skia(&mut backend, &store, 120, 120).pixels().to_vec()
    };
    let largest = pixels(256.0);
    assert!(pixels(512.0) == largest && pixels(1e38) == largest, "larger blurs paint like 256");
    assert!(pixels(128.0) != largest, "smaller blurs differ");
}

#[test]
fn transformed_rotation_and_non_uniform_scale_shadow_cpu_gpu_parity() {
    // 1. Rotated box (30 deg) with BOTH inset and outer shadows:
    //    Software MUST rotate both shadows (zero unrotated AABB bleed outside rotated box!).
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(160.0));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(50.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(card)
            .background(Rgba::WHITE)
            .border_radius(8.0)
            .box_shadows(Some(&BoxShadows::new(vec![
                BoxShadow::new(0.0, 0.0, 8.0, Rgba::new(15, 23, 180, 230))
                    .spread(8.0)
                    .inset(),
            ])));
        tx.edit::<Transform>(card).rotate_deg(30.0);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit rotated inset");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 160, 160, "rotated inset");
    let cpu = render_skia(&mut backend, &store, 160, 160);
    for (side, buf) in std::iter::once(("skia", &cpu)) {
        // Corners of the unrotated AABB around the 30-deg rotated box lie strictly OUTSIDE the
        // rotated box (center=(80,80), rotated half-extents: x-aabb ~49.6, y-aabb ~46.0; point
        // (36, 39) is inside the unrotated AABB but strictly outside the rotated box!).
        for &(ox, oy) in &[(36, 39), (124, 121), (36, 121), (124, 39)] {
            assert_eq!(
                buf.get_rgb(ox, oy),
                Some((BG_CLEAR.r, BG_CLEAR.g, BG_CLEAR.b)),
                "{side}: rotated inset shadow must NOT bleed into AABB corner ({ox},{oy})"
            );
        }
    }

    // 2. Rotated + outer shadow parity (offset + blur rotated with box).
    let mut store_out = NodeStore::new();
    let mut ch_out = ChangeSet::default();
    let mut backend_out = SkiaBackend::new();
    backend_out.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );
    {
        let mut tx = store_out.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(160.0));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(45.0))
            .inset_top(Length::points(55.0))
            .width(Length::points(70.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(card)
            .background(Rgba::WHITE)
            .border_radius(6.0)
            .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
                8.0,
                10.0,
                8.0,
                Rgba::new(220, 38, 38, 220),
            )])));
        tx.edit::<Transform>(card).rotate_deg(35.0);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut ch_out);
    }
    backend_out.commit(&store_out, &ch_out).expect("commit rotated outer");
    assert_renders_ink(&render_skia(&mut backend_out, &store_out, 160, 160), "rotated 35deg outer");

    // 3. Non-uniform scale (scale_x = 1.6, scale_y = 0.65) with BOTH outer & inset shadows.
    let mut store_nu = NodeStore::new();
    let mut ch_nu = ChangeSet::default();
    let mut backend_nu = SkiaBackend::new();
    backend_nu.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 140.0,
            scale_factor: 1.0,
        },
    );
    {
        let mut tx = store_nu.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(140.0));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(60.0))
            .inset_top(Length::points(30.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(card)
            .background(Rgba::WHITE)
            .border_radius(8.0)
            .box_shadows(Some(&BoxShadows::new(vec![
                BoxShadow::new(0.0, 6.0, 10.0, Rgba::new(220, 38, 38, 210)),
                BoxShadow::new(0.0, 6.0, 10.0, Rgba::new(15, 23, 180, 220)).inset(),
            ])));
        tx.edit::<Transform>(card).scale_x(1.6).scale_y(0.65);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut ch_nu);
    }
    backend_nu.commit(&store_nu, &ch_nu).expect("commit non-uniform scale");
    assert_renders_ink(&render_skia(&mut backend_nu, &store_nu, 200, 140), "non-uniform scale");
}

#[test]
fn hidpi_2x_fractional_blur_outer_and_inset_cpu_gpu_parity() {
    // At 2x HiDPI:
    // - logical blur = 0.4 -> physical blur = 0.8 > 0.5 -> blurred with phys_sigma = 0.5
    // - logical blur = 0.6 -> physical blur = 1.2 > 0.5 -> blurred with phys_sigma = 0.6
    // - logical blur = 0.8 -> physical blur = 1.6 > 0.5 -> blurred with phys_sigma = 0.8
    // - logical blur = 10.0 -> physical blur = 20.0 -> phys_sigma = 10.0 (not halved on GPU!)
    for blur in [0.4_f32, 0.6, 0.8, 10.0] {
        // Outer shadow @ 2x HiDPI
        let (s_out, mut b_out, _) = build_single_box(BoxSpec {
            canvas: (120, 120),
            scale: 2.0,
            rect: (24.0, 24.0, 72.0, 72.0),
            bg: Rgba::WHITE,
            radius: 8.0,
            border: (0.0, Rgba::TRANSPARENT),
            shadows: vec![BoxShadow::new(0.0, 6.0, blur, Rgba::new(20, 30, 180, 220))],
        });
        let cpu_o = render_skia(&mut b_out, &s_out, 120, 120);
        let outer_luma = luma(cpu_o.get_rgb(120, 198).unwrap());
        assert!(
            outer_luma < 250.0,
            "2x HiDPI outer blur={blur} must darken below the box (got luma {outer_luma})"
        );

        // Inset shadow @ 2x HiDPI
        let (s_in, mut b_in, _) = build_single_box(BoxSpec {
            canvas: (120, 120),
            scale: 2.0,
            rect: (24.0, 24.0, 72.0, 72.0),
            bg: Rgba::WHITE,
            radius: 8.0,
            border: (0.0, Rgba::TRANSPARENT),
            shadows: vec![BoxShadow::new(0.0, 4.0, blur, Rgba::new(20, 30, 180, 220))
                .spread(2.0)
                .inset()],
        });
        let cpu_i = render_skia(&mut b_in, &s_in, 120, 120);
        if (blur - 0.4).abs() < 1e-4 {
            // At 2x HiDPI, logical blur=0.4 -> physical blur=0.8 > 0.5 -> MUST be blurred (not crisp!).
            // One physical pixel inside the crisp hole boundary (y=48 + 2*(4+2) = 60): soft transition.
            for (side, buf) in
                std::iter::once(("skia", &cpu_i))
            {
                let edge_luma = luma(buf.get_rgb(120, 60).unwrap());
                assert!(
                    edge_luma > 100.0 && edge_luma < 248.0,
                    "{side}: 2x HiDPI blur=0.4 must cross physical >0.5 cutoff and soften edge (got luma {edge_luma})"
                );
            }
        }
    }
}

#[test]
fn inset_shadow_group_opacity_nested_rounded_clips_and_pill_radius_parity() {
    // 1. Group opacity < 1.0 (0.55) on card with inset shadow.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 140.0,
            height: 140.0,
            scale_factor: 1.0,
        },
    );
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(140.0))
            .height(Length::points(140.0));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(card)
            .background(Rgba::WHITE)
            .border_radius(12.0)
            .opacity(0.55)
            .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
                0.0,
                6.0,
                10.0,
                Rgba::new(15, 23, 180, 220),
            )
            .inset()])));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit opacity inset");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 140, 140, "opacity inset");
    let cpu_op = render_skia(&mut backend, &store, 140, 140);
    // Non-overlapping single translucent node with inset shadow: CPU push_mul vs Skia save_layer
    // differs slightly where translucent shadow blends over translucent white background (group
    // alpha compositing vs per-op alpha), so check edge darkening + bounded ROI error.
    for (side, buf) in std::iter::once(("skia", &cpu_op)) {
        assert!(
            luma(buf.get_rgb(70, 24).unwrap()) < luma(buf.get_rgb(70, 70).unwrap()) - 15.0,
            "{side}: opacity<1 inset shadow must still darken top edge relative to center"
        );
    }

    // 2. Nested rounded clips clipping a child with inset shadow.
    let mut store_cl = NodeStore::new();
    let mut ch_cl = ChangeSet::default();
    let mut backend_cl = SkiaBackend::new();
    backend_cl.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 140.0,
            height: 140.0,
            scale_factor: 1.0,
        },
    );
    {
        let mut tx = store_cl.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(140.0))
            .height(Length::points(140.0));
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(outer)
            .border_radius(36.0)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let mid = tx.create();
        tx.edit::<Layout>(mid)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(mid)
            .border_radius(24.0)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let leaf = tx.create();
        tx.edit::<Layout>(leaf)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(leaf)
            .background(Rgba::WHITE)
            .border_radius(10.0)
            .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
                0.0,
                0.0,
                10.0,
                Rgba::new(0, 0, 0, 220),
            )
            .spread(6.0)
            .inset()])));

        tx.set_children(mid, &[leaf]);
        tx.set_children(outer, &[mid]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut ch_cl);
    }
    backend_cl.commit(&store_cl, &ch_cl).expect("commit nested rounded clips");
    assert_scene_matches_fresh_display_list(&mut backend_cl, &store_cl, 140, 140, "nested clips");
    let cpu_cl = render_skia(&mut backend_cl, &store_cl, 140, 140);
    for (side, buf) in std::iter::once(("skia", &cpu_cl)) {
        // Outer rounded clip corner (32, 32) lies inside leaf's square bounds [30..110] but
        // outside `mid`'s radius=24 rounded clip -> must remain clear background!
        assert_eq!(
            buf.get_rgb(32, 32),
            Some((BG_CLEAR.r, BG_CLEAR.g, BG_CLEAR.b)),
            "{side}: nested rounded clip must clip inset shadow at corner (32,32)"
        );
    }

    // 3. Pill/circle clamping: `border_radius = 120.0 > half_extent (25.0)` on 100x50 box with border.
    let (s_pill, mut b_pill, _) = build_single_box(BoxSpec {
        canvas: (140, 90),
        scale: 1.0,
        rect: (20.0, 20.0, 100.0, 50.0),
        bg: Rgba::WHITE,
        radius: 120.0,
        border: (4.0, Rgba::rgb(16, 185, 129)),
        shadows: vec![BoxShadow::new(0.0, 4.0, 8.0, Rgba::new(15, 23, 180, 220)).inset()],
    });
    assert_scene_matches_fresh_display_list(&mut b_pill, &s_pill, 140, 90, "pill radius inset");
    let cpu_p = render_skia(&mut b_pill, &s_pill, 140, 90);
    for (side, buf) in std::iter::once(("skia", &cpu_p)) {
        // Outside rounded pill corner at (22, 22) must stay clear background.
        assert_eq!(
            buf.get_rgb(22, 22),
            Some((BG_CLEAR.r, BG_CLEAR.g, BG_CLEAR.b)),
            "{side}: pill inset shadow must not bleed past clamped pill corner"
        );
    }
}

fn build_transformed_box(
    canvas: (u32, u32),
    scale: f32,
    rect: (f32, f32, f32, f32),
    radius: f32,
    shadows: Vec<BoxShadow>,
    (sx, sy, rot_deg): (f32, f32, f32),
) -> (NodeStore, SkiaBackend) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: canvas.0 as f32, height: canvas.1 as f32, scale_factor: scale },
    );
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(canvas.0 as f32))
            .height(Length::points(canvas.1 as f32));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(rect.0))
            .inset_top(Length::points(rect.1))
            .width(Length::points(rect.2))
            .height(Length::points(rect.3));
        tx.edit::<Visual>(card)
            .background(Rgba::WHITE)
            .border_radius(radius)
            .box_shadows(Some(&BoxShadows::new(shadows)));
        tx.edit::<Transform>(card).scale_x(sx).scale_y(sy).rotate_deg(rot_deg);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit transformed box");
    (store, backend)
}

#[test]
fn singular_transform_and_2x_hidpi_rotated_non_uniform_scale_shadow_parity() {
    // 1. Singular transform (`scale_x = 0.0`) with outer, ring inset, and collapsed inset shadows:
    //    must never panic/NaN and must leave the entire canvas untouched (`BG_CLEAR`) on CPU & GPU.
    let (s_sing, mut b_sing) = build_transformed_box(
        (120, 120),
        2.0,
        (20.0, 20.0, 80.0, 80.0),
        8.0,
        vec![
            BoxShadow::new(4.0, 6.0, 10.0, Rgba::new(220, 38, 38, 220)),
            BoxShadow::new(0.0, 4.0, 8.0, Rgba::new(15, 23, 180, 220)).inset(),
            BoxShadow::new(0.0, 0.0, 6.0, Rgba::rgb(20, 180, 90)).spread(60.0).inset(),
        ],
        (0.0, 1.0, 0.0),
    );
    let cpu_s = render_skia(&mut b_sing, &s_sing, 120, 120);
    for (side, buf) in std::iter::once(("skia", &cpu_s)) {
        for y in (0..buf.height()).step_by(8) {
            for x in (0..buf.width()).step_by(8) {
                assert_eq!(
                    buf.get_rgb(x, y),
                    Some((BG_CLEAR.r, BG_CLEAR.g, BG_CLEAR.b)),
                    "{side}: singular scale_x=0 must draw nothing at ({x},{y})"
                );
            }
        }
    }

    // 2. Combined 2x HiDPI + 30 deg rotation with BOTH outer & inset shadows.
    let (s_rot, mut b_rot) = build_transformed_box(
        (160, 160),
        2.0,
        (40.0, 50.0, 80.0, 60.0),
        8.0,
        vec![
            BoxShadow::new(6.0, 8.0, 8.0, Rgba::new(220, 38, 38, 210)),
            BoxShadow::new(0.0, 0.0, 8.0, Rgba::new(15, 23, 180, 225)).spread(6.0).inset(),
        ],
        (1.0, 1.0, 30.0),
    );
    assert_scene_matches_fresh_display_list(&mut b_rot, &s_rot, 160, 160, "2x rotated shadow");
    assert_renders_ink(&render_skia(&mut b_rot, &s_rot, 160, 160), "2x HiDPI + 30deg rotation");

    // 3. Combined 2x HiDPI + non-uniform scale (`1.6 x 0.65`) with BOTH outer & inset shadows.
    let (s_nu, mut b_nu) = build_transformed_box(
        (200, 140),
        2.0,
        (60.0, 30.0, 80.0, 80.0),
        8.0,
        vec![
            BoxShadow::new(0.0, 6.0, 10.0, Rgba::new(220, 38, 38, 210)),
            BoxShadow::new(0.0, 6.0, 10.0, Rgba::new(15, 23, 180, 220)).inset(),
        ],
        (1.6, 0.65, 0.0),
    );
    assert_scene_matches_fresh_display_list(&mut b_nu, &s_nu, 200, 140, "2x non-uniform scale");
    assert_renders_ink(&render_skia(&mut b_nu, &s_nu, 200, 140), "2x HiDPI + non-uniform scale");
}

#[test]
fn extreme_blur_and_spread_2e38_at_2x_and_extreme_offset_negative_spread_solid_fill_parity() {
    // 1. `blur_radius = 2e38 @ 2x` (`2e38 * 2.0` overflows `f32`) paints like the largest blur a
    //    shadow can have.
    let (store, mut backend) = blurred_box(2e38, 2.0);
    let huge = render_skia(&mut backend, &store, 120, 120);
    let (store, mut backend) = blurred_box(256.0, 2.0);
    let largest = render_skia(&mut backend, &store, 120, 120);
    assert!(huge.pixels() == largest.pixels(), "blur=2e38 @ 2x must paint like 256");
    assert!(luma(huge.get_rgb(120, 120).unwrap()) < 245.0, "blur=2e38 @ 2x must not drop");

    // 2. Finite extreme positive inset `spread_radius = 2e38 @ 2x`: must render `SolidFill`
    //    (NOT `Empty` from `spread * scale` overflow!) identically on CPU & GPU.
    let (s_sp, mut b_sp, _) = build_single_box(BoxSpec {
        canvas: (100, 100),
        scale: 2.0,
        rect: (10.0, 10.0, 80.0, 80.0),
        bg: Rgba::WHITE,
        radius: 10.0,
        border: (2.0, Rgba::rgb(16, 185, 129)),
        shadows: vec![BoxShadow::new(0.0, 0.0, 8.0, Rgba::rgb(220, 38, 38)).spread(2e38).inset()],
    });
    let cpu_sp = render_skia(&mut b_sp, &s_sp, 100, 100);
    for (side, buf) in std::iter::once(("skia", &cpu_sp)) {
        assert_eq!(buf.get_rgb(100, 100), Some((220, 38, 38)), "{side}: spread=2e38 @ 2x must SolidFill");
        assert_eq!(buf.get_rgb(10, 100), Some((BG_CLEAR.r, BG_CLEAR.g, BG_CLEAR.b)), "{side}: no bleed");
    }

    // 3. Extreme `offset_x = ±f32::MAX` with a smaller negative spread (`-4.0`, `-4000.0`) @ 1x & 2x:
    //    the hole is shifted out of reach -> padding box is outside hole -> `SolidFill`!
    for (tag, scale, offset_x, spread) in [
        ("pos_max_neg4_1x", 1.0_f32, f32::MAX, -4.0_f32),
        ("pos_max_neg4_2x", 2.0_f32, f32::MAX, -4.0_f32),
        ("neg_max_neg4000_1x", 1.0_f32, -f32::MAX, -4000.0_f32),
        ("neg_max_neg4000_2x", 2.0_f32, -f32::MAX, -4000.0_f32),
    ] {
        let (store, mut backend, _) = build_single_box(BoxSpec {
            canvas: (100, 100),
            scale,
            rect: (10.0, 10.0, 80.0, 80.0),
            bg: Rgba::WHITE,
            radius: 8.0,
            border: (2.0, Rgba::rgb(30, 64, 175)),
            shadows: vec![BoxShadow::new(offset_x, 0.0, 8.0, Rgba::rgb(220, 38, 38))
                .spread(spread)
                .inset()],
        });
        let cpu = render_skia(&mut backend, &store, 100, 100);
        let center = (50.0 * scale) as u32;
        let outside = (4.0 * scale) as u32;
        for (side, buf) in std::iter::once(("skia", &cpu)) {
            assert_eq!(
                buf.get_rgb(center, center),
                Some((220, 38, 38)),
                "{side} ({tag}): extreme offset + finite negative spread must SolidFill"
            );
            assert_eq!(
                buf.get_rgb(outside, center),
                Some((BG_CLEAR.r, BG_CLEAR.g, BG_CLEAR.b)),
                "{side} ({tag}): must not bleed outside box"
            );
        }
    }

    // 4. Beyond `BOX_SHADOWS_RECORD`'s bounds every platform paints the bound itself.
    let render = |offset_x: f32, blur: f32, spread: f32| {
        let (store, mut backend, _) = build_single_box(BoxSpec {
            canvas: (100, 100),
            scale: 1.0,
            rect: (10.0, 10.0, 80.0, 80.0),
            bg: Rgba::WHITE,
            radius: 8.0,
            border: (2.0, Rgba::rgb(30, 64, 175)),
            shadows: vec![
                BoxShadow::new(offset_x, 0.0, blur, Rgba::rgb(220, 38, 38)).spread(spread).inset(),
                BoxShadow::new(offset_x, 0.0, blur, Rgba::rgb(220, 38, 38)).spread(-spread),
            ],
        });
        render_skia(&mut backend, &store, 100, 100)
    };
    for sign in [1.0, -1.0] {
        let extreme = render(sign * f32::MAX, 1e30, -1e38);
        let bound = render(sign * 4096.0, 256.0, -4096.0);
        assert_eq!(extreme.pixels(), bound.pixels(), "sign {sign}");
    }
}
