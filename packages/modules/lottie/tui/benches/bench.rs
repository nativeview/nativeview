use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_lottie::{LottieAsset, LottieSpec};
use nativeview_lottie_tui::LottieTuiSystem;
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

fn bench_lottie_tui(c: &mut Criterion) {
    register_core_tables();
    let asset = LottieAsset::from_json(CHECKMARK_JSON).expect("the checkmark animation parses");
    let mut store = NodeStore::new();
    let mut backend = TuiBackend::new(40, 16);
    backend.register_table_system(LottieTuiSystem::with_fixed_dt(1.0 / 60.0));
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(256.0));
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(320.0)).height(Length::points(256.0));
    LottieSpec::new(asset).progress(Some(0.5)).apply_to(&mut tx, n);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("the TUI backend takes the scene");
    backend.paint_with_store(&store);

    c.bench_function("lottie_tui_paint", |b| {
        b.iter(|| {
            backend.paint_with_store(&store);
            black_box(backend.grid().cell_bg_rgba(10, 5));
        });
    });
}

criterion_group!(benches, bench_lottie_tui);
criterion_main!(benches);
