use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_glass::GlassSpec;
use nativeview_glass_web::GlassWebSystem;
use nativeview_store::{ChangeSet, NodeStore};

fn bench_glass_web(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let parent = tx.create();
    let n = tx.create();
    tx.set_children(nativeview_store::NodeId::ROOT, &[parent]);
    tx.set_children(parent, &[n]);
    GlassSpec::container(32.0).apply_to(&mut tx, parent);
    GlassSpec::regular().interactive(true).apply_to(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let mut css = String::with_capacity(1024);
    c.bench_function("glass_web_grouped_inline_css", |b| {
        b.iter(|| {
            css.clear();
            GlassWebSystem::format_css_with_filter(&store, black_box(n), None, &mut css);
            black_box(css.len());
        });
    });
}

criterion_group!(benches, bench_glass_web);
criterion_main!(benches);
