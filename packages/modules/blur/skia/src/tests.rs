use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, MemoryPressureLevel, PixelBuffer, SkiaBackend,
    SkiaPaintPhase, SkiaTableSystem,
};
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    CornerCurve, Layout, Position, TextContent, Transform, Typography, Visual,
};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

use super::*;

install_counting_allocator!();

fn render_store_scaled(
    store: &NodeStore,
    changes: &ChangeSet,
    w: u32,
    h: u32,
    scale_factor: f32,
) -> PixelBuffer {
    let mut backend = SkiaBackend::new();
    backend.register_table_system(BlurSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w as f32,
            height: h as f32,
            scale_factor,
        },
    );
    backend.commit(store, changes).expect("commit");
    let phys_w = ((w as f32) * scale_factor).round() as u32;
    let phys_h = ((h as f32) * scale_factor).round() as u32;
    let mut surface =
        CpuSkiaSurface::new_with_scale(phys_w, phys_h, scale_factor).expect("cpu surface");
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, scale_factor, ColorRgba::BLACK, Some((store, reg)))
        .expect("render scene");
    let mut buf = PixelBuffer::new(phys_w, phys_h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

fn render_store(store: &NodeStore, changes: &ChangeSet, w: u32, h: u32) -> PixelBuffer {
    render_store_scaled(store, changes, w, h, 1.0)
}

fn build_split_backdrop_store(
    material: BlurMaterial,
    intensity: f32,
    tint: Option<Rgba>,
    border_radius: f32,
    corner_curve: CornerCurve,
    child_square: Option<Rgba>,
) -> (NodeStore, ChangeSet) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    // Full 120x80 split backdrop: left half bright red, right half bright blue.
    let left = tx.create();
    tx.edit::<Layout>(left)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(60.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(left).background(Rgba::new(240, 20, 20, 255));

    let right = tx.create();
    tx.edit::<Layout>(right)
        .position(Position::Absolute)
        .inset_left(Length::points(60.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(60.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(right).background(Rgba::new(20, 40, 240, 255));

    // Centered blur card overlapping the x=60 seam: x=[20..100], y=[16..64].
    let card = tx.create();
    tx.edit::<Layout>(card)
        .position(Position::Absolute)
        .inset_left(Length::points(20.0))
        .inset_top(Length::points(16.0))
        .width(Length::points(80.0))
        .height(Length::points(48.0));
    tx.edit::<Visual>(card)
        .border_radius(border_radius)
        .corner_curve(corner_curve);
    tx.edit::<BlurSurface>(card)
        .material(material)
        .intensity(intensity)
        .tint(tint);

    if let Some(child_color) = child_square {
        let fg = tx.create();
        tx.edit::<Layout>(fg)
            .position(Position::Absolute)
            .inset_left(Length::points(34.0))
            .inset_top(Length::points(18.0))
            .width(Length::points(12.0))
            .height(Length::points(12.0));
        tx.edit::<Visual>(fg).background(child_color);
        tx.edit::<TextContent>(fg).text("");
        tx.edit::<Typography>(fg).font_size(12.0);
        tx.set_children(card, &[fg]);
    }

    tx.set_children(NodeId::ROOT, &[left, right, card]);
    tx.commit_into(&mut changes);
    (store, changes)
}

#[test]
fn blur_surface_blurs_backdrop_seam_while_preserving_outside_sharpness() {
    let (store, changes) = build_split_backdrop_store(
        BlurMaterial::Regular,
        1.0,
        None,
        0.0,
        CornerCurve::Circular,
        None,
    );
    let buf = render_store(&store, &changes, 120, 80);

    // Outside the blur card (y = 4): left is pure red, right is pure blue.
    let out_left = buf.get_rgb(58, 4).expect("pixel");
    let out_right = buf.get_rgb(62, 4).expect("pixel");
    assert_eq!(out_left, (240, 20, 20), "outside left must stay sharp red");
    assert_eq!(out_right, (20, 40, 240), "outside right must stay sharp blue");

    // Inside the blur card across the x=60 seam (y = 40): Gaussian blur blends red and blue.
    let seam_left = buf.get_rgb(58, 40).expect("pixel");
    let seam_right = buf.get_rgb(62, 40).expect("pixel");
    assert!(
        seam_left.2 > 60 && seam_left.0 < 200,
        "left of seam inside blur must blend blue in, got {seam_left:?}"
    );
    assert!(
        seam_right.0 > 60 && seam_right.2 < 200,
        "right of seam inside blur must blend red in, got {seam_right:?}"
    );
}

#[test]
fn zero_intensity_disables_blur_while_keeping_tint() {
    let (store, changes) = build_split_backdrop_store(
        BlurMaterial::Thick,
        0.0,
        Some(Rgba::new(0, 255, 0, 128)),
        0.0,
        CornerCurve::Circular,
        None,
    );
    let buf = render_store(&store, &changes, 120, 80);

    // With intensity = 0.0, left of seam has no blue bleed from right, only green tint over red.
    let seam_left = buf.get_rgb(59, 40).expect("pixel");
    let seam_right = buf.get_rgb(61, 40).expect("pixel");
    assert!(
        seam_left.0 > 100 && seam_left.1 > 100 && seam_left.2 < 30,
        "zero-intensity left seam must stay unblurred red + green tint, got {seam_left:?}"
    );
    assert!(
        seam_right.2 > 100 && seam_right.1 > 100 && seam_right.0 < 30,
        "zero-intensity right seam must stay unblurred blue + green tint, got {seam_right:?}"
    );
}

#[test]
fn thicker_material_spreads_blur_further_from_seam() {
    let (s_thin, c_thin) = build_split_backdrop_store(
        BlurMaterial::UltraThin,
        1.0,
        None,
        0.0,
        CornerCurve::Circular,
        None,
    );
    let ultra_thin = render_store(&s_thin, &c_thin, 120, 80);

    let (s_thick, c_thick) = build_split_backdrop_store(
        BlurMaterial::Thick,
        1.0,
        None,
        0.0,
        CornerCurve::Circular,
        None,
    );
    let thick = render_store(&s_thick, &c_thick, 120, 80);

    // 14px left of the x=60 seam (x=46, inside the blur card): Thick spreads blue much further than UltraThin.
    let thin_px = ultra_thin.get_rgb(46, 40).expect("pixel");
    let thick_px = thick.get_rgb(46, 40).expect("pixel");
    assert!(
        thick_px.2 > thin_px.2 + 15,
        "Thick blur ({thick_px:?}) must spread more blue at x=46 than UltraThin ({thin_px:?})"
    );
}

#[test]
fn rounded_and_continuous_corners_clip_backdrop_and_children_stay_sharp() {
    for curve in [CornerCurve::Circular, CornerCurve::Continuous] {
        let (store, changes) = build_split_backdrop_store(
            BlurMaterial::Regular,
            1.0,
            Some(Rgba::new(255, 255, 255, 64)),
            20.0,
            curve,
            Some(Rgba::new(20, 220, 40, 255)),
        );
        let buf = render_store(&store, &changes, 120, 80);

        // Top-left bounding-box corner (21, 17) lies outside the r=20 rounded/squircle curve:
        // must remain pure un-tinted backdrop red.
        let corner = buf.get_rgb(21, 17).expect("pixel");
        assert_eq!(
            corner,
            (240, 20, 20),
            "corner outside {curve:?} clip must remain untouched backdrop red"
        );

        // Foreground child square at card-local (34..46, 18..30) -> canvas (54..66, 34..46)
        // must render sharp bright green ABOVE the blur (BeforeBorders phase).
        let child_center = buf.get_rgb(60, 40).expect("pixel");
        assert_eq!(
            child_center,
            (20, 220, 40),
            "child content must stay crisp on top of {curve:?} backdrop blur"
        );
    }
}

#[test]
fn non_finite_intensity_defaults_safely_and_filter_cache_trims() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -2.0, 5.0] {
        let (store, changes) = build_split_backdrop_store(
            BlurMaterial::Regular,
            bad,
            None,
            0.0,
            CornerCurve::Circular,
            None,
        );
        let buf = render_store(&store, &changes, 120, 80);
        let seam = buf.get_rgb(59, 40).expect("pixel");
        if bad < 0.0 && bad.is_finite() {
            assert_eq!(seam, (240, 20, 20), "negative finite intensity clamps to 0");
        } else {
            assert!(
                seam.2 > 60,
                "non-finite or >1 intensity ({bad}) clamps/defaults to full blur, got {seam:?}"
            );
        }
    }

    let mut cache = BlurFilterCache::default();
    for i in 1..=12 {
        assert!(cache.get_or_insert(i as f32).is_some());
    }
    assert_eq!(cache.len, MAX_CACHED_FILTERS);
    cache.trim_memory(MemoryPressureLevel::Moderate);
    assert_eq!(cache.len, MAX_CACHED_FILTERS);
    cache.trim_memory(MemoryPressureLevel::Background);
    assert_eq!(cache.len, 0);
}

#[test]
fn warm_direct_blur_frame_is_zero_rust_alloc() {
    for curve in [CornerCurve::Circular, CornerCurve::Continuous] {
        let (store, changes) = build_split_backdrop_store(
            BlurMaterial::Regular,
            1.0,
            Some(Rgba::new(255, 255, 255, 48)),
            12.0,
            curve,
            None,
        );
        let mut backend = SkiaBackend::new();
        backend.register_table_system(BlurSkiaSystem::new());
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 120.0,
                height: 80.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");

        let mut surface = CpuSkiaSurface::new_with_scale(120, 80, 1.0).expect("cpu surface");
        let (scene, reg) = backend.scene_paint_parts();

        // Warm up caches and GPU/CPU scratch buffers.
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("warmup frame");

        let (_, allocs) = measure_allocs(|| {
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("warm frame");
        });
        assert_eq!(
            allocs.allocs, 0,
            "warm BlurSkiaSystem render ({curve:?}) must make 0 Rust heap allocations, got {allocs:?}"
        );
    }
    assert_eq!(
        BlurSkiaSystem::new().paint_phase(),
        SkiaPaintPhase::BeforeBackground
    );
    assert!(BlurSkiaSystem::new().paints_directly());
}

#[test]
fn blur_surface_with_translucent_opacity_blends_blurred_backdrop_over_scene() {
    let build_with_opacity = |opacity: f32| {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();

        let left = tx.create();
        tx.edit::<Layout>(left)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(60.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(left).background(Rgba::new(240, 20, 20, 255));

        let right = tx.create();
        tx.edit::<Layout>(right)
            .position(Position::Absolute)
            .inset_left(Length::points(60.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(60.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(right).background(Rgba::new(20, 40, 240, 255));

        let card = tx.create();
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(16.0))
            .width(Length::points(80.0))
            .height(Length::points(48.0));
        tx.edit::<Visual>(card).opacity(opacity);
        tx.edit::<BlurSurface>(card)
            .material(BlurMaterial::Regular)
            .intensity(1.0);

        tx.set_children(NodeId::ROOT, &[left, right, card]);
        tx.commit_into(&mut changes);
        (store, changes)
    };

    let (s_full, c_full) = build_with_opacity(1.0);
    let (s_half, c_half) = build_with_opacity(0.5);
    let full = render_store(&s_full, &c_full, 120, 80);
    let half = render_store(&s_half, &c_half, 120, 80);

    // At x=58 (just left of red/blue seam): unblurred red has b=20, full blur blends blue in,
    // half opacity blends halfway between unblurred red (b=20) and full blur.
    let full_px = full.get_rgb(58, 40).expect("pixel");
    let half_px = half.get_rgb(58, 40).expect("pixel");
    assert!(
        half_px.2 > 40 && half_px.2 < full_px.2,
        "opacity=0.5 must visibly blur backdrop at reduced strength (unblurred b=20, half={half_px:?}, full={full_px:?})"
    );
    assert!(
        half_px.0 > full_px.0 && half_px.0 < 235,
        "opacity=0.5 red channel must lie between full blur and sharp red (half={half_px:?}, full={full_px:?})"
    );
}

#[test]
fn blur_surface_paints_before_own_background_so_background_stays_sharp() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    let left = tx.create();
    tx.edit::<Layout>(left)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(60.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(left).background(Rgba::new(240, 20, 20, 255));

    let right = tx.create();
    tx.edit::<Layout>(right)
        .position(Position::Absolute)
        .inset_left(Length::points(60.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(60.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(right).background(Rgba::new(20, 40, 240, 255));

    // Blur card with an opaque Visual::background on top: because BlurSkiaSystem runs in
    // BeforeBackground, the node's own opaque background paints sharp over the blurred backdrop
    // without itself being blurred into the outer edge.
    let card = tx.create();
    tx.edit::<Layout>(card)
        .position(Position::Absolute)
        .inset_left(Length::points(20.0))
        .inset_top(Length::points(16.0))
        .width(Length::points(80.0))
        .height(Length::points(48.0));
    tx.edit::<Visual>(card).background(Rgba::new(20, 220, 40, 255));
    tx.edit::<BlurSurface>(card)
        .material(BlurMaterial::Thick)
        .intensity(1.0);

    tx.set_children(NodeId::ROOT, &[left, right, card]);
    tx.commit_into(&mut changes);

    let buf = render_store(&store, &changes, 120, 80);
    assert_eq!(
        buf.get_rgb(22, 18).expect("pixel"),
        (20, 220, 40),
        "node's own Visual::background must render sharp on top of BeforeBackground blur"
    );
    assert_eq!(
        buf.get_rgb(60, 40).expect("pixel"),
        (20, 220, 40),
        "opaque Visual::background must not be blurred with backdrop"
    );
    assert_eq!(
        buf.get_rgb(19, 40).expect("pixel"),
        (240, 20, 20),
        "backdrop outside blur card must remain sharp red"
    );
}

#[test]
fn blur_surface_respects_hidpi_scale_factor_and_transform() {
    let (s_hidpi, c_hidpi) = build_split_backdrop_store(
        BlurMaterial::Regular,
        1.0,
        None,
        0.0,
        CornerCurve::Circular,
        None,
    );
    let hidpi = render_store_scaled(&s_hidpi, &c_hidpi, 120, 80, 2.0);
    assert_eq!(hidpi.get_rgb(116, 8).expect("pixel"), (240, 20, 20));
    assert_eq!(hidpi.get_rgb(124, 8).expect("pixel"), (20, 40, 240));
    let hidpi_seam = hidpi.get_rgb(116, 80).expect("pixel");
    assert!(
        hidpi_seam.2 > 60 && hidpi_seam.0 < 200,
        "2x HiDPI blur must blend seam at physical x=116, got {hidpi_seam:?}"
    );

    // Transform translation shifts a card starting at x=[0..40] by +40px so it straddles x=60.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    let left = tx.create();
    tx.edit::<Layout>(left)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(60.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(left).background(Rgba::new(240, 20, 20, 255));

    let right = tx.create();
    tx.edit::<Layout>(right)
        .position(Position::Absolute)
        .inset_left(Length::points(60.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(60.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(right).background(Rgba::new(20, 40, 240, 255));

    let card = tx.create();
    tx.edit::<Layout>(card)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(16.0))
        .width(Length::points(40.0))
        .height(Length::points(48.0));
    tx.edit::<Transform>(card).translate_x(40.0);
    tx.edit::<BlurSurface>(card)
        .material(BlurMaterial::Regular)
        .intensity(1.0);

    tx.set_children(NodeId::ROOT, &[left, right, card]);
    tx.commit_into(&mut changes);

    let tf_buf = render_store(&store, &changes, 120, 80);
    let shifted_seam = tf_buf.get_rgb(58, 40).expect("pixel");
    assert!(
        shifted_seam.2 > 60 && shifted_seam.0 < 200,
        "transformed blur card must blur seam at translated position, got {shifted_seam:?}"
    );
    assert_eq!(
        tf_buf.get_rgb(20, 40).expect("pixel"),
        (240, 20, 20),
        "original untransformed box must remain sharp red"
    );
}
