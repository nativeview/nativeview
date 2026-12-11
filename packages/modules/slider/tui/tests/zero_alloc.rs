//! Zero-allocation steady-state paint guard for `nativeview-slider-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_slider::SliderValue;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_slider_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let h = tx.create();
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
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(8192);
    backend.flush(None, &mut ansi);

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..64 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state SliderTuiSystem paint must not allocate"
    );
}
