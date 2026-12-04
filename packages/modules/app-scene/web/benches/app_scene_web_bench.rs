use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_app_scene::{AppSceneBackend, Size2f};
use nativeview_app_scene_web::{
    clamp_extension_popup_size, display_info_from_web_metrics, WebAppScene, WebEnvironmentCaps,
    WEB_CAP_BROWSER, WEB_CAP_DOCUMENT_PIP, WEB_CAP_EXTENSION_ACTION, WEB_CAP_EXTENSION_POPUP,
};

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

    c.bench_function("app_scene_web/env_caps_decode", |b| {
        let bits =
            WEB_CAP_BROWSER | WEB_CAP_EXTENSION_ACTION | WEB_CAP_EXTENSION_POPUP | WEB_CAP_DOCUMENT_PIP;
        b.iter(|| black_box(WebEnvironmentCaps::from_bits(black_box(bits)).to_app_scene_capabilities()))
    });

    c.bench_function("app_scene_web/display_info_from_web_metrics", |b| {
        b.iter(|| {
            black_box(display_info_from_web_metrics(
                1920.0, 1080.0, 0.0, 25.0, 1920.0, 1055.0, 0.0, 0.0, 1440.0, 900.0, 2.0,
            ))
        })
    });
}

criterion_group!(benches, bench_web_app_scene);
criterion_main!(benches);
