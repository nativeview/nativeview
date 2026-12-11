//! Zero-allocation steady-state paint guard for `nativeview-svg-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_svg_tui::SvgTuiCache;
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let icon = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Svg>(node)
            .picture(Some(&icon))
            .tint(Some(Rgba::rgb(34, 197, 94)));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(16, 6);
    backend.set_raster_protocol(protocol);
    nativeview_svg_tui::register_on_with_cache(
        &mut backend,
        Arc::new(SvgTuiCache::new(16, 1024 * 1024)),
    );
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
        "steady-state SvgTuiSystem paint under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_svg_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
