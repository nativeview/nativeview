use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_app_scene::{AppSceneBackend, Size2f};
use nativeview_app_scene_web::{clamp_extension_popup_size, WebAppScene};

fn bench_web_app_scene(c: &mut Criterion) {
    let scene = WebAppScene::headless();
    c.bench_function("app_scene_web/capabilities_headless", |b| {
        b.iter(|| black_box(scene.capabilities().expect("caps")))
    });

    c.bench_function("app_scene_web/clamp_extension_popup_size", |b| {
        b.iter(|| {
            black_box(clamp_extension_popup_size(
                black_box(920.0),
                black_box(710.0),
                Some(Size2f::new(240.0, 180.0)),
                None,
            ))
        })
    });
}

criterion_group!(benches, bench_web_app_scene);
criterion_main!(benches);
