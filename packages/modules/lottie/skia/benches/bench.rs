use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_lottie::{LottieAsset, LottieSpec};
use nativeview_lottie_skia::LottieSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};

const CHECKMARK_JSON: &str = r#"{
  "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 120,
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[60,60]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": [{
      "ty": "gr",
      "it": [
        {"ty":"sh","ks":{"a":0,"k":{"v":[[-32,4],[-8,28],[36,-24]],"i":[[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0]],"c":false}}},
        {"ty":"st","c":{"a":0,"k":[0.13,0.77,0.37,1]},"o":{"a":0,"k":100},"w":{"a":0,"k":12},"lc":2,"lj":2,"ml":4},
        {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
      ]
    }]
  }]
}"#;

fn bench_lottie_skia(c: &mut Criterion) {
    register_core_tables();
    let asset = LottieAsset::from_json(CHECKMARK_JSON).expect("valid checkmark lottie json");
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(LottieSkiaSystem::new());
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 160.0, height: 160.0, scale_factor: 1.0 });
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(160.0)).height(Length::points(160.0));
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(160.0)).height(Length::points(160.0));
    LottieSpec::new(asset).progress(Some(0.5)).apply_to(&mut tx, n);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("commit skia lottie scene");

    let mut surface = CpuSkiaSurface::new_with_scale(160, 160, 1.0).expect("cpu skia surface");
    c.bench_function("lottie_skia_warm_frame", |b| {
        b.iter(|| {
            let (scene, reg) = backend.scene_paint_parts();
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("render skia frame");
            black_box(());
        });
    });
}

criterion_group!(benches, bench_lottie_skia);
criterion_main!(benches);
