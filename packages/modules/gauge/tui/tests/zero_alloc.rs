//! Non-vacuous zero-allocation steady-state guard for `nativeview-gauge-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_gauge::{Gauge, GaugeStyle, GaugeValue};
use nativeview_gauge_tui::{GaugeTuiCache, GaugeTuiMeasureHook};
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(5.0 * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(5.0 * 16.0));
        GaugeValue {
            value: 25.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::CircularCapacity,
            label: "Battery".to_owned(),
            value_text: "25%".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        }
        .write(&mut tx, node);
        tx.commit_into(&mut changes);
    }

    let cache = Arc::new(GaugeTuiCache::new(32, 2 * 1024 * 1024));
    let mut backend = TuiBackend::new(20, 5);
    backend.set_raster_protocol(protocol);
    nativeview_gauge_tui::register_on_with_cache(&mut backend, cache);
    let measure_hook = GaugeTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();

    let mut ansi = Vec::with_capacity(16_384);
    // Warm both alternating values so GaugeTuiCache and PixelPresenter upload cache are hot.
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    {
        let mut tx = store.tx();
        tx.edit::<Gauge>(node).value(75.0).value_text("75%");
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    ansi.clear();
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let mut total_bytes = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..32usize {
            let (v, lbl) = if step % 2 == 0 {
                (25.0, "25%")
            } else {
                (75.0, "75%")
            };
            {
                let mut tx = store.tx();
                tx.edit::<Gauge>(node).value(v).value_text(lbl);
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
        "steady-state GaugeTuiSystem paint+measure+flush under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_gauge_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
