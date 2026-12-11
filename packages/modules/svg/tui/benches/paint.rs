//! Criterion benchmark for `SvgTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_tui::SvgTuiCache;
use nativeview_tables::tables::Layout;

fn bench_svg_tui_paint(c: &mut Criterion) {
    let icon = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(12.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<Svg>(node)
            .picture(Some(&icon))
            .tint(Some(Rgba::rgb(34, 197, 94)));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    nativeview_svg_tui::register_on_with_cache(
        &mut backend,
        Arc::new(SvgTuiCache::new(16, 1024 * 1024)),
    );
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("svg_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_svg_tui_paint);
criterion_main!(benches);
