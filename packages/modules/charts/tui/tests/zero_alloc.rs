//! Non-vacuous zero-allocation steady-state guard for `nativeview-charts-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_charts::{
    Chart, ChartColorSlot, ChartPalette, ChartSpec, ChartTreemapGroup, ChartTreemapItem,
};
use nativeview_charts_tui::{ChartsTuiCache, ChartsTuiMeasureHook};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let spec = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Workspaces", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("Core", 60.0, ChartColorSlot::Series0).detail("60 KB"),
            ChartTreemapItem::new("Modules", 40.0, ChartColorSlot::Series1).detail("40 KB"),
        ]),
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        tx.edit::<Chart>(node)
            .spec(Some(&spec))
            .palette(Some(&ChartPalette::DEFAULT_DARK))
            .title("Allocation Guard")
            .selected_group(Some(0))
            .selected_item(Some(0));
        tx.commit_into(&mut changes);
    }

    let cache = Arc::new(ChartsTuiCache::new(16, 4 * 1024 * 1024));
    let mut backend = TuiBackend::new(32, 10);
    backend.set_raster_protocol(protocol);
    nativeview_charts_tui::register_on_with_cache(&mut backend, cache);
    let measure_hook = ChartsTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();

    let mut ansi = Vec::with_capacity(32_768);
    // Warm both selection states in the chart cache and PixelPresenter upload cache.
    backend.commit(&store, &changes).expect("warm commit 0");
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    {
        let mut tx = store.tx();
        tx.edit::<Chart>(node).selected_item(Some(1));
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    ansi.clear();
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let mut total_bytes = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..32usize {
            let sel = (step % 2) as u16;
            {
                let mut tx = store.tx();
                tx.edit::<Chart>(node).selected_item(Some(sel));
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            };
            black_box(measure_hook.measure(&ctx));
            backend.paint_with_store(&store);
            ansi.clear();
            total_dirty += black_box(backend.flush(None, &mut ansi));
            total_bytes += black_box(ansi.len());
        }
    });
    assert!(
        total_dirty > 0 || total_bytes > 0,
        "zero_alloc guard under {protocol:?} must flush dirty cells or Kitty uploads"
    );
    if matches!(protocol, RasterProtocol::KittyDirect) {
        assert_eq!(
            backend.presenter().cache_len(),
            1,
            "paint_raster_keyed must reuse one Kitty slot in place across live updates"
        );
    }
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state ChartsTuiSystem paint+measure+flush under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_charts_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
