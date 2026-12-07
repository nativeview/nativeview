//! Relayout frames at ~10k nodes (100 columns x 99 leaves), toggling the viewport between two
//! widths: without `Responsive` rows, with rows whose results stay put, and with rows flipping
//! every leaf's `box_kinds`. `frame` times resize + tick (layout + publish); `publish` sums the
//! runtime's own `publish_us` metric per frame, the cost `SceneDelta::record` and the scene facts
//! live in.
//!
//! `focusable_publish_10k`: the same tree with every leaf focusable. `relayout` frames change no
//! focusability input (the `focusable` column is republished untouched); `commit` frames touch one
//! leaf, exercising incremental O(dirty subtree) re-derivation (`scene_facts.rs`).

use std::hint::black_box;
use std::time::{Duration, Instant};

use criterion::{criterion_group, criterion_main, Criterion};

#[path = "../tests/box_kinds_tree/mod.rs"]
mod box_kinds_tree;
use box_kinds_tree::{Gate, NARROW, WIDE, fill, relayout, viewport};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::Interaction;

fn publish_us(rt: &SurfaceRuntime) -> Duration {
    Duration::from_micros(rt.metrics().expect("metrics").publish_us)
}

fn bench_focusable(c: &mut Criterion) {
    let mut group = c.benchmark_group("focusable_publish_10k");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    let mut rt = RuntimeBuilder::new().viewport(viewport(NARROW)).build();
    let mut submit = |store: &NodeStore, changes: &ChangeSet, rt: &mut SurfaceRuntime| {
        buf.clear();
        enc.encode(store, changes, &mut buf);
        rt.submit_nv02(&buf).expect("submit");
    };
    let mut tx = store.tx();
    fill(&mut tx, 100, 99, Gate::None);
    tx.commit_into(&mut changes);
    submit(&store, &changes, &mut rt);
    let leaves: Vec<_> = store
        .children(nativeview_store::NodeId::ROOT)
        .iter()
        .flat_map(|&col| store.children(col).to_vec())
        .collect();
    let mut tx = store.tx();
    for &leaf in &leaves {
        tx.edit::<Interaction>(leaf).focusable(true);
    }
    tx.commit_into(&mut changes);
    submit(&store, &changes, &mut rt);
    let mut wide = false;
    group.bench_function("publish/relayout", |b| {
        b.iter_custom(|iters| {
            (0..iters).fold(Duration::ZERO, |total, _| {
                wide = !wide;
                relayout(&mut rt, if wide { WIDE } else { NARROW });
                total + publish_us(&rt)
            })
        });
    });
    let mut encode_toggle = |on: bool| {
        let mut tx = store.tx();
        tx.edit::<Interaction>(leaves[0]).focusable(on);
        tx.commit_into(&mut changes);
        let mut encoded = Vec::new();
        enc.encode(&store, &changes, &mut encoded);
        encoded
    };
    let buf_false = encode_toggle(false);
    let buf_true = encode_toggle(true);
    let mut on = true;
    group.bench_function("publish/commit", |b| {
        b.iter_custom(|iters| {
            let start = Instant::now();
            for _ in 0..iters {
                on = !on;
                rt.submit_nv02(if on { &buf_true } else { &buf_false }).expect("submit");
                black_box(&rt);
            }
            start.elapsed()
        });
    });
    group.finish();
}

fn bench_box_kinds(c: &mut Criterion) {
    let mut group = c.benchmark_group("box_kinds_relayout_10k");
    for (name, gate) in [("plain", Gate::None), ("responsive_stable", Gate::Stable), ("responsive_flip", Gate::Flip)] {
        let (mut rt, _) = box_kinds_tree::build(100, 99, gate);
        let mut wide = false;
        group.bench_function(format!("frame/{name}"), |b| {
            b.iter(|| {
                wide = !wide;
                relayout(&mut rt, if wide { WIDE } else { NARROW });
                black_box(&rt);
            });
        });
        group.bench_function(format!("publish/{name}"), |b| {
            b.iter_custom(|iters| {
                let mut total = Duration::ZERO;
                for _ in 0..iters {
                    wide = !wide;
                    relayout(&mut rt, if wide { WIDE } else { NARROW });
                    total += Duration::from_micros(rt.metrics().expect("metrics").publish_us);
                }
                total
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_box_kinds, bench_focusable);
criterion_main!(benches);
