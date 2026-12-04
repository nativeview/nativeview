use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{StyleOverrideMask, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::register_core_tables;
use nativeview_tables::StylePatchExt;

fn bench_style_masked_apply(c: &mut Criterion) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let mut overrides = StyleOverrideMask::new();
    overrides.mark_width().mark_opacity();
    let base = TypedStyle::new()
        .width_px(120.0)
        .height_px(40.0)
        .padding(12.0)
        .bg(ColorRgba::rgb(20, 30, 40))
        .on_hover_with(|p| p.bg(ColorRgba::rgb(40, 50, 60)))
        .at_with(MediaQuery::compact(), |p| p.padding(8.0));
    let alt = base.clone().bg(ColorRgba::rgb(50, 60, 70));

    c.bench_function("style_masked_apply_with_prev", |b| {
        b.iter(|| {
            let next = black_box(&alt).clone();
            let mut tx = store.tx();
            next.apply_to_tx_with_prev(Some(black_box(&base)), &mut tx, node, Some(&overrides));
            tx.commit_into(&mut changes);
        });
    });
}

criterion_group!(benches, bench_style_masked_apply);
criterion_main!(benches);
