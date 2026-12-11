//! Zero-allocation steady-state paint guard for `nativeview-image-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_image::{encode_rgba_png, DecodeMode, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let rgba = [48u8, 160, 224, 255].repeat(16 * 8);
    let png = encode_rgba_png(16, 8, &rgba).expect("encode png");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let img = tx.create();
        tx.set_children(NodeId::ROOT, &[img]);
        tx.edit::<Layout>(img)
            .width(Length::points(12.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Image>(img)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png))))
            .fit(ImageFit::Contain);
        tx.commit_into(&mut changes);
    }

    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);

    let mut backend = TuiBackend::new(16, 6);
    backend.set_raster_protocol(protocol);
    nativeview_image_tui::register_on_with_cache(&mut backend, cache);
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    let mut ansi = Vec::with_capacity(16_384);
    backend.flush(None, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..32 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ImageTuiSystem paint under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_image_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
