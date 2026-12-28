use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_glass::{Glass, GlassSpec};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, CornerCurve, Layout, Position, Visual};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

use crate::GlassSkiaSystem;

install_counting_allocator!();

fn render_frames(
    store: &NodeStore,
    changes: &ChangeSet,
    w: u32,
    h: u32,
    frames: usize,
) -> (PixelBuffer, CpuSkiaSurface, SkiaBackend) {
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GlassSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(store, changes).expect("commit");
    let mut surface = CpuSkiaSurface::new_with_scale(w, h, 1.0).expect("cpu surface");
    for _ in 0..frames {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
            .expect("render scene");
    }
    let mut buf = PixelBuffer::new(w, h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    (buf, surface, backend)
}

#[test]
fn sksl_liquid_glass_refracts_backdrop_paints_rim_and_zero_allocs_warm() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(NodeId::ROOT)
        .background(Rgba::rgb(20, 20, 30));

    let left_bg = tx.create();
    tx.edit::<Layout>(left_bg)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(100.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(left_bg)
        .background(Rgba::rgb(230, 30, 120));

    let right_bg = tx.create();
    tx.edit::<Layout>(right_bg)
        .position(Position::Absolute)
        .inset_left(Length::points(100.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(100.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(right_bg)
        .background(Rgba::rgb(20, 180, 240));

    let glass = tx.create();
    tx.edit::<Layout>(glass)
        .position(Position::Absolute)
        .inset_left(Length::points(40.0))
        .inset_top(Length::points(20.0))
        .width(Length::points(120.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(glass).border_radius(24.0);
    GlassSpec::regular().interactive(true).apply_to(&mut tx, glass);

    tx.set_children(NodeId::ROOT, &[left_bg, right_bg, glass]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);

    let (buf, mut surface, backend) = render_frames(&store, &cs, 200, 120, 1);
    let px = |x: u32, y: u32| -> [u8; 4] {
        let (r, g, b) = buf.get_rgb(x, y).unwrap();
        [r, g, b, 255]
    };

    // Outside the glass remains pure magenta / cyan.
    assert_eq!(px(10, 60), [230, 30, 120, 255]);
    assert_eq!(px(190, 60), [20, 180, 240, 255]);

    // Inside center of the glass blends/refracts across the boundary.
    let mid = px(100, 60);
    assert!(
        mid[0] > 60 && mid[2] > 100,
        "expected refracted/blurred mix at center, got {mid:?}"
    );

    // Top-left specular rim highlight is brighter than the adjacent interior.
    let rim = px(56, 21);
    let interior = px(70, 50);
    let lum = |c: [u8; 4]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
    assert!(
        lum(rim) > lum(interior),
        "expected top-left specular rim ({rim:?}) brighter than interior ({interior:?})"
    );

    // Warm frame must perform zero Rust heap allocations.
    let (scene, reg) = backend.scene_paint_parts();
    let (_, stats) = measure_allocs(|| {
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("warm render");
    });
    assert_eq!(
        stats.allocs, 0,
        "warm GlassSkiaSystem frame must incur 0 Rust heap allocations (got {stats:?})"
    );
}

#[test]
fn sksl_glass_container_smooth_union_bridges_nearby_pills() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    let bg = tx.create();
    tx.edit::<Layout>(bg)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(bg).background(Rgba::rgb(20, 40, 90));

    let group = tx.create();
    tx.edit::<Layout>(group)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    GlassSpec::container(28.0).apply_to(&mut tx, group);

    let pill_a = tx.create();
    tx.edit::<Layout>(pill_a)
        .position(Position::Absolute)
        .inset_left(Length::points(40.0))
        .inset_top(Length::points(40.0))
        .width(Length::points(54.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(pill_a).border_radius(20.0);
    GlassSpec::regular().apply_to(&mut tx, pill_a);

    let pill_b = tx.create();
    tx.edit::<Layout>(pill_b)
        .position(Position::Absolute)
        .inset_left(Length::points(102.0))
        .inset_top(Length::points(40.0))
        .width(Length::points(54.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(pill_b).border_radius(20.0);
    GlassSpec::regular().apply_to(&mut tx, pill_b);

    tx.set_children(group, &[pill_a, pill_b]);
    tx.set_children(NodeId::ROOT, &[bg, group]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);

    let (buf, _, _) = render_frames(&store, &cs, 200, 120, 2);
    let (r, g, b) = buf.get_rgb(98, 60).unwrap();
    let gap_px = [r, g, b, 255];
    assert_ne!(
        gap_px,
        [20, 40, 90, 255],
        "smooth-union glass bridge must alter gap pixel between merged pills (got {gap_px:?})"
    );
    assert!(store.try_row::<Glass>(group).is_some());
}

#[test]
fn shared_backdrop_pyramid_builds_once_for_many_glass_surfaces_per_frame() {
    use std::sync::atomic::Ordering;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(320.0))
        .height(Length::points(120.0));
    let bg = tx.create();
    tx.edit::<Layout>(bg)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(320.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(bg).background(Rgba::rgb(220, 60, 140));

    let mut children = vec![bg];
    for i in 0..4 {
        let pill = tx.create();
        tx.edit::<Layout>(pill)
            .position(Position::Absolute)
            .inset_left(Length::points(16.0 + i as f32 * 74.0))
            .inset_top(Length::points(30.0))
            .width(Length::points(60.0))
            .height(Length::points(48.0));
        tx.edit::<Visual>(pill).border_radius(20.0);
        match i {
            0 => GlassSpec::clear().apply_to(&mut tx, pill),
            1 => GlassSpec::regular().apply_to(&mut tx, pill),
            2 => GlassSpec::tinted(Rgba::new(40, 120, 255, 70)).apply_to(&mut tx, pill),
            _ => GlassSpec::regular().interactive(true).apply_to(&mut tx, pill),
        }
        children.push(pill);
    }
    tx.set_children(NodeId::ROOT, &children);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);

    let mut backend = SkiaBackend::new();
    backend.register_table_system(GlassSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &cs).expect("commit");
    let mut surface = CpuSkiaSurface::new_with_scale(320, 120, 1.0).expect("cpu surface");

    // Warm up surface/effects on frame 1.
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("frame 1");

    // Frame 2: 4 distinct glass surfaces (Clear, Regular, Tinted, Interactive) must share
    // ONE O(1) Dual-Kawase backdrop blur pyramid build and incur 0 Rust heap allocations.
    let before = crate::pyramid::TEST_PYRAMID_BUILDS.load(Ordering::Relaxed);
    let (scene, reg) = backend.scene_paint_parts();
    let (_, stats) = measure_allocs(|| {
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("frame 2");
    });
    let builds = crate::pyramid::TEST_PYRAMID_BUILDS.load(Ordering::Relaxed) - before;
    assert_eq!(
        builds, 1,
        "expected O(1) single shared Dual-Kawase pyramid build across 4 glass surfaces, got {builds}"
    );
    assert_eq!(
        stats.allocs, 0,
        "warm multi-glass frame with shared pyramid must incur 0 Rust heap allocations (got {stats:?})"
    );
}

#[test]
fn continuous_full_pill_glass_matches_circular_end_caps_without_boxy_corner_bleed() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(200.0))
        .height(Length::points(120.0));

    let bg = tx.create();
    tx.edit::<Layout>(bg)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(bg).background(Rgba::rgb(220, 40, 140));

    let pill = tx.create();
    tx.edit::<Layout>(pill)
        .position(Position::Absolute)
        .inset_left(Length::points(30.0))
        .inset_top(Length::points(30.0))
        .width(Length::points(140.0))
        .height(Length::points(60.0));
    tx.edit::<Visual>(pill)
        .border_radius(30.0)
        .corner_curve(CornerCurve::Continuous);
    GlassSpec::regular()
        .continuous_corners(true)
        .apply_to(&mut tx, pill);

    tx.set_children(NodeId::ROOT, &[bg, pill]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);

    let (buf, _, _) = render_frames(&store, &cs, 200, 120, 1);
    let px = |x: u32, y: u32| -> [u8; 4] {
        let (r, g, b) = buf.get_rgb(x, y).unwrap();
        [r, g, b, 255]
    };

    // Pixel (37, 37) sits outside the r=30 circular end-cap of the (30, 30, 140, 60) pill
    // (sample center (37.5, 37.5) is offset (22.5, 22.5) from arc center (60, 60): L2 = 31.82 > 30,
    // whereas the old p=3.6 superellipse gave L3.6 = 27.28 < 30 and bled glass outside the border).
    assert_eq!(
        px(37, 37),
        [220, 40, 140, 255],
        "continuous full pill must not bleed glass outside its circular end-cap at (37, 37)"
    );
    assert_ne!(
        px(100, 60),
        [220, 40, 140, 255],
        "continuous full pill must still paint glass over its interior at (100, 60)"
    );
}
