//! Zero-allocation steady-state paint guard for `nativeview-slider-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_slider::{Slider, SliderValue};
use nativeview_slider_tui::SliderTuiMeasureHook;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_slider_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let h;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        h = tx.create();
        SliderValue {
            value: 65.0,
            min: 0.0,
            max: 100.0,
            ..Default::default()
        }
        .write(&mut tx, h);
        let v = tx.create();
        SliderValue {
            value: 40.0,
            min: 0.0,
            max: 100.0,
            vertical: true,
            ..Default::default()
        }
        .write(&mut tx, v);
        tx.set_children(NodeId::ROOT, &[h, v]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 8);
    nativeview_slider_tui::register_on(&mut backend);
    let measure_hook = SliderTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    // Warm one value-mutation transaction so `ChangeSet` scratch buffers are at steady capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Slider>(h).value(25.0);
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..64usize {
            let val = if step % 2 == 0 { 75.0 } else { 25.0 };
            {
                let mut tx = store.tx();
                tx.edit::<Slider>(h).value(val);
                tx.commit_into(&mut changes);
            }
            let ctx = LeafMeasureContext {
                store: &store,
                node: h,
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
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state SliderTuiSystem paint+measure+flush must not allocate"
    );
}
