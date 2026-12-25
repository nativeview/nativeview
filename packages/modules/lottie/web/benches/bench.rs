use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_web::WebTableSystem;
use nativeview_lottie::{LottieAsset, LottieSpec};
use nativeview_lottie_web::LottieWebSystem;
use nativeview_store::{ChangeSet, NodeStore};

const CHECKMARK_JSON: &str = r#"{
  "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 120,
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[60,60]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": []
  }]
}"#;

fn bench_lottie_web(c: &mut Criterion) {
    let asset = LottieAsset::from_json(CHECKMARK_JSON).expect("valid checkmark lottie json");
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    LottieSpec::new(asset).progress(Some(0.5)).apply_to(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let sys = LottieWebSystem::new();
    let mut css = String::with_capacity(128);
    c.bench_function("lottie_web_inline_css", |b| {
        b.iter(|| {
            css.clear();
            sys.write_inline_css(&store, black_box(n), &mut css);
            black_box(css.len());
        });
    });
}

criterion_group!(benches, bench_lottie_web);
criterion_main!(benches);
