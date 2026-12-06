use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::ColorRgba;
use nativeview_engine::HotPatchMsg;
use nativeview_hot_reload::{apply_hot_patch_now, AnchorKey, HotPatchIndex};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, RowPatch};
use nativeview_tables::tables::register_core_tables;
use nativeview_tables::StylePatchExt;

fn bench_anchor_hot_patch(c: &mut Criterion) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut index = HotPatchIndex::new();
    let anchor = AnchorKey::new(0xCAFE_BABE_0000_0001);
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    index.register_anchor(node, anchor);

    let mut words = Vec::new();
    let _ = RowPatch::new()
        .padding(16.0)
        .bg(ColorRgba::rgb(25, 35, 45))
        .write_words(&mut words);
    let msg = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: anchor.raw(),
        node_path: vec![],
        target_test_id: None,
        row_patch_words: words,
        text_updates: vec![],
        text_replacements: vec![],
    };

    c.bench_function("hot_reload_o1_anchor_apply", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            let applied = apply_hot_patch_now(&mut index, &mut tx, black_box(&msg));
            black_box(applied);
            tx.commit_into(&mut changes);
        });
    });
}

criterion_group!(benches, bench_anchor_hot_patch);
criterion_main!(benches);
