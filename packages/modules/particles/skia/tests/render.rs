use std::time::Duration;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend, SkiaTableSystem};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_particles::ParticleSpec;
use nativeview_particles_skia::ParticlesSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};

#[test]
fn skia_burst_renders_visible_pixels_and_returns_idle() {
    register_core_tables();
    let sys = ParticlesSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(320.0))
        .height(Length::points(240.0));
    let emitter = tx.create();
    tx.edit::<Layout>(emitter)
        .width(Length::points(320.0))
        .height(Length::points(240.0));
    ParticleSpec::confetti()
        .count(96)
        .lifetime_ms(400)
        .burst_seq(1)
        .apply_to(&mut tx, emitter);
    tx.set_children(NodeId::ROOT, &[emitter]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(320, 240, 1.0).expect("cpu surface");
    {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("render frame 1");
    }
    let mut buf = PixelBuffer::new(320, 240);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let mut non_empty_mid = 0usize;
    for y in 0..240 {
        for x in 0..320 {
            if let Some((r, g, b)) = buf.get_rgb(x, y)
                && (r > 10 || g > 10 || b > 10)
            {
                non_empty_mid += 1;
            }
        }
    }
    assert!(
        non_empty_mid > 150,
        "confetti burst must paint visible pixels, got {non_empty_mid}"
    );
    assert!(sys.is_time_varying(&store, emitter));

    for _ in 0..40 {
        sys.advance_test_clock(Duration::from_millis(25));
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("render step");
    }
    assert_eq!(sys.active_count(emitter), 0);
    assert!(
        !sys.is_time_varying(&store, emitter),
        "emitter must report idle (0 Hz) once particles expire"
    );
}
