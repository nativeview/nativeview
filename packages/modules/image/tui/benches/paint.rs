//! Criterion benchmark for `ImageTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_image::{encode_rgba_png, DecodeMode, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

fn bench_image_tui_paint(c: &mut Criterion) {
    let rgba = [80u8, 180, 240, 255].repeat(32 * 16);
    let png = encode_rgba_png(32, 16, &rgba).expect("encode png");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png))))
            .fit(ImageFit::Contain);
        tx.commit_into(&mut changes);
    }

    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);
    let mut backend = TuiBackend::new(24, 10);
    nativeview_image_tui::register_on_with_cache(&mut backend, cache);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("image_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_image_tui_paint);
criterion_main!(benches);
