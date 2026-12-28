#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_app_scene::{
        validate_surface_open_spec, AppProgress, AppSceneBackend, MemoryAppScene, ScreenRect, Size2f,
        SurfaceOpenSpec,
    };

    fn bench_app_scene(c: &mut Criterion) {
        let spec = SurfaceOpenSpec::status_flyout(
            "popover",
            1,
            Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
            Size2f::new(340.0, 480.0),
        );

        c.bench_function("app_scene/validate_surface_open_spec", |b| {
            b.iter(|| black_box(validate_surface_open_spec(black_box(&spec)).is_ok()));
        });

        c.bench_function("app_scene/memory_progress", |b| {
            let scene = MemoryAppScene::new();
            b.iter(|| black_box(scene.set_app_progress(black_box(AppProgress::Normal(90)))));
        });

        c.bench_function("app_scene/memory_toggle_cycle", |b| {
            let scene = MemoryAppScene::new();
            b.iter(|| {
                let opened = scene.toggle_surface(black_box(spec.clone()));
                let closed = scene.toggle_surface(black_box(spec.clone()));
                black_box((opened, closed))
            });
        });
    }

    criterion_group!(benches, bench_app_scene);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
