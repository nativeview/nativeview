use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_graph_layout::{
    Adjacency, EdgeKind, FocusParams, Forest, Graph, NodeIndex, OverviewParams, bundles, decode,
    encode, focus, overview, shortest_path,
};

fn build_bench_graph(roots: usize, mids: usize, leaves: usize) -> Graph {
    let mut g = Graph::new();
    let mut all = Vec::with_capacity(roots * mids * leaves);
    for r in 0..roots {
        let rid = g.add_node_ordered(None, r as u64);
        for m in 0..mids {
            let mid = g.add_node_ordered(Some(rid), m as u64);
            for l in 0..leaves {
                let lid = g.add_node_ordered(Some(mid), l as u64);
                all.push(lid);
            }
        }
    }
    for (i, &a) in all.iter().enumerate() {
        let b = all[(i * 7 + 3) % all.len()];
        g.add_edge(a, b, EdgeKind::new((i % 3) as u32));
    }
    g
}

fn bench_graph_layout(c: &mut Criterion) {
    let g = build_bench_graph(3, 12, 8);
    let forest = Forest::new(&g);
    let adj = Adjacency::new(&g);
    let overview_params = OverviewParams::default();
    let focus_params = FocusParams::default();
    let layout = overview(&g, &forest, &overview_params);
    let encoded = encode("bench", &layout);

    c.bench_function("overview_288_leaves", |b| {
        b.iter(|| overview(black_box(&g), black_box(&forest), black_box(&overview_params)));
    });

    c.bench_function("focus_2hop", |b| {
        let start = NodeIndex::new(10);
        b.iter(|| {
            focus(
                black_box(&adj),
                black_box(start),
                black_box(&focus_params),
                |_, _| true,
            )
        });
    });

    c.bench_function("lod_bundles", |b| {
        b.iter(|| bundles(black_box(&g), black_box(&forest)));
    });

    c.bench_function("shortest_path_undirected", |b| {
        let from = NodeIndex::new(5);
        let to = NodeIndex::new((g.node_count() - 1) as u32);
        b.iter(|| {
            shortest_path(
                black_box(&adj),
                black_box(from),
                black_box(to),
                false,
                |_, _| true,
            )
        });
    });

    c.bench_function("codec_encode_decode", |b| {
        b.iter(|| {
            let bytes = encode(black_box("bench"), black_box(&layout));
            let decoded = decode(black_box(&bytes));
            black_box((bytes, decoded))
        });
    });

    let _ = black_box(encoded);
}

criterion_group!(benches, bench_graph_layout);
criterion_main!(benches);
